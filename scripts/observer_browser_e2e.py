"""Black-box acceptance: isolated file-backed SQLite + native MCP setup + production static client
over same-origin TLS/WSS. Standalone test identities/certificate never leave loopback."""

from pathlib import Path
import threading
import argparse, base64, hashlib, json, os, re, socket, sqlite3, subprocess, tempfile, time, uuid
from mcp_stdio_smoke import Client, OWNER, ADMIN, STRANGER, EXECUTOR, key, policy
from mcp_http_smoke import b64int

STRESS_OWNER = "00000000-0000-4000-8000-00000000fabc"
import jwt
from cryptography.hazmat.primitives.asymmetric import rsa
from cryptography.hazmat.primitives import serialization


def main():
    p = argparse.ArgumentParser()
    p.add_argument("binary")
    p.add_argument("--performance", action="store_true")
    p.add_argument(
        "--screenshots",
        type=Path,
        help="Optional local directory for authenticated fixture UI images (no credentials).",
    )
    a = p.parse_args()
    root = Path(__file__).resolve().parents[1]
    binary = str(Path(a.binary).resolve())
    if a.screenshots:
        a.screenshots.mkdir(parents=True, exist_ok=True)
    issuer = "https://local-test.invalid"
    with tempfile.TemporaryDirectory(prefix="co-observe-") as temp:
        t = Path(temp)
        db = str(t / "test.db")
        with socket.socket() as l:
            l.bind(("127.0.0.1", 0))
            outer = l.getsockname()[1]
        origin = f"https://localhost:{outer}"
        resource = origin + "/mcp"
        authkey = rsa.generate_private_key(public_exponent=65537, key_size=2048)
        public = authkey.public_key().public_numbers()
        jwks = t / "public.json"
        jwks.write_text(
            json.dumps(
                {
                    "keys": [
                        {
                            "kid": "fixture-key",
                            "kty": "RSA",
                            "alg": "RS256",
                            "use": "sig",
                            "n": b64int(public.n),
                            "e": b64int(public.e),
                        }
                    ]
                }
            )
        )
        jwks.chmod(0o600)

        def token(sub):
            now = int(time.time())
            return jwt.encode(
                {
                    "iss": issuer,
                    "aud": resource,
                    "sub": sub,
                    "iat": now,
                    "exp": now + 300,
                    "scope": "co-partner:mcp",
                },
                authkey,
                algorithm="RS256",
                headers={"kid": "fixture-key", "typ": "at+jwt"},
            )

        env = {**os.environ, "CO_PARTNER_LOCAL_OPERATOR": "1"}
        for id_, sub in (
            (ADMIN, "admin"),
            (OWNER, "owner"),
            (STRANGER, "stranger"),
            (STRESS_OWNER, "stress"),
        ):
            subprocess.run(
                [binary, "provision-human", db, id_, issuer, sub, sub],
                env=env,
                check=True,
                capture_output=True,
            )
        subprocess.run(
            [
                binary,
                "provision-executor",
                db,
                EXECUTOR,
                issuer,
                "observer-worker",
                "Cloud fixture worker",
            ],
            env=env,
            check=True,
            capture_output=True,
        )
        # Real, isolated Git checkout so a verifier can prove the activated baseline.
        repo = t / "git"
        repo.mkdir(mode=0o700)

        def git(*args):
            return subprocess.run(
                ["git", "-C", str(repo), *args],
                check=True,
                capture_output=True,
                text=True,
            ).stdout.strip()

        repo_url = "https://github.com/example/observer-visible"
        git("init", "--initial-branch=main")
        git(
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "--allow-empty",
            "-m",
            "browser baseline",
        )
        git("remote", "add", "origin", repo_url)
        base = git("rev-parse", "HEAD")

        def require(result):
            assert result["ok"], result.get("error")
            return result["result"]

        with (
            Client(binary, db, ADMIN, True) as admin,
            Client(binary, db, OWNER, git_config=(repo_url, str(repo))) as owner,
            Client(binary, db, STRANGER) as other,
        ):

            def project(slug, who):
                return require(
                    admin.tool(
                        "co_partner_project_register",
                        {
                            "idempotency_key": "observer-project-" + slug,
                            "slug": slug,
                            "name": slug,
                            "repository_url": "https://github.com/example/" + slug,
                            "target_ref": "refs/heads/main",
                            "owner_principal_id": who,
                            "policy": policy(),
                        },
                    )
                )["project"]["id"]

            first = project("observer-visible", OWNER)
            second = project("observer-private", STRANGER)

            def add(api, pid, title, priority=50):
                return require(
                    api.tool(
                        "co_partner_requirement_create",
                        {
                            "project_id": pid,
                            "idempotency_key": "observer-create-" + uuid.uuid4().hex,
                            "title": title,
                            "body_markdown": "Document evidence",
                            "acceptance_criteria": [
                                {"id": "ok", "text": "Render only authorized facts."}
                            ],
                            "priority": priority,
                        },
                    )
                )

            row = add(owner, first, "Visible A", 30)
            add(owner, first, "Priority B", 90)
            add(other, second, "Other workspace")
            require(
                admin.tool(
                    "co_partner_executor_register",
                    {
                        "principal_id": EXECUTOR,
                        "idempotency_key": key(500),
                        "engine": "test-engine",
                        "capabilities": ["develop"],
                        "enabled": True,
                        "reason": "Isolated browser acceptance",
                    },
                )
            )
            require(
                owner.tool(
                    "co_partner_project_member_set",
                    {
                        "project_id": first,
                        "principal_id": EXECUTOR,
                        "idempotency_key": key(501),
                        "expected_revision": "1",
                        "roles": ["DEVELOPER"],
                        "enabled": True,
                        "reason": "Isolated browser acceptance",
                    },
                )
            )
            activated = require(
                owner.tool(
                    "co_partner_requirement_activate",
                    {
                        "project_id": first,
                        "idempotency_key": key(502),
                        "requirement_id": row["requirement"]["id"],
                        "version": "1",
                        "expected_revision": "1",
                        "base_sha": base,
                    },
                )
            )
            assert activated["run"]["base_verification"] == "VERIFIED"
            with Client(
                binary, db, EXECUTOR, git_config=(repo_url, str(repo))
            ) as worker:
                assigned = require(
                    worker.tool(
                        "co_partner_work_item_claim",
                        {
                            "project_id": first,
                            "idempotency_key": key(503),
                            "work_item_id": activated["work_items"][0]["id"],
                            "phase": "DEVELOP",
                            "lease_seconds": 300,
                        },
                    )
                )
                assert assigned["claimed"]
                ex = assigned["assignment"]["execution"]
                require(
                    worker.tool(
                        "co_partner_execution_heartbeat",
                        {
                            "project_id": first,
                            "idempotency_key": key(504),
                            "execution_id": ex["id"],
                            "fence": ex["fence"],
                            "heartbeat_seq": "1",
                        },
                    )
                )
            prefix = ("x" * 8191 + '😀甲\\"\n\0\u0002') * 20
            body = prefix + "尾" + "z" * (256 * 1024 - len((prefix + "尾").encode()))
            assert len(body.encode()) == 256 * 1024
            histories = []
            for idx, terminal in enumerate(("CANCELLED", "DONE")):
                h = add(owner, first, "Historical " + terminal)
                rid = h["requirement"]["id"]
                ar = require(
                    owner.tool(
                        "co_partner_requirement_activate",
                        {
                            "project_id": first,
                            "idempotency_key": key(550 + idx * 3),
                            "requirement_id": rid,
                            "version": "1",
                            "expected_revision": h["requirement"]["revision"],
                            "base_sha": base,
                        },
                    )
                )["run"]
                closed = require(
                    owner.tool(
                        "co_partner_requirement_cancel",
                        {
                            "project_id": first,
                            "idempotency_key": key(551 + idx * 3),
                            "run_id": ar["id"],
                            "expected_revision": ar["revision"],
                            "reason": "Disposable regression fixture",
                        },
                    )
                )["run"]
                assert closed["state"] == "CANCELLED"
                if terminal == "DONE":
                    # Explicit terminal-history SQL projection fixture, not acceptance of delivery.
                    # Use the real isolated SQLite schema and rows created by native MCP.
                    with sqlite3.connect(db) as conn:
                        conn.execute("PRAGMA foreign_keys=ON")
                        conn.execute(
                            "UPDATE requirement_runs SET state='DONE' WHERE id=? AND project_id=?",
                            (ar["id"], first),
                        )
                        conn.execute(
                            "UPDATE work_items SET state='DONE' WHERE run_id=? AND project_id=?",
                            (ar["id"], first),
                        )
                current = require(
                    owner.tool(
                        "co_partner_requirement_get",
                        {"project_id": first, "requirement_id": rid},
                    )
                )
                assert current["requirement"]["derived_status"] == terminal
                changed = require(
                    owner.tool(
                        "co_partner_requirement_update",
                        {
                            "project_id": first,
                            "idempotency_key": key(552 + idx * 3),
                            "requirement_id": rid,
                            "expected_revision": current["requirement"]["revision"],
                            "title": "Historical " + terminal + " v2",
                            "body_markdown": body
                            if terminal == "DONE"
                            else "Current draft",
                            "acceptance_criteria": [
                                {"id": "ok", "text": "Render only authorized facts."}
                            ],
                            "reason": "A new draft after the terminal run",
                        },
                    )
                )
                assert changed["requirement"]["derived_status"] == "DRAFT"
                histories.append({"id": rid, "terminal": terminal, "run": ar["id"]})
            # Valid worst-case legal acceptance text: JSON expansion can be six times UTF-8 bytes.
            # Place the 31 highest-expansion rows first in the stable SQL criterion ordering.
            # All 100 items are 4096 bytes, while the MCP request remains under its 1MiB wire cap.
            heavy = set(sorted(range(100), key=str)[:31])
            criteria = [
                {
                    "id": f"wide-{i:03}",
                    "text": "\0" * 4088 + "甲😀x"
                    if i in heavy
                    else "x" * 4088 + "甲😀x",
                }
                for i in range(100)
            ]
            assert all(len(c["text"].encode()) == 4096 for c in criteria)
            wide = require(
                owner.tool(
                    "co_partner_requirement_create",
                    {
                        "project_id": first,
                        "idempotency_key": key(559),
                        "title": "Wide criteria",
                        "body_markdown": "Every criterion is readable.",
                        "acceptance_criteria": criteria,
                    },
                )
            )["requirement"]["id"]
            if a.performance:
                # Only the 10k performance dataset uses direct transactional seeding. It never touches the acceptance server/104.
                with sqlite3.connect(db) as c:
                    c.execute("PRAGMA foreign_keys=ON")
                    now = int(time.time() * 1000) - 30000
                    sample = c.execute(
                        "SELECT project_id,requirement_id,version,title,body_markdown,acceptance_json,references_json,priority,content_sha256,created_by,created_at_ms,repository_base_json FROM requirement_versions WHERE project_id=? AND requirement_id=? AND version=1",
                        (first, row["requirement"]["id"]),
                    ).fetchone()
                    assert sample
                    for n in range(10000):
                        rid = str(uuid.uuid4())
                        c.execute(
                            "INSERT INTO requirements(id,project_id,external_ref,head_version,revision,created_by,created_at_ms,updated_at_ms) VALUES(?,?,?,?,?,?,?,?)",
                            (rid, first, None, 1, 1, OWNER, now, now),
                        )
                        row = list(sample)
                        row[1] = rid
                        row[3] = f"Load item {n:05}"
                        row[7] = n % 100
                        c.execute(
                            "INSERT INTO requirement_versions(project_id,requirement_id,version,title,body_markdown,acceptance_json,references_json,priority,content_sha256,created_by,created_at_ms,repository_base_json) VALUES("
                            + ",".join("?" * len(row))
                            + ")",
                            row,
                        )

            # Fully legal high-expansion data from real MCP operations. A separate owner keeps
            # the ordinary project's privacy/performance fixtures unchanged.
            def wide_label(prefix, size):
                return prefix + "\u0001" * (size - len(prefix.encode()))

            stress_engine = wide_label("Engine-000", 256)
            stress_policy = {
                **policy(),
                "max_parallel_executions": 32,
                "allowed_engines": [stress_engine],
            }
            stress_projects = []
            long_ref = "refs/heads/" + "long-ref-甲😀" * 2000
            wide_agent_ids = []
            with Client(
                binary, db, STRESS_OWNER, git_config=(repo_url, str(repo))
            ) as stress:
                for i in range(101):
                    pname = wide_label(f"Wide project {i:03}", 1024)
                    registered = require(
                        admin.tool(
                            "co_partner_project_register",
                            {
                                "idempotency_key": key(10000 + i),
                                "slug": f"stress-{i:03}",
                                "name": pname,
                                "repository_url": repo_url,
                                "target_ref": "refs/heads/main"
                                if i == 0
                                else long_ref
                                if i == 100
                                else "refs/heads/" + "r" * 4000,
                                "owner_principal_id": STRESS_OWNER,
                                "policy": stress_policy,
                            },
                        )
                    )["project"]
                    stress_projects.append(registered["id"])
                stress_main = stress_projects[0]
                revision = require(
                    stress.tool("co_partner_project_get", {"project_id": stress_main})
                )["project"]["revision"]
                for i in range(101):
                    pid = str(uuid.uuid4())
                    wide_agent_ids.append(pid)
                    name = wide_label(f"Wide agent {i:03}", 1024)
                    engine = wide_label(f"Engine-{i:03}", 256)
                    subprocess.run(
                        [
                            binary,
                            "provision-executor",
                            db,
                            pid,
                            issuer,
                            f"wide-agent-{i}",
                            name,
                        ],
                        env=env,
                        check=True,
                        capture_output=True,
                    )
                    require(
                        admin.tool(
                            "co_partner_executor_register",
                            {
                                "principal_id": pid,
                                "idempotency_key": key(11000 + i),
                                "engine": engine,
                                "model_label": wide_label(f"Model-{i:03}", 256),
                                "capabilities": ["develop"],
                                "enabled": True,
                                "reason": "Isolated bounded logical packet fixture",
                            },
                        )
                    )
                    revision = require(
                        stress.tool(
                            "co_partner_project_member_set",
                            {
                                "project_id": stress_main,
                                "principal_id": pid,
                                "idempotency_key": key(12000 + i),
                                "expected_revision": revision,
                                "roles": ["DEVELOPER"],
                                "enabled": True,
                                "reason": "Isolated fixture",
                            },
                        )
                    )["project"]["revision"]
                with Client(
                    binary, db, wide_agent_ids[0], git_config=(repo_url, str(repo))
                ) as stress_worker:
                    for i in range(25):
                        title = wide_label(f"Wide task {i:03}", 4096)
                        req = require(
                            stress.tool(
                                "co_partner_requirement_create",
                                {
                                    "project_id": stress_main,
                                    "idempotency_key": key(13000 + i),
                                    "title": title,
                                    "body_markdown": "Wide logical packet task",
                                    "acceptance_criteria": [
                                        {
                                            "id": "scope",
                                            "text": "Observe complete legal fields.",
                                        }
                                    ],
                                },
                            )
                        )["requirement"]
                        ar = require(
                            stress.tool(
                                "co_partner_requirement_activate",
                                {
                                    "project_id": stress_main,
                                    "idempotency_key": key(14000 + i),
                                    "requirement_id": req["id"],
                                    "version": "1",
                                    "expected_revision": req["revision"],
                                    "base_sha": base,
                                },
                            )
                        )
                        assignment = require(
                            stress_worker.tool(
                                "co_partner_work_item_claim",
                                {
                                    "project_id": stress_main,
                                    "idempotency_key": key(15000 + i),
                                    "work_item_id": ar["work_items"][0]["id"],
                                    "phase": "DEVELOP",
                                    "lease_seconds": 900,
                                },
                            )
                        )
                        assert assignment["claimed"], (
                            "wide active task fixture not claimed"
                        )
            sp = t / "tls.key"
            cert = t / "tls.crt"
            subprocess.run(
                [
                    "openssl",
                    "req",
                    "-x509",
                    "-newkey",
                    "rsa:2048",
                    "-nodes",
                    "-keyout",
                    str(sp),
                    "-out",
                    str(cert),
                    "-days",
                    "1",
                    "-subj",
                    "/CN=localhost",
                    "-addext",
                    "subjectAltName=DNS:localhost",
                ],
                check=True,
                capture_output=True,
            )
            tls = serialization.load_pem_private_key(sp.read_bytes(), password=None)
            spki = base64.b64encode(
                hashlib.sha256(
                    tls.public_key().public_bytes(
                        serialization.Encoding.DER,
                        serialization.PublicFormat.SubjectPublicKeyInfo,
                    )
                ).digest()
            ).decode()
            settings = {
                **env,
                "CO_PARTNER_HTTP_ENABLED": "1",
                "CO_PARTNER_HTTP_BIND": "127.0.0.1:0",
                "CO_PARTNER_OAUTH_ISSUER": issuer,
                "CO_PARTNER_OAUTH_RESOURCE": resource,
                "CO_PARTNER_OAUTH_JWKS_FILE": str(jwks),
                "CO_PARTNER_WORKBENCH_ASSETS": str(root / "frontend-svelte/build"),
            }
            server = subprocess.Popen(
                [binary, "serve-http", db],
                env=settings,
                stderr=subprocess.PIPE,
                text=True,
            )
            try:
                line = server.stderr.readline()
                m = re.search(r"listening at 127\.0\.0\.1:(\d+)", line)
                assert m, line
                if os.environ.get("CO_PARTNER_WORKBENCH_TIMING"):

                    def durations():
                        for msg in server.stderr:
                            if re.fullmatch(
                                r"Observer query [A-Za-z]+ [0-9]+us\n", msg
                            ):
                                print(msg.strip(), flush=True)

                    threading.Thread(target=durations, daemon=True).start()
                config = {
                    "port": int(m[1]),
                    "outer": outer,
                    "origin": origin,
                    "key": str(sp),
                    "cert": str(cert),
                    "spki": spki,
                    "owner": token("owner"),
                    "other": token("stranger"),
                    "project": first,
                    "otherPrincipal": STRANGER,
                    "otherProject": second,
                    "stressToken": token("stress"),
                    "stressProject": stress_main,
                    "stressProjects": stress_projects,
                    "stressAgents": wide_agent_ids,
                    "longRef": long_ref,
                    "history": histories,
                    "body": body,
                    "wideRequirement": wide,
                    "criteria": criteria,
                    "performance": a.performance,
                    "screenshots": str(a.screenshots.resolve())
                    if a.screenshots
                    else None,
                }
                subprocess.run(
                    ["node", str(root / "frontend-svelte/tests/browser.mjs")],
                    env={**os.environ, "NODE_EXTRA_CA_CERTS": str(cert)},
                    input=json.dumps(config),
                    text=True,
                    check=True,
                    timeout=170,
                )
            finally:
                high = None
                try:
                    status = Path(f"/proc/{server.pid}/status").read_text()
                    memory = [
                        line
                        for line in status.splitlines()
                        if line.startswith(("VmHWM:", "VmRSS:"))
                    ]
                    print("Rust fixture memory:", "; ".join(memory), flush=True)
                    high = next(
                        (
                            int(line.split()[1])
                            for line in memory
                            if line.startswith("VmHWM:")
                        ),
                        None,
                    )
                except OSError:
                    pass
                finally:
                    server.terminate()
                    server.wait(timeout=10)
                if high is not None:
                    assert 0 < high <= 220 * 1024, (
                        "isolated Rust observer exceeds 220MiB pressure budget"
                    )


if __name__ == "__main__":
    main()
