"""Interactive Chromium acceptance on a disposable SQLite project only; never a human approval."""

import base64, hashlib, json, os, re, selectors, socket, socketserver, ssl, subprocess, threading, time
from pathlib import Path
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
            page.get_by_label("访问令牌").fill(fixture_token("reviewer2"))
            page.get_by_role("button", name="连接", exact=True).click()
            page.get_by_placeholder("标题或外部引用").fill("wire-report")
            page.locator("tr").filter(has_text=requirement[:8]).get_by_role(
                "button", name="需求", exact=True
            ).click()
            sec = page.get_by_role("region", name="人工审核").filter(has_text=sha)
            details = page.get_by_label("需求详情", exact=True)
            # The new server orders actionable REVIEW items on the first detail page.
            # Wait for the *new* subscription, not buttons from the previous empty/old snapshot.
            details.locator("[data-fact-kind=requirement]").wait_for()
            visible_items = details.locator("[data-fact-kind=item]").all_inner_texts()
            if not sec.count():
                print(
                    "fixture selected first-page items",
                    visible_items[:3],
                    "regions",
                    details.get_by_role("region").all_inner_texts()[:1],
                    flush=True,
                )
            sec.get_by_text(sha, exact=True).wait_for()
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
