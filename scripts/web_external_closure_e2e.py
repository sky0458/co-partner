"""Real Chromium, default server, loopback TLS/WSS, Owner external closure.

All accounts, repository, SQLite database and certificates are disposable. No
production state, fixture-only mutation endpoint, or synthetic browser response.
"""
import base64
import hashlib
import json
import os
import re
import sqlite3
import ssl
import subprocess
import tempfile
import uuid
from pathlib import Path
from urllib.parse import urlsplit

import httpx
from playwright.sync_api import expect, sync_playwright
from loopback_tls_bridge import start as tls_start
from mcp_stdio_smoke import policy
from qualification_accounts import actors
from web_admin_e2e import browser_login, port, web_headers


def uid():
    return str(uuid.uuid4())


def main(binary):
    binary = str(Path(binary).resolve())
    assets = Path(__file__).resolve().parents[1] / "frontend-svelte/build"
    assert (assets / "index.html").is_file(), "build static frontend first"
    with tempfile.TemporaryDirectory(prefix="cp-external-closure-web-") as tmp:
        root = Path(tmp)
        db = str(root / "control.sqlite")
        outer = port()
        origin = f"https://127.0.0.1:{outer}"
        repo = root / "repository"
        repo.mkdir(mode=0o700)
        workspace = root / "workspaces"
        workspace.mkdir(mode=0o700)
        repo_url = "https://example.invalid/external-closure-fixture"

        def git(*args):
            return subprocess.check_output(["git", "-C", str(repo), *args], stderr=subprocess.DEVNULL, text=True).strip()

        git("init", "-b", "main")
        git("remote", "add", "origin", repo_url)
        git("-c", "user.name=fixture", "-c", "user.email=fixture@example.invalid", "commit", "--allow-empty", "-m", "base")
        sha = git("rev-parse", "HEAD")
        registry = root / "trusted-git.json"

        def bind(projects):
            registry.write_text(json.dumps([{"repository_url": repo_url, "checkout": str(repo), "workspace_root": str(workspace), "projects": projects}]))
            registry.chmod(0o600)

        bind([uid()])
        env = {**os.environ, "CO_PARTNER_LOCAL_OPERATOR": "1", "CO_PARTNER_ORIGIN": origin,
               "CO_PARTNER_HTTP_ENABLED": "1", "CO_PARTNER_HTTP_BIND": "127.0.0.1:0",
               "CO_PARTNER_WORKBENCH_ASSETS": str(assets), "CO_PARTNER_GIT_REGISTRY": str(registry),
               "TOKIO_WORKER_THREADS": "2"}
        env.pop("CO_PARTNER_TRUSTED_GIT_URL", None)
        env.pop("CO_PARTNER_TRUSTED_GIT_CHECKOUT", None)
        users = actors(binary, db, origin, ["admin", "reader"])
        owner, reader = users["admin"], users["reader"]
        cert, pk = root / "ca.pem", root / "key.pem"
        subprocess.run(["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1", "-subj", "/CN=127.0.0.1", "-addext", "subjectAltName=IP:127.0.0.1", "-keyout", str(pk), "-out", str(cert)], check=True, capture_output=True)
        spki = subprocess.check_output(["openssl", "pkey", "-pubin", "-outform", "DER"], input=subprocess.check_output(["openssl", "x509", "-in", str(cert), "-pubkey", "-noout"]))
        spki_hash = base64.b64encode(hashlib.sha256(spki).digest()).decode()
        tls = ssl.create_default_context(cafile=str(cert))
        server = proxy = None

        def launch():
            nonlocal server, proxy
            server = subprocess.Popen([binary, "serve-http", db], env=env, stderr=subprocess.PIPE, stdout=subprocess.DEVNULL, text=True)
            line = server.stderr.readline()
            match = re.search(r"listening at 127\.0\.0\.1:(\d+)", line)
            assert match, "disposable service did not start"
            proxy = tls_start(int(match.group(1)), outer, cert, pk)

        def stop():
            nonlocal server, proxy
            if proxy:
                proxy.shutdown()
                proxy.server_close()
                proxy = None
            if server:
                server.terminate()
                server.wait(timeout=12)
                server = None

        def client():
            return httpx.Client(base_url=origin, verify=tls, trust_env=False, timeout=15, limits=httpx.Limits(max_keepalive_connections=0))

        def business(h, header, action, inputs, expected=200):
            response = h.post("/ui/manage/business", headers=header, json={"action": action, "input": inputs})
            if expected is None:
                assert not response.is_success, action
            else:
                assert response.status_code == expected, (action, response.status_code, response.json().get("error"))
            return response.json()

        try:
            launch()
            with sync_playwright() as play:
                browser = play.chromium.launch(executable_path=os.environ.get("OBSERVER_CHROME", "/usr/bin/chromium"), args=["--no-sandbox", f"--ignore-certificate-errors-spki-list={spki_hash}"], headless=True)
                owner_page = browser.new_page(viewport={"width": 1360, "height": 900})
                reader_page = browser.new_page(viewport={"width": 1360, "height": 900})
                page_errors = []
                for page in (owner_page, reader_page):
                    page.on("pageerror", lambda e: page_errors.append(str(e)))
                owner_page.goto(origin)
                owner_token, csrf = browser_login(owner_page, owner["login"], owner["password"])
                header = web_headers(owner_token, csrf, origin)
                with client() as h:
                    registered = business(h, header, "projectCreate", {"idempotency_key":uid(), "slug":"external-closure", "name":"External closure fixture", "repository_url":repo_url, "target_ref":"refs/heads/main", "owner_principal_id":owner["id"], "policy":policy()})
                    project = registered["project"]["id"]
                    business(h, header, "memberSet", {"project_id":project, "idempotency_key":uid(), "expected_revision":registered["project"]["revision"], "principal_id":reader["id"], "roles":["READER"], "enabled":True, "reason":"Disposable real reader"})
                stop()
                bind([project])
                launch()
                criteria = [{"id":"one", "text":"Real external fact, not platform acceptance"}]
                with client() as h:
                    def create(title):
                        created = business(h, header, "requirementCreate", {"idempotency_key":uid(), "project_id":project, "title":title, "body_markdown":"Real fixture requirement", "acceptance_criteria":criteria, "references":[], "priority":50})
                        return {**created["requirement"],"title":created["version"]["title"]}
                    draft = create("Fixture draft external completion")
                    ready = create("Fixture ready superseded")
                    waiting = create("Fixture reader forbidden closure")
                    ready_result = business(h, header, "requirementActivate", {"idempotency_key":uid(), "project_id":project, "requirement_id":ready["id"], "expected_revision":ready["revision"], "version":"1", "base_sha":sha, "plan":None, "rerun_from":None})
                    run = ready_result["run"]

                def show(page, requirement):
                    page.goto(origin + "/requirements/" + project + "/" + requirement["id"])
                    drawer = page.get_by_test_id("requirement-drawer")
                    expect(drawer.get_by_role("heading", name=requirement["title"], exact=True)).to_be_visible(timeout=20000)
                    return drawer

                # Real non-owner login, visible requirement but no destructive action.
                reader_page.goto(origin)
                reader_token, reader_csrf = browser_login(reader_page, reader["login"], reader["password"])
                reader_header = web_headers(reader_token, reader_csrf, origin)
                readonly = show(reader_page, waiting)
                expect(readonly.get_by_text("草稿", exact=True).first).to_be_visible(timeout=20000)
                expect(readonly.get_by_role("button", name="外部结案", exact=True)).to_have_count(0)
                with client() as h:
                    business(h, reader_header, "requirementCloseExternal", {"project_id":project, "requirement_id":waiting["id"], "expected_revision":waiting["revision"], "expected_version":"1", "idempotency_key":uid(), "disposition":"EXTERNAL_COMPLETED", "reason":"forbidden", "evidence_refs":[{"label":"fixture", "uri":"https://example.invalid/external/reader", "sha256":None}]}, expected=None)

                for requirement, disposition, badge, reason in [
                    (draft, "EXTERNAL_COMPLETED", "外部完成", "Actual external completion, no platform execution"),
                    (ready, "SUPERSEDED", "已被替代", "Actual replacement of unexecuted plan"),
                ]:
                    drawer = show(owner_page, requirement)
                    drawer.get_by_role("button", name="外部结案", exact=True).click(timeout=20000)
                    dialog = owner_page.get_by_role("dialog", name="外部结案", exact=True)
                    confirm = dialog.get_by_role("button", name="确认外部结案", exact=True)
                    expect(confirm).to_be_disabled()
                    dialog.get_by_label("结案类型（必选）").select_option(disposition)
                    dialog.get_by_label("真实结案原因").fill(reason)
                    dialog.get_by_label("证据 1 名称").fill("Actual external fixture reference")
                    dialog.get_by_label("证据 1 HTTPS 地址").fill("https://example.invalid/external/result")
                    dialog.get_by_text("我确认上述外部事实真实，且不将其冒充平台验收或交付结果。").click()
                    with owner_page.expect_response(lambda r:urlsplit(r.url).path=="/ui/manage/business" and r.request.method=="POST", timeout=20000) as response:
                        confirm.click()
                    assert response.value.status==200, response.value.status
                    submitted=response.value.request.post_data_json["input"]
                    assert submitted["expected_version"]=="1" and submitted["disposition"]==disposition
                    assert submitted.get("expected_run_revision")== (run["revision"] if requirement is ready else None)
                    expect(dialog).to_be_hidden()
                    # Must await a real causally newer WS observation; HTTP result alone not enough.
                    expect(drawer.get_by_text(reason, exact=True)).to_be_visible(timeout=20000)
                    expect(drawer.get_by_text(badge, exact=True).first).to_be_visible()
                    expect(drawer.get_by_role("button", name="外部结案", exact=True)).to_have_count(0)
                    expect(drawer.get_by_role("button", name="转为可执行", exact=True)).to_have_count(0)
                    expect(drawer.get_by_role("button", name="重跑新轮次", exact=True)).to_have_count(0)
                    if requirement is ready:
                        expect(drawer.get_by_text(re.compile("已取消未执行运行"))).to_be_visible()
                    with client() as h, sqlite3.connect(db) as con:
                        revision=str(con.execute("SELECT revision FROM requirements WHERE id=?",(requirement["id"],)).fetchone()[0])
                        business(h, header, "requirementActivate", {"idempotency_key":uid(), "project_id":project, "requirement_id":requirement["id"], "expected_revision":revision, "version":"1", "base_sha":sha, "plan":None, "rerun_from":run["id"] if requirement is ready else None}, expected=None)

                # Append a genuine new version without overwriting the external fact.
                with client() as h, sqlite3.connect(db) as con:
                    rev=str(con.execute("SELECT revision FROM requirements WHERE id=?",(draft["id"],)).fetchone()[0])
                    updated_response=business(h, header, "requirementUpdate", {"project_id":project, "requirement_id":draft["id"], "expected_revision":rev, "idempotency_key":uid(), "title":"Fixture follow-up draft", "body_markdown":"New genuine version", "acceptance_criteria":criteria, "references":[], "priority":50, "reason":"New independently approved requirement version"})
                    updated={**updated_response["requirement"],"title":updated_response["version"]["title"]}
                drawer=show(owner_page, updated)
                expect(drawer.get_by_text("Actual external completion, no platform execution", exact=True)).to_be_visible(timeout=20000)
                expect(drawer.get_by_text(re.compile("v1 · 历史版本"))).to_be_visible()
                expect(drawer.get_by_role("button",name="外部结案",exact=True)).to_be_visible()
                with sqlite3.connect(db) as con:
                    assert con.execute("SELECT state FROM requirement_runs WHERE id=?",(run["id"],)).fetchone()==("CANCELLED",)
                    assert con.execute("SELECT COUNT(*) FROM work_items WHERE run_id=? AND state<>'CANCELLED'",(run["id"],)).fetchone()==(0,)
                    assert con.execute("SELECT COUNT(*) FROM requirement_external_closures").fetchone()==(2,)
                    for table in ("executions","candidates","reviews","evidence","deliveries"):
                        assert con.execute(f"SELECT COUNT(*) FROM {table}").fetchone()==(0,),table
                    assert con.execute("PRAGMA integrity_check").fetchone()==("ok",)
                    assert not con.execute("PRAGMA foreign_key_check").fetchall()
                assert not page_errors, page_errors
                browser.close()
            print("PASS real TLS/WSS Chromium Owner DRAFT completion and READY supersession, Reader denial, exact CAS, CANCELLED plan, no reactivation/no fake execution, historical fact preserved after new version", flush=True)
        finally:
            stop()


if __name__ == "__main__":
    import sys
    main(sys.argv[1])
