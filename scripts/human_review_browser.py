"""Interactive Chromium acceptance on a disposable SQLite project only; never a human approval."""

import base64, hashlib, json, os, re, selectors, socket, socketserver, ssl, subprocess, threading, time
from pathlib import Path
from datetime import datetime, timezone
from mcp_stdio_smoke import Client, OWNER, ADMIN, REVIEWER2, key as command_key
import jwt
from cryptography.hazmat.primitives import serialization
from cryptography.hazmat.primitives.asymmetric import rsa
from playwright.sync_api import sync_playwright
from mcp_http_smoke import b64int

ISSUER = "https://isolated-human-review.example.invalid"


def exercise(
    binary, db, repository, checkout, records, project, requirement, sha, root
):
    root = Path(root)

    class Forward(socketserver.BaseRequestHandler):
        def handle(self):
            try:
                with socket.create_connection(
                    ("127.0.0.1", self.server.port), timeout=5
                ) as up, selectors.DefaultSelector() as sel:
                    sel.register(up, selectors.EVENT_READ, self.request)
                    sel.register(self.request, selectors.EVENT_READ, up)
                    while True:
                        ready = sel.select(5)
                        for k, _ in ready:
                            buf = k.fileobj.recv(65536)
                            if not buf:
                                return
                            k.data.sendall(buf)
            except (OSError, ssl.SSLError):
                return

    class Proxy(socketserver.ThreadingTCPServer):
        daemon_threads = True

    proxy = Proxy(("127.0.0.1", 0), Forward)
    site = "https://localhost:" + str(proxy.server_address[1])
    rs = site + "/mcp"
    key = rsa.generate_private_key(public_exponent=65537, key_size=2048)
    public = key.public_key().public_numbers()
    jwks = root / "fixture-jwks"
    jwks.write_text(
        json.dumps(
            {
                "keys": [
                    {
                        "kty": "RSA",
                        "use": "sig",
                        "alg": "RS256",
                        "kid": "qa",
                        "e": b64int(public.e),
                        "n": b64int(public.n),
                    }
                ]
            }
        )
    )
    jwks.chmod(0o600)

    def fixture_token(sub):
        now = int(time.time())
        return jwt.encode(
            {
                "iss": ISSUER,
                "aud": rs,
                "sub": sub,
                "scope": "co-partner:mcp",
                "iat": now,
                "exp": now + 300,
            },
            key,
            algorithm="RS256",
            headers={"kid": "qa", "typ": "at+jwt"},
        )

    crt = root / "fixture.crt"
    pem = root / "fixture.key"
    subprocess.run(
        [
            "openssl",
            "req",
            "-x509",
            "-newkey",
            "rsa:2048",
            "-nodes",
            "-days",
            "1",
            "-keyout",
            str(pem),
            "-out",
            str(crt),
            "-subj",
            "/CN=localhost",
            "-addext",
            "subjectAltName=DNS:localhost",
        ],
        check=True,
        capture_output=True,
    )
    key2 = serialization.load_pem_private_key(pem.read_bytes(), None)
    pin = base64.b64encode(
        hashlib.sha256(
            key2.public_key().public_bytes(
                serialization.Encoding.DER,
                serialization.PublicFormat.SubjectPublicKeyInfo,
            )
        ).digest()
    ).decode()
    tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    tls.load_cert_chain(crt, pem)
    proxy.socket = tls.wrap_socket(proxy.socket, server_side=True)
    env = {
        **os.environ,
        "CO_PARTNER_HTTP_ENABLED": "1",
        "CO_PARTNER_HTTP_BIND": "127.0.0.1:0",
        "CO_PARTNER_OAUTH_ISSUER": ISSUER,
        "CO_PARTNER_OAUTH_RESOURCE": rs,
        "CO_PARTNER_OAUTH_JWKS_FILE": str(jwks),
        "CO_PARTNER_TRUSTED_GIT_URL": repository,
        "CO_PARTNER_TRUSTED_GIT_CHECKOUT": str(checkout),
        "CO_PARTNER_TRUSTED_EVIDENCE_ROOT": str(records),
        "CO_PARTNER_WORKBENCH_ASSETS": str(
            Path(__file__).resolve().parents[1] / "frontend-svelte/build"
        ),
    }
    server = subprocess.Popen(
        [binary, "serve-http", db], env=env, stderr=subprocess.PIPE, text=True
    )
    try:
        q = re.search(r"127\.0\.0\.1:(\d+)", server.stderr.readline())
        assert q
        proxy.port = int(q.group(1))
        threading.Thread(target=proxy.serve_forever, daemon=True).start()
        with sync_playwright() as driver:
            browser = driver.chromium.launch(
                executable_path=os.environ.get("OBSERVER_CHROME", "/usr/bin/chromium"),
                args=["--ignore-certificate-errors-spki-list=" + pin],
            )
            page = browser.new_page()
            page.set_default_timeout(15000)
            page.goto(site)

            def open_review():
                page.get_by_label("访问令牌").fill(fixture_token("reviewer2"))
                page.get_by_role("button", name="连接", exact=True).click()
                page.get_by_placeholder("标题或外部引用").fill("wire-report")
                page.locator("tr").filter(has_text=requirement[:8]).get_by_role(
                    "button", name="需求", exact=True
                ).click()
                sec = page.get_by_role("region", name="人工审核").filter(has_text=sha)
                sec.get_by_text(sha, exact=True).wait_for()
                return sec

            sec = open_review()
            with page.expect_response(
                lambda r: r.url.endswith("/ui/review/claim")
            ) as claimed:
                sec.get_by_role("button", name="领取此候选并查看证据").click()
            resp = claimed.value
            payload = (
                resp.json() if "json" in resp.headers.get("content-type", "") else {}
            )
            assert resp.status == 200, (
                "claim failed",
                resp.status,
                payload.get("code"),
                payload.get("message"),
            )
            assert (
                payload.get("criteria") and payload["execution"]["candidate_sha"] == sha
            ), ("incomplete assignment", list(payload))

            def active_click(label, path):
                with page.expect_response(
                    lambda r: r.url.endswith("/ui/review/" + path)
                ) as pending:
                    sec.get_by_role("button", name=label).click()
                return pending.value

            def freshclaim():
                with page.expect_response(
                    lambda r: r.url.endswith("/ui/review/claim")
                ) as pending:
                    sec.get_by_role("button", name=re.compile("领取.*候选")).click()
                return pending.value

            def checked(response):
                assert response.status == 200, (
                    response.status,
                    response.json().get("code"),
                )
                return response.json()

            def admin_profile(enabled, revision, k):
                with Client(binary, db, ADMIN, admin=True) as admin:
                    reply = admin.tool(
                        "co_partner_executor_register",
                        {
                            "principal_id": REVIEWER2,
                            "idempotency_key": command_key(k),
                            "expected_revision": str(revision),
                            "engine": "human-review",
                            "capabilities": ["review"],
                            "enabled": enabled,
                            "reason": "fixture profile lifecycle",
                        },
                    )
                    assert reply["ok"], reply

            def settle(exec, k):
                with Client(binary, db, OWNER, evidence_root=records) as owner:
                    item = owner.tool(
                        "co_partner_work_item_get",
                        {"project_id": project, "work_item_id": exec["work_item_id"]},
                    )["result"]["work_item"]
                    target = {
                        "project_id": project,
                        "work_item_id": item["id"],
                        "run_id": item["run_id"],
                        "execution_id": exec["id"],
                        "candidate_epoch": exec["candidate_epoch"],
                        "candidate_sha": sha,
                    }
                    stop = owner.tool(
                        "co_partner_evidence_attest",
                        {
                            **target,
                            "idempotency_key": command_key(k),
                            "kind": "RECONCILIATION",
                            "source": "MANUAL_ATTEST",
                            "conclusion": "PASS",
                            "source_check_ref": "STOPPED",
                            "reason": "observed disposable reviewer stopped",
                        },
                    )
                    assert stop["ok"], stop
                    rec = owner.tool(
                        "co_partner_execution_reconcile",
                        {
                            "project_id": project,
                            "idempotency_key": command_key(k + 1),
                            "execution_id": exec["id"],
                            "outcome": "STOPPED",
                            "evidence_ids": [stop["result"]["id"]],
                            "reason": "independent disposable owner reconciliation",
                        },
                    )
                    assert (
                        rec["ok"]
                        and rec["result"]["work_item"]["state"] == "RETRY_WAIT"
                    ), rec
                    delay = (
                        datetime.fromisoformat(
                            rec["result"]["work_item"]["available_at"]
                        )
                        - datetime.now(timezone.utc)
                    ).total_seconds()
                    if delay > 0:
                        time.sleep(delay + 0.25)

            first = payload["execution"]
            renewed = checked(active_click("续期审核租约", "renew"))
            assert renewed["id"] == first["id"] and int(renewed["heartbeat_seq"]) == 1
            page.reload()
            sec = open_review()
            restored = checked(freshclaim())["execution"]
            assert (
                restored["id"] == first["id"]
                and restored["heartbeat_seq"] == renewed["heartbeat_seq"]
                and restored["lease_expires_at"] == renewed["lease_expires_at"]
            )
            admin_profile(False, 1, 2200)
            refused = active_click("续期审核租约", "renew")
            assert refused.status == 403, refused.status
            assert freshclaim().status == 403
            page.reload()
            sec = open_review()
            assert freshclaim().status == 403
            admin_profile(True, 2, 2201)
            assert freshclaim().status == 409
            settle(first, 2202)
            second = checked(freshclaim())["execution"]
            assert second["id"] != first["id"] and int(second["fence"]) > int(
                first["fence"]
            )
            page.wait_for_timeout(
                max(
                    0,
                    (
                        datetime.fromisoformat(second["lease_expires_at"])
                        - datetime.now(timezone.utc)
                    ).total_seconds()
                    * 1000,
                )
                + 1000
            )
            sec.get_by_role("button", name="重新领取此候选").wait_for()
            assert freshclaim().status == 409
            settle(second, 2204)
            third = checked(freshclaim())["execution"]
            assert third["id"] != second["id"] and int(third["fence"]) > int(
                second["fence"]
            )
            print(
                "PASS: same browser tab renew/reload, revoked reviewer rejected before and after reload, no self-reconciliation, actual 60s expiry and two independently reconciled new fences",
                flush=True,
            )
            sec.locator("fieldset select").first.select_option("PASS")
            checks = sec.locator("fieldset input[type=checkbox]")
            assert checks.count() > 0
            for c in checks.all():
                c.check()
            sec.get_by_label("本人决定").select_option("APPROVE")
            sec.get_by_label("审核理由").fill(
                "Isolated Chromium qualification: checked the displayed candidate SHA and referenced evidence."
            )
            with page.expect_response(
                lambda r: r.url.endswith("/ui/review/submit")
            ) as response:
                sec.get_by_role("button", name="以当前身份提交审核").click()
            res = response.value
            data = res.json()
            assert res.status == 200, ("review status", res.status, data.get("code"))
            assert (
                data["review"]["target_sha"] == sha
                and data["review"]["verdict"] == "APPROVE"
            )
            page.reload()
            browser.close()
        return data["review"]
    finally:
        server.terminate()
        server.wait(timeout=6)
        proxy.shutdown()
        proxy.server_close()
