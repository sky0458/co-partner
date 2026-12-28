#!/usr/bin/env python3
"""Exact V3 → Access Key candidate → independently restore pristine V3; isolated files."""
import asyncio, hashlib, json, os, secrets, sqlite3, subprocess, sys, tempfile, uuid
from pathlib import Path
import httpx
from mcp import ClientSession
from mcp.client.streamable_http import streamable_http_client
from mcp_stdio_smoke import ADMIN, OWNER, EXECUTOR, VALIDATOR, Client, key, policy
from native_recovery_migration import (assert_legacy_credentials_gone, env_for,
                                       local_tty, port, temporary_https, web_login)


def preserved(path, columns=None):
    with sqlite3.connect(path) as db:
        assert db.execute("PRAGMA integrity_check").fetchall() == [("ok",)]
        assert not db.execute("PRAGMA foreign_key_check").fetchall()
        if columns is None:
            tables = [
                r[0]
                for r in db.execute("SELECT name FROM sqlite_master WHERE type='table'")
                if not r[0].startswith(("sqlite_", "_sqlx"))
            ]
            columns = {
                t: [r[1] for r in db.execute('PRAGMA table_info("' + t + '")')]
                for t in tables
            }
        dig = hashlib.sha256()
        counts = {}
        for t, names in sorted(columns.items()):
            rows = db.execute(
                "SELECT " + ",".join('"' + c + '"' for c in names) + ' FROM "' + t + '"'
            ).fetchall()
            counts[t] = len(rows)
            dig.update(t.encode())
            dig.update(
                json.dumps(
                    sorted([repr(tuple(x)) for x in rows]), ensure_ascii=False
                ).encode()
            )
        return columns, counts, dig.hexdigest()


def backup(source, dest):
    Path(dest).touch(
        mode=0o600, exist_ok=False
    )  # create privately before opening, never repair a public file afterwards
    with sqlite3.connect(source) as a, sqlite3.connect(dest) as b:
        a.backup(b)


def main():
    v3, new = map(lambda p: str(Path(p).resolve()), sys.argv[1:])
    with tempfile.TemporaryDirectory(prefix="cp-v3-compat-") as tmp:
        root = Path(tmp)
        db = root / "old.sqlite"
        bak = root / "known-good.sqlite"
        stage = root / "stage.sqlite"
        restore = root / "restored.sqlite"
        repo = root / "repo"
        repo.mkdir(mode=0o700)
        outer = port()
        origin = f"https://127.0.0.1:{outer}"

        def git(*args):
            return subprocess.check_output(
                ["git", "-C", str(repo), *args], text=True, stderr=subprocess.PIPE
            ).strip()

        url = "https://example.invalid/upgrade-compat"
        git("init", "-b", "main")
        git("remote", "add", "origin", url)
        git(
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "--allow-empty",
            "-m",
            "reviewed compatibility base",
        )
        sha = git("rev-parse", "HEAD")
        for p, sub in ((ADMIN, "admin"), (OWNER, "owner")):
            subprocess.run(
                [
                    v3,
                    "provision-human",
                    str(db),
                    p,
                    "https://fixture.invalid",
                    sub,
                    sub,
                ],
                env={**os.environ, "CO_PARTNER_LOCAL_OPERATOR": "1"},
                capture_output=True,
                check=True,
            )
        for ident, issuer, label in (
            (EXECUTOR, origin, "migration-agent"),
            (VALIDATOR, "https://fixture.invalid", "legacy external agent"),
        ):
            subprocess.run(
                [v3, "provision-executor", str(db), ident, issuer, label, label],
                env={**os.environ, "CO_PARTNER_LOCAL_OPERATOR": "1"},
                capture_output=True, check=True)
        with Client(v3, str(db), ADMIN, admin=True) as a:
            out = a.tool(
                "co_partner_project_register",
                {
                    "idempotency_key": key(1),
                    "slug": "migration-fixture",
                    "name": "数据保留",
                    "repository_url": url,
                    "target_ref": "refs/heads/main",
                    "owner_principal_id": OWNER,
                    "policy": policy(),
                },
            )
            assert out["ok"]
            project = out["result"]["project"]["id"]
        with Client(v3, str(db), OWNER, git_config=(url, str(repo))) as a:
            membership = a.tool("co_partner_project_member_set", {
                "project_id": project, "principal_id": EXECUTOR, "roles": ["READER"],
                "enabled": True, "expected_revision": "1", "idempotency_key": key(4),
                "reason": "Verified independent migration reader"})
            assert membership["ok"], membership.get("error")
            out = a.tool(
                "co_partner_requirement_create",
                {
                    "project_id": project,
                    "idempotency_key": key(2),
                    "title": "真实旧库",
                    "body_markdown": "原文",
                    "acceptance_criteria": [{"id": "a", "text": "历史保留"}],
                },
            )
            assert out["ok"]
            req = out["result"]["requirement"]["id"]
            out = a.tool(
                "co_partner_requirement_activate",
                {
                    "project_id": project,
                    "requirement_id": req,
                    "version": "1",
                    "expected_revision": "1",
                    "base_sha": sha,
                    "idempotency_key": key(3),
                },
            )
            assert out["ok"], out.get("error")
            run = out["result"]["run"]["id"]
        cols, counts, digest = preserved(db)
        assert all(
            counts[t] > 0
            for t in (
                "projects",
                "requirements",
                "requirement_versions",
                "requirement_runs",
                "work_items",
                "audit_events",
            )
        )
        backup(db, bak)
        backup(bak, stage)

        def verify(binary, path):
            with Client(binary, str(path), OWNER, git_config=(url, str(repo))) as a:
                out = a.tool(
                    "co_partner_requirement_get",
                    {"project_id": project, "requirement_id": req},
                )
                assert out["ok"]
            _, after, d = preserved(path, cols)
            assert after == counts and d == digest

        # Open the actual default candidate's identity command, not its opt-in
        # historical stdio fixture.  The old V3 has no identity account yet.
        env = env_for(origin)
        local_tty(new, stage, env, "account-init", confirm="INITIALIZE LOCAL IDENTITY")
        _, after, d = preserved(stage, cols)
        assert after == counts and d == digest
        with sqlite3.connect(stage) as c:
            assert_legacy_credentials_gone(c)
            assert c.execute(
                "SELECT repository_base_json FROM requirement_runs WHERE id=?", (run,)
            ).fetchone() == (None,)
            assert c.execute(
                "SELECT max(version) FROM _sqlx_migrations WHERE success=1"
             ).fetchone() == (19,)

        # Exact old owner explicitly binds a new Web password; preserve original
        # principal and roles.  A newly enrolled administrator has no inherited
        # project roles; they authorize a client for the *existing* old READER.
        admin_password, owner_password = (secrets.token_urlsafe(24) for _ in range(2))
        local_tty(new, stage, env, "account-enroll-admin",
                  ["migrationadmin", "Migration admin"], "ENROLL migrationadmin",
                  admin_password)
        local_tty(new, stage, env, "account-recover-owner", [OWNER, "oldowner"],
                  f"BIND OWNER {OWNER} AS oldowner", owner_password)
        with temporary_https(new, stage, env, root, outer) as tls:
            with httpx.Client(base_url=origin, verify=tls, trust_env=False, timeout=12,
                              limits=httpx.Limits(max_keepalive_connections=0)) as h:
                _, owner_session = web_login(h, "oldowner", owner_password, origin)
                assert owner_session["principal_id"] == OWNER and not owner_session["admin"]
                admin_headers, admin_session = web_login(h, "migrationadmin", admin_password, origin)
                assert admin_session["principal_id"] not in (OWNER, ADMIN, EXECUTOR)
                denied_invite = h.post("/ui/manage/identity", headers=admin_headers, json={
                    "operation_id": str(uuid.uuid4()),
                    "command": {"action": "inviteClient", "actor_id": VALIDATOR, "read_only": True}})
                assert denied_invite.status_code == 403
                invitation = h.post("/ui/manage/identity", headers=admin_headers, json={
                    "operation_id": str(uuid.uuid4()),
                    "command": {"action": "inviteClient", "actor_id": EXECUTOR, "read_only": True}})
                assert invitation.status_code == 200, invitation.status_code
                secret = invitation.json()["invitation_url"].split("#invite=", 1)[1]
                registered = h.post("/api/clients/register", json={
                    "invitation": secret, "name": "migration reader", "version": "fixture"})
                assert registered.status_code == 201, registered.status_code
                key_data = registered.json()["key"]
                access = key_data["access_key"]
                assert h.post("/oauth/token").status_code == 404
                assert h.post("/mcp", headers={"Authorization": "Bearer " + admin_headers["Cookie"].split("=", 1)[1]}).status_code == 401

                async def requirement_over_http():
                    async with httpx.AsyncClient(verify=tls, trust_env=False,
                                                  headers={"Authorization": "Bearer " + access}) as http:
                        async with streamable_http_client(origin + "/mcp", http_client=http) as (rd, wr, _):
                            async with ClientSession(rd, wr) as session:
                                await session.initialize()
                                assert len((await session.list_tools()).tools) == 42
                                result = await session.call_tool("co_partner_requirement_get", {
                                    "project_id": project, "requirement_id": req})
                                assert not result.isError
                                value = result.structuredContent["result"]
                                assert value["requirement"]["id"] == req
                                assert value["version"]["body_markdown"] == "原文"
                                assert value["run"]["id"] == run
                asyncio.run(requirement_over_http())

        # Authorization setup can add a new admin principal and identity audit,
        # but the already-preserved legacy business rows and ownership cannot change.
        business_cols = {t: names for t, names in cols.items() if t != "principals"}
        _, base_business_counts, base_business_digest = preserved(bak, business_cols)
        _, actual_business_counts, actual_business_digest = preserved(stage, business_cols)
        assert actual_business_counts == base_business_counts and actual_business_digest == base_business_digest
        with sqlite3.connect(bak) as a, sqlite3.connect(stage) as b:
            names = ", ".join('"' + n + '"' for n in cols["principals"])
            old_principals = a.execute(f"SELECT {names} FROM principals ORDER BY id").fetchall()
            for row in old_principals:
                assert row in b.execute(f"SELECT {names} FROM principals").fetchall()
            assert b.execute("SELECT count(*) FROM project_members WHERE principal_id=?",
                             (admin_session["principal_id"],)).fetchone() == (0,)
            assert_legacy_credentials_gone(b)
        backup(bak, restore)
        verify(v3, restore)
        print(
            f"PASS: real V3 nonempty project, frozen run, work items, history and audit intact across 0008–0018; SQLite integrity/FK and {len(cols)} old tables / {sum(counts.values())} rows preserved byte-for-byte by column value; real Web JWT owner and existing READER via new Bearer Key + official MCP SDK read same frozen run; independently restored V3 reopened and queried same requirement"
        )


if __name__ == "__main__":
    main()
