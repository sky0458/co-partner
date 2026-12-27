#!/usr/bin/env python3
"""Actual 0012 local account -> 0017 identity recovery. Disposable, no real credentials."""
import os
import re
import secrets
import socket
import sqlite3
import ssl
import subprocess
import sys
import tempfile
import uuid
from contextlib import contextmanager
from pathlib import Path

import httpx
import pexpect

from loopback_tls_bridge import start as tls_start


def port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


def local_tty(binary, db, env, command, args=(), confirm=None, password=None,
              proof=None, recovery=False, ok=True):
    child = pexpect.spawn(binary, [command, str(db), *args], encoding="utf8",
                          env=env, timeout=45)
    try:
        if confirm:
            child.expect_exact("Type exactly " + confirm + " to confirm the inspected local action.")
            child.sendline(confirm)
        if proof:
            child.expect_exact("Current one-time recovery credential: " if recovery else
                               "Current account password: ")
            child.sendline(proof)
        if password:
            child.expect_exact("New account password (minimum 14 characters): ")
            child.sendline(password)
            child.expect_exact("Repeat new account password: ")
            child.sendline(password)
        child.expect(pexpect.EOF)
        out = child.before
        child.close()
        assert (child.exitstatus == 0) == ok, (command, child.exitstatus)
        return out
    finally:
        if child.isalive():
            child.terminate(force=True)


@contextmanager
def temporary_https(binary, db, env, root, outer):
    cert, private = root / "tls-ca.pem", root / "tls-private.pem"
    subprocess.run(["openssl", "req", "-x509", "-newkey", "rsa:2048",
                    "-nodes", "-days", "1", "-subj", "/CN=127.0.0.1",
                    "-addext", "subjectAltName=IP:127.0.0.1",
                    "-keyout", str(private), "-out", str(cert)],
                   check=True, capture_output=True)
    tls = ssl.create_default_context(cafile=str(cert))
    server = subprocess.Popen([binary, "serve-http", str(db)], env=env,
                              stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
    proxy = None
    try:
        line = server.stderr.readline()
        actual = re.search(r"listening at 127\.0\.0\.1:(\d+)", line)
        assert actual, "candidate did not start"
        proxy = tls_start(int(actual[1]), outer, cert, private)
        yield tls
    finally:
        if proxy:
            proxy.shutdown()
            proxy.server_close()
        server.terminate()
        server.wait(timeout=12)


def env_for(origin):
    return {**os.environ, "CO_PARTNER_LOCAL_OPERATOR": "1",
            "CO_PARTNER_ORIGIN": origin, "CO_PARTNER_HTTP_ENABLED": "1",
            "CO_PARTNER_HTTP_BIND": "127.0.0.1:0", "TOKIO_WORKER_THREADS": "2",
            "CO_PARTNER_WORKBENCH_ASSETS":
                str(Path(__file__).resolve().parents[1] / "frontend-svelte/build")}


def web_login(client, login, password, origin, valid=True):
    client.cookies.clear()
    status = client.get("/ui/web/status")
    csrf = status.json()["csrf"]
    response = client.post("/ui/web/login", json={"login": login, "password": password,
                                                  "csrf": csrf},
                           headers={"Origin": origin, "X-CP-CSRF": csrf})
    if not valid:
        assert response.status_code in (401, 403), response.status_code
        assert not client.get("/ui/web/status").json()["authenticated"]
        return None, None
    assert response.status_code == 200, response.status_code
    session = response.json()["session"]
    raw = response.cookies.get("__Host-cp_web_session")
    assert raw and len(raw.split(".")) == 3
    flags = response.headers["set-cookie"]
    assert all(f in flags for f in ("Secure", "HttpOnly", "SameSite=Strict", "Max-Age=604800"))
    assert client.get("/ui/web/status").json()["session"]["principal_id"] == session["principal_id"]
    return {"Cookie": "__Host-cp_web_session=" + raw, "Origin": origin,
            "X-CP-CSRF": session["csrf"]}, session


def assert_legacy_credentials_gone(c):
    tables = {row[0] for row in c.execute("SELECT name FROM sqlite_master WHERE type='table'")}
    assert not any(name.startswith("oauth_") for name in tables)
    assert {"identity_accounts", "mcp_invitations", "mcp_clients", "mcp_access_keys"} <= tables
    assert c.execute("PRAGMA integrity_check").fetchone() == ("ok",)
    assert not c.execute("PRAGMA foreign_key_check").fetchall()


def main():
    old, new = [str(Path(x).resolve()) for x in sys.argv[1:]]
    with tempfile.TemporaryDirectory(prefix="cp-recovery-0012-") as temp:
        root = Path(temp)
        db = root / "private.sqlite"
        outer = port()
        origin = f"https://127.0.0.1:{outer}"
        env = env_for(origin)
        old_env = {**env, "CO_PARTNER_NATIVE_OAUTH_ORIGIN": origin, "CO_PARTNER_NATIVE_ONLY": "1"}
        original = "old-" + secrets.token_urlsafe(24)
        changed = "changed-" + secrets.token_urlsafe(24)
        local_tty(old, db, old_env, "oauth-init", confirm="INITIALIZE NATIVE OAUTH")
        out = local_tty(old, db, old_env, "oauth-enroll-admin",
                        ["oldadmin", "Legacy native admin"], "ENROLL oldadmin", original)
        pid = re.search(r"Principal UUID: ([0-9a-f-]{36})", out).group(1)
        # Mint a real historical machine credential before migration. It is not
        # sufficient to test only a malformed string or an empty legacy token table.
        actor = str(uuid.uuid4())
        subprocess.run([old, "provision-executor", str(db), actor, origin,
                        "migration-agent", "Migration agent"], env=old_env,
                       check=True, capture_output=True)
        machine = local_tty(old, db, old_env, "oauth-register-service",
                            ["migration-service", actor], "REGISTER migration-service")
        machine_secret = re.search(r"shown once on this local terminal; store securely\): ([\w-]{43})", machine).group(1)
        mcp_req = {"jsonrpc": "2.0", "id": 1, "method": "tools/list"}
        mcp_headers = {"Accept": "application/json, text/event-stream",
                       "MCP-Protocol-Version": "2025-11-25"}
        with temporary_https(old, db, old_env, root, outer) as tls:
            with httpx.Client(base_url=origin, verify=tls, trust_env=False, timeout=12,
                              limits=httpx.Limits(max_keepalive_connections=0)) as h:
                token_response = h.post("/oauth/token", auth=("migration-service", machine_secret),
                                        data={"grant_type": "client_credentials",
                                              "resource": origin + "/mcp",
                                              "scope": "co-partner:mcp"})
                assert token_response.status_code == 200, token_response.status_code
                old_token = token_response.json()["access_token"]
                prior = h.post("/mcp", json=mcp_req, headers={**mcp_headers,
                               "Authorization": "Bearer " + old_token})
                assert prior.status_code == 200 and len(prior.json()["result"]["tools"]) == 41
        with sqlite3.connect(db) as c:
            assert c.execute("SELECT count(*) FROM oauth_tokens").fetchone()[0] > 0
            assert c.execute("SELECT max(version) FROM _sqlx_migrations WHERE success=1").fetchone() == (12,)
            principal = c.execute("SELECT * FROM principals WHERE id=?", (pid,)).fetchone()
            account = c.execute("SELECT password_phc,is_admin,enabled FROM oauth_accounts WHERE principal_id=?", (pid,)).fetchone()

        # A real failed recovery must run the migration, but no new recovery credential
        # may be obtained from a legacy NULL digest without the current password.
        local_tty(new, db, env, "account-recover-login", ["oldadmin"], ok=False)
        with sqlite3.connect(db) as c:
            assert c.execute("SELECT max(version) FROM _sqlx_migrations WHERE success=1").fetchone() == (17,)
            assert c.execute("SELECT recovery_digest,credential_checkpoint FROM identity_accounts WHERE principal_id=?", (pid,)).fetchone() == (None, None)
            assert c.execute("SELECT password_phc,is_admin,enabled FROM identity_accounts WHERE principal_id=?", (pid,)).fetchone() == account
            assert_legacy_credentials_gone(c)
            assert c.execute("SELECT id,issuer,kind,enabled FROM principals WHERE id=?", (actor,)).fetchone() == (actor, origin, "EXECUTOR", 1)
            assert c.execute("SELECT count(*) FROM mcp_access_keys").fetchone() == (0,)

        receipt = local_tty(new, db, env, "account-change-password", ["oldadmin"],
                            "CHANGE PASSWORD oldadmin", changed, proof=original)
        checkpoint = re.search(r"Credential checkpoint \(non-secret, retain in independently current audit\): ([0-9a-f-]{36})", receipt).group(1)
        code = re.search(r"Recovery credential \(shown once on this private terminal; save separately\): ([\w-]{43})", receipt).group(1)
        assert original not in receipt and changed not in receipt
        with sqlite3.connect(db) as c:
            latest = c.execute("SELECT password_phc,is_admin,enabled,recovery_digest,credential_revision,credential_checkpoint FROM identity_accounts WHERE principal_id=?", (pid,)).fetchone()
            assert latest[0] != account[0] and latest[1:3] == account[1:3] and len(latest[3]) == 64 and latest[3] != code and latest[4:] == (2, checkpoint)
            assert c.execute("SELECT * FROM principals WHERE id=?", (pid,)).fetchone() == principal
            assert c.execute("SELECT count(*) FROM project_members WHERE principal_id=?", (pid,)).fetchone() == (0,)
            assert_legacy_credentials_gone(c)

        # The migrated user's current password must really mint a new Web JWT, with
        # exactly the same principal and admin role, not a substitute owner/actor.
        with temporary_https(new, db, env, root, outer) as tls:
            with httpx.Client(base_url=origin, verify=tls, trust_env=False, timeout=12,
                              limits=httpx.Limits(max_keepalive_connections=0)) as h:
                web_login(h, "oldadmin", original, origin, valid=False)
                headers, session = web_login(h, "oldadmin", changed, origin)
                assert session["principal_id"] == pid and session["admin"] is True
                assert h.post("/oauth/token", auth=("migration-service", machine_secret),
                              data={"grant_type": "client_credentials",
                                    "resource": origin + "/mcp",
                                    "scope": "co-partner:mcp"}).status_code == 404
                assert h.post("/mcp", json=mcp_req, headers={**mcp_headers,
                              "Authorization": "Bearer " + old_token}).status_code == 401
                assert h.post("/mcp", headers={"Authorization": "Bearer " + headers["Cookie"].split("=", 1)[1]}).status_code == 401

        print("PASS: actual prior 0012 account -> 0017 single identity/Access Key schema; "
              "NULL recovery fails closed, known current password in actual TTY establishes "
              "first recovery/checkpoint and rotates PHC; old UUID, issuer, subject, admin "
              "and lack of project roles preserved. Old password rejected, new real Web JWT valid; "
              "previously valid real 0012 service token now refused, OAuth endpoint absent "
              "and browser JWT cannot authenticate MCP.")


if __name__ == "__main__":
    main()
