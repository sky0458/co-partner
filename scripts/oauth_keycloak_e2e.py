#!/usr/bin/env python3
"""Real upstream Keycloak, PKCE, revocation, introspection, MCP and TLS in isolated synthetic accounts.
Generated ephemeral credentials never printed. Not the real Muse product, Dot, 104, or a human review.
Requires Python requests, java 21 and openssl; invoke with official unpacked kc.sh and tested binary.
"""
import shutil, statistics, resource as usage
import argparse, base64, hashlib, http.client, http.server, json, os, re, secrets, signal, socket, ssl, subprocess, sys, tempfile, threading, time, uuid
from html.parser import HTMLParser
from pathlib import Path
from urllib.parse import urlsplit, parse_qs, urljoin
import requests

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "ops/oauth"))
from keycloak_realm import realm, public_client
from loopback_tls_bridge import start as tls_bridge
from mcp_stdio_smoke import Client, key as ikey, policy


class Form(HTMLParser):
    def __init__(self):
        super().__init__()
        self.action = None

    def handle_starttag(self, t, a):
        x = dict(a)
        if t == "form" and x.get("id") == "kc-form-login":
            self.action = x.get("action")


def port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("kc")
    parser.add_argument("binary")
    a = parser.parse_args()
    kc = str(Path(a.kc).resolve())
    binary = str(Path(a.binary).resolve())
    server = None
    issuer_proc = None
    bridge = None
    with tempfile.TemporaryDirectory(prefix="cp-federation-") as td:
        d = Path(td)
        private_as = d / "keycloak"
        shutil.copytree(
            Path(kc).parents[1], private_as, ignore=shutil.ignore_patterns("data")
        )
        kc = str(private_as / "bin/kc.sh")
        times = {"login": [], "refresh": []}
        db = str(d / "fixture.db")
        sec = secrets.token_urlsafe(40)
        key = d / "tls-key"
        crt = d / "tls-crt"
        rs_secret = d / "rs"
        rs_secret.write_text(sec)
        rs_secret.chmod(0o600)
        # A dedicated ephemeral CA signs a distinct, non-CA server leaf. Rustls correctly rejects a CA used as a server certificate.
        ca = d / "fixture-ca.crt"
        ca_key = d / "fixture-ca.key"
        req = d / "leaf.csr"
        ext = d / "leaf.ext"
        ext.write_text(
            "basicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature,keyEncipherment\nextendedKeyUsage=serverAuth\nsubjectAltName=DNS:localhost,IP:127.0.0.1\n"
        )
        for cmd in (
            [
                "req",
                "-x509",
                "-newkey",
                "rsa:2048",
                "-nodes",
                "-days",
                "1",
                "-subj",
                "/CN=CP disposable fixture CA",
                "-addext",
                "basicConstraints=critical,CA:TRUE",
                "-addext",
                "keyUsage=critical,keyCertSign,cRLSign",
                "-keyout",
                str(ca_key),
                "-out",
                str(ca),
            ],
            [
                "req",
                "-new",
                "-newkey",
                "rsa:2048",
                "-nodes",
                "-subj",
                "/CN=localhost",
                "-keyout",
                str(key),
                "-out",
                str(req),
            ],
            [
                "x509",
                "-req",
                "-in",
                str(req),
                "-CA",
                str(ca),
                "-CAkey",
                str(ca_key),
                "-CAcreateserial",
                "-days",
                "1",
                "-extfile",
                str(ext),
                "-out",
                str(crt),
            ],
        ):
            subprocess.run(["openssl", *cmd], check=True, capture_output=True)
        apiport = port()
        asport = port()
        site = "https://localhost:" + str(apiport)
        asbase = "https://localhost:" + str(asport)
        issuer = asbase + "/realms/cp-qualification"
        resource = site + "/mcp"
        r = realm("cp-qualification", site)
        accounts = {}
        ids = {}
        passwords = {}
        client_ids = ["co-partner-workbench", "synthetic-muse", "synthetic-dot"]
        r["clients"][1]["secret"] = sec
        r["users"] = []
        for i, c in enumerate(client_ids):
            if i:
                r["clients"].append(public_client(c, site + "/oauth/callback"))
            name = "fixture" + str(i)
            ident = str(uuid.uuid4())
            pw = secrets.token_urlsafe(30)
            accounts[c] = name
            ids[c] = ident
            passwords[c] = pw
            r["users"].append(
                {
                    "id": ident,
                    "username": name,
                    "email": name + "@example.invalid",
                    "emailVerified": True,
                    "firstName": "Test",
                    "lastName": str(i),
                    "enabled": True,
                    "credentials": [
                        {"type": "password", "value": pw, "temporary": False}
                    ],
                    "requiredActions": [],
                }
            )
        # Unique provider state, never import into the caller's real Keycloak data directory.
        imports = private_as / "data" / "import"
        imports.mkdir(parents=True)
        (imports / "cp-qualification-realm.json").write_text(json.dumps(r))
        logfile = (d / "as.log").open("w")
        session = requests.Session()
        session.trust_env = False
        session.verify = str(ca)
        try:
            env = {
                **os.environ,
                "JAVA_OPTS_APPEND": "-Xms90m -Xmx384m -XX:ActiveProcessorCount=2 -Dkc.home.dir="
                + str(Path(kc).parents[1])
                + " -Dkc.data.dir="
                + str(d / "data"),
            }
            start = time.monotonic()
            issuer_proc = subprocess.Popen(
                [
                    kc,
                    "start",
                    "--http-enabled=false",
                    "--http-host=127.0.0.1",
                    "--https-port=" + str(asport),
                    "--https-certificate-file=" + str(crt),
                    "--https-certificate-key-file=" + str(key),
                    "--hostname=" + asbase,
                    "--import-realm",
                    "--cache=local",
                    "--db=dev-mem",
                ],
                env=env,
                stdout=logfile,
                stderr=logfile,
                start_new_session=True,
            )
            metadata = issuer + "/.well-known/openid-configuration"
            for i in range(120):
                if issuer_proc.poll() is not None:
                    raise RuntimeError("isolated Keycloak startup failed")
                try:
                    x = session.get(metadata, timeout=2)
                    if x.status_code == 200:
                        break
                except requests.RequestException:
                    pass
                time.sleep(1)
            else:
                raise RuntimeError("realm discovery timed out")
            cold = time.monotonic() - start
            m = x.json()
            assert (
                m["issuer"] == issuer
                and "S256" in m["code_challenge_methods_supported"]
            )
            idenv = {**os.environ, "CO_PARTNER_LOCAL_OPERATOR": "1"}
            for c in client_ids:
                subprocess.run(
                    [
                        binary,
                        (
                            "provision-human"
                            if c == client_ids[0]
                            else "provision-executor"
                        ),
                        db,
                        ids[c],
                        issuer,
                        ids[c],
                        accounts[c],
                    ],
                    env=idenv,
                    check=True,
                    capture_output=True,
                )
            # A distinct synthetic admin seeds a fresh project through the normal MCP API, never SQL.
            admin_id = str(uuid.uuid4())
            subprocess.run(
                [
                    binary,
                    "provision-human",
                    db,
                    admin_id,
                    issuer,
                    "fixture-provisioner",
                    "fixture admin",
                ],
                env=idenv,
                check=True,
                capture_output=True,
            )
            with Client(binary, db, admin_id, admin=True) as adm:
                registered = adm.tool(
                    "co_partner_project_register",
                    {
                        "idempotency_key": ikey(1),
                        "slug": "oauth-fixture",
                        "name": "OAuth fixture",
                        "repository_url": "https://example.invalid/repo",
                        "target_ref": "refs/heads/main",
                        "owner_principal_id": ids[client_ids[0]],
                        "policy": policy(),
                    },
                )
                assert registered["ok"]
                project = registered["result"]["project"]["id"]
            with Client(binary, db, ids[client_ids[0]]) as owner:
                for j, c in enumerate(client_ids[1:]):
                    out = owner.tool(
                        "co_partner_project_member_set",
                        {
                            "project_id": project,
                            "idempotency_key": ikey(3 + j),
                            "principal_id": ids[c],
                            "expected_revision": str(j + 1),
                            "roles": ["READER"],
                            "enabled": True,
                            "reason": "Isolated, read-only functional acceptance",
                        },
                    )
                    assert out["ok"], out.get("error")
                task_title = "OAuth qualification task"
                created = owner.tool(
                    "co_partner_requirement_create",
                    {
                        "project_id": project,
                        "idempotency_key": ikey(10),
                        "external_ref": "oauth-wire",
                        "title": task_title,
                        "body_markdown": "isolated",
                        "acceptance_criteria": [
                            {"id": "scope", "text": "query own task"}
                        ],
                    },
                )
                assert created["ok"]
                reqid = created["result"]["requirement"]["id"]
            cfg = {
                "issuer": issuer,
                "resource": resource,
                "introspection_endpoint": m["introspection_endpoint"],
                "introspection_client_id": resource,
                "introspection_secret_file": str(rs_secret),
                "ca_pem_file": str(ca),
                "workbench_client_id": client_ids[0],
                "clients": {
                    c: {
                        "kind": "HUMAN" if c == client_ids[0] else "EXECUTOR",
                        "subjects": [ids[c]],
                    }
                    for c in client_ids
                },
            }
            config = d / "provider.json"
            config.write_text(json.dumps(cfg))
            config.chmod(0o600)
            modulus = (
                subprocess.check_output(
                    ["openssl", "rsa", "-in", str(key), "-noout", "-modulus"],
                    stderr=subprocess.DEVNULL,
                )
                .decode()
                .strip()
                .split("=")[1]
            )
            n = base64.urlsafe_b64encode(bytes.fromhex(modulus)).decode().rstrip("=")
            jwks = d / "legacy.pub"
            jwks.write_text(
                json.dumps(
                    {
                        "keys": [
                            {
                                "kty": "RSA",
                                "alg": "RS256",
                                "kid": "fixture",
                                "use": "sig",
                                "n": n,
                                "e": "AQAB",
                            }
                        ]
                    }
                )
            )
            jwks.chmod(0o600)
            server = subprocess.Popen(
                [binary, "serve-http", db],
                env={
                    **idenv,
                    "CO_PARTNER_WORKBENCH_ASSETS": str(
                        Path(__file__).resolve().parents[1] / "frontend-svelte/build"
                    ),
                    "CO_PARTNER_HTTP_ENABLED": "1",
                    "CO_PARTNER_HTTP_BIND": "127.0.0.1:0",
                    "CO_PARTNER_OAUTH_RESOURCE": "https://legacy.example.invalid/mcp",
                    "CO_PARTNER_OAUTH_ISSUER": "https://old.example.invalid",
                    "CO_PARTNER_OAUTH_JWKS_FILE": str(jwks),
                    "CO_PARTNER_FEDERATED_PROFILE": str(config),
                },
                stderr=subprocess.PIPE,
                text=True,
            )
            line = server.stderr.readline()
            q = re.search(r"listening at 127\.0\.0\.1:(\d+)", line)
            assert q, "RS did not start"
            up = int(q.group(1))
            bridge = tls_bridge(up, apiport, crt, key)
            info = session.get(
                site + "/.well-known/oauth-protected-resource/mcp", timeout=5
            )
            assert info.ok and info.json()["resource"] == resource

            def code(c, wrong=False):
                browser = requests.Session()
                browser.trust_env = False
                browser.verify = str(ca)
                t0 = time.monotonic()
                v = secrets.token_urlsafe(56)
                state = secrets.token_urlsafe(18)
                challenge = (
                    base64.urlsafe_b64encode(hashlib.sha256(v.encode()).digest())
                    .rstrip(b"=")
                    .decode()
                )
                redirect = site + "/oauth/callback"
                args = {
                    "client_id": c,
                    "redirect_uri": redirect,
                    "response_type": "code",
                    "scope": "co-partner:mcp",
                    "resource": resource,
                    "state": state,
                    "code_challenge_method": "S256",
                    "code_challenge": challenge,
                }
                x = browser.get(m["authorization_endpoint"], params=args, timeout=8)
                form = Form()
                form.feed(x.text)
                assert form.action, "IdP did not present its real login form"
                x = browser.post(
                    form.action,
                    data={"username": accounts[c], "password": passwords[c]},
                    allow_redirects=False,
                    timeout=8,
                )
                assert x.status_code in (302, 303), "IdP did not issue a redirect"
                u = urlsplit(x.headers["Location"])
                q = parse_qs(u.query)
                assert (
                    u.netloc == urlsplit(site).netloc
                    and q["state"] == [state]
                    and q.get("code")
                )
                t = session.post(
                    m["token_endpoint"],
                    data={
                        "grant_type": "authorization_code",
                        "code": q["code"][0],
                        "code_verifier": secrets.token_urlsafe(56) if wrong else v,
                        "client_id": c,
                        "redirect_uri": redirect,
                        "resource": resource,
                    },
                    timeout=8,
                )
                if wrong:
                    assert t.status_code == 400
                    return
                assert t.ok, "code exchange rejected"
                times["login"].append(time.monotonic() - t0)
                return t.json()

            def rpc(tok, method="tools/list", params=None):
                h = {
                    "Connection": "close",
                    "Authorization": "Bearer " + tok,
                    "Origin": site,
                    "Accept": "application/json, text/event-stream",
                    "MCP-Protocol-Version": "2025-11-25",
                }
                return session.post(
                    resource,
                    headers=h,
                    json={
                        "jsonrpc": "2.0",
                        "id": 1,
                        "method": method,
                        "params": params or {},
                    },
                    timeout=7,
                )

            def active(tok):
                x = session.post(
                    m["introspection_endpoint"],
                    data={"client_id": resource, "client_secret": sec, "token": tok},
                    timeout=7,
                )
                assert x.ok
                return x.json()

            code(client_ids[1], True)
            tokens = {c: code(c) for c in client_ids}
            for c, t in tokens.items():
                f = active(t["access_token"])
                print(
                    "fixture introspection:",
                    c,
                    "active",
                    f.get("active"),
                    "issuer",
                    f.get("iss") == issuer,
                    "audience",
                    f.get("aud") == resource or f.get("aud") == [resource],
                    "subject",
                    f.get("sub") == ids[c],
                    "client",
                    f.get("client_id") == c,
                    "type",
                    f.get("token_type"),
                    "scope",
                    "co-partner:mcp" in f.get("scope", "").split(),
                    "ttl",
                    f.get("exp", 0) - f.get("iat", 0),
                    flush=True,
                )
                resp = rpc(t["access_token"])
                assert resp.status_code == 200, ("real MCP response", resp.status_code)
                payload = (
                    resp.json()
                    if "application/json" in resp.headers.get("Content-Type", "")
                    else json.loads(
                        next(
                            l[6:]
                            for l in resp.text.splitlines()
                            if l.startswith("data: ")
                        )
                    )
                )
                assert len(payload["result"]["tools"]) == 41
                read = rpc(
                    t["access_token"],
                    "tools/call",
                    {
                        "name": "co_partner_requirement_get",
                        "arguments": {"project_id": project, "requirement_id": reqid},
                    },
                )
                envelope = (
                    read.json()
                    if "application/json" in read.headers.get("Content-Type", "")
                    else json.loads(
                        next(
                            l[6:]
                            for l in read.text.splitlines()
                            if l.startswith("data: ")
                        )
                    )
                )
                assert (
                    envelope["result"]["structuredContent"]["result"]["requirement"][
                        "id"
                    ]
                    == reqid
                )

                t0 = time.monotonic()
                newer = session.post(
                    m["token_endpoint"],
                    data={
                        "grant_type": "refresh_token",
                        "client_id": c,
                        "refresh_token": t["refresh_token"],
                        "resource": resource,
                    },
                    timeout=8,
                )
                assert newer.ok
                times["refresh"].append(time.monotonic() - t0)
                nt = newer.json()
                assert (
                    nt["refresh_token"] != t["refresh_token"]
                    and rpc(nt["access_token"]).ok
                )
                tokens[c] = nt
            one = client_ids[1]
            rev = session.post(
                m["revocation_endpoint"],
                data={
                    "client_id": one,
                    "token": tokens[one]["refresh_token"],
                    "token_type_hint": "refresh_token",
                },
                timeout=8,
            )
            assert rev.ok
            assert (
                not active(tokens[one]["access_token"])["active"]
                and rpc(tokens[one]["access_token"]).status_code == 401
            )
            assert rpc(tokens[client_ids[2]]["access_token"]).status_code == 200
            if os.environ.get("OBSERVER_CHROME"):
                pub = subprocess.run(
                    ["openssl", "x509", "-in", str(crt), "-pubkey", "-noout"],
                    capture_output=True,
                    check=True,
                ).stdout
                der = subprocess.run(
                    ["openssl", "pkey", "-pubin", "-outform", "DER"],
                    input=pub,
                    capture_output=True,
                    check=True,
                ).stdout
                inp = {
                    "site": site,
                    "issuer": issuer,
                    "pin": base64.b64encode(hashlib.sha256(der).digest()).decode(),
                    "user": accounts[client_ids[0]],
                    "pw": passwords[client_ids[0]],
                    "title": task_title,
                }
                subprocess.run(
                    [
                        "python3",
                        str(Path(__file__).with_name("oauth_browser_fixture.py")),
                    ],
                    input=json.dumps(inp),
                    text=True,
                    check=True,
                )
            snapshot = Path("/proc") / str(issuer_proc.pid)
            rss = dict(
                line.split(":", 1)
                for line in (snapshot / "status").read_text().splitlines()
                if ":" in line
            )
            stat = (snapshot / "stat").read_text().rsplit(")", 1)[1].strip().split()
            cpu = (int(stat[11]) + int(stat[12])) / os.sysconf("SC_CLK_TCK")
            print(
                "fixture x86_64 cold start seconds=%.2f; JVM RSS/HWM KiB=%s/%s; cumulative JVM cpu seconds=%.2f; three real login exchanges median ms=%.2f; rotating refresh median ms=%.2f"
                % (
                    cold,
                    rss.get("VmRSS", "").strip(),
                    rss.get("VmHWM", "").strip(),
                    cpu,
                    1000 * statistics.median(times["login"]),
                    1000 * statistics.median(times["refresh"]),
                )
            )
            print(
                "PASS: upstream Keycloak PKCE negative + three isolated authorizations, 41 real MCP methods over TLS, rotating renewals and client-isolated revocation"
            )
        finally:
            if bridge:
                bridge.shutdown()
                bridge.server_close()
            if server:
                server.terminate()
                server.wait(timeout=10)
            if issuer_proc and issuer_proc.poll() is None:
                os.killpg(issuer_proc.pid, signal.SIGTERM)
                issuer_proc.wait(timeout=30)
            logfile.close()


if __name__ == "__main__":
    main()
