"""Exact deployed 520 -> additive Web/history migration, actual HTTPS Chrome and
standard OAuth machine credential; all data and passwords are synthetic."""
import base64,copy,hashlib,json,os,re,secrets,socket,sqlite3,ssl,subprocess,tempfile,time,uuid,sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from urllib.parse import parse_qs,urlsplit
import httpx,jwt,pexpect
from playwright.sync_api import sync_playwright
from loopback_tls_bridge import start as tls_start
from web_admin_e2e import browser_login,web_headers,web_login,select_principal
def uid():return str(uuid.uuid4())
def port():
    with socket.socket() as s:s.bind(("127.0.0.1",0));return s.getsockname()[1]
def main(old,new):
    old,new=(str(Path(x).resolve()) for x in (old,new))
    assets=str(Path(__file__).resolve().parents[1]/"frontend-svelte/build")
    with tempfile.TemporaryDirectory(prefix="cp-history-web-") as tmp:
        root=Path(tmp);db=str(root/"fixture.sqlite");repo=root/"repo";repo.mkdir(mode=0o700);workspace=root/"trees";workspace.mkdir(mode=0o700)
        repo_url="https://example.invalid/history-trusted"
        def git(*v):return subprocess.check_output(["git","-C",str(repo),*v],text=True,stderr=subprocess.DEVNULL).strip()
        git("init","-b","main");git("remote","add","origin",repo_url);git("-c","user.name=fixture","-c","user.email=fixture@example.invalid","commit","--allow-empty","-m","fixture base")
        sha=git("rev-parse","HEAD");reg=root/"registry.json"
        reg.write_text(json.dumps([{"repository_url":repo_url,"checkout":str(repo),"workspace_root":str(workspace),"projects":[uid()]}]));reg.chmod(0o600)
        apiport=port();origin=f"https://127.0.0.1:{apiport}";resource=origin+"/mcp"
        env={**os.environ,"CO_PARTNER_LOCAL_OPERATOR":"1","CO_PARTNER_NATIVE_ONLY":"1","CO_PARTNER_NATIVE_OAUTH_ORIGIN":origin,"CO_PARTNER_HTTP_ENABLED":"1","CO_PARTNER_HTTP_BIND":"127.0.0.1:0","CO_PARTNER_WORKBENCH_ASSETS":assets,"CO_PARTNER_GIT_REGISTRY":str(reg),"TOKIO_WORKER_THREADS":"2"}
        for k in ("CO_PARTNER_OAUTH_ISSUER","CO_PARTNER_OAUTH_RESOURCE","CO_PARTNER_OAUTH_JWKS_FILE","CO_PARTNER_OAUTH_ADMIN_SUBJECTS","CO_PARTNER_FEDERATED_PROFILE","CO_PARTNER_TRUSTED_GIT_URL","CO_PARTNER_TRUSTED_GIT_CHECKOUT"):env.pop(k,None)
        child=pexpect.spawn(old,["oauth-setup-issue",db],env=env,encoding="utf8",timeout=45)
        child.expect_exact("Type exactly ISSUE WEB SETUP to confirm the inspected local action.");child.sendline("ISSUE WEB SETUP");child.expect(pexpect.EOF);out=child.before;child.close();assert child.exitstatus==0
        setup=re.search(r"authorization \(one-time, ten minutes, do not paste into chat\): (cpset_[A-Za-z0-9_-]{43})",out).group(1)
        cert=root/"cert.pem";pk=root/"key.pem"
        subprocess.run(["openssl","req","-x509","-newkey","rsa:2048","-nodes","-days","1","-subj","/CN=127.0.0.1","-addext","subjectAltName=IP:127.0.0.1","-keyout",str(pk),"-out",str(cert)],check=True,capture_output=True)
        spki=subprocess.check_output(["openssl","pkey","-pubin","-outform","DER"],input=subprocess.check_output(["openssl","x509","-in",str(cert),"-pubkey","-noout"]))
        pinned=base64.b64encode(hashlib.sha256(spki).digest()).decode();tls=ssl.create_default_context(cafile=str(cert))
        def launch(binary):
            p=subprocess.Popen([binary,"serve-http",db],env=(env if binary==old else {**env,"CO_PARTNER_ORIGIN":origin}),stderr=subprocess.PIPE,stdout=subprocess.DEVNULL,text=True)
            line=p.stderr.readline();m=re.search(r"listening at 127\.0\.0\.1:(\d+)",line);assert m,"synthetic service did not start"
            return p,tls_start(int(m.group(1)),apiport,cert,pk)
        def stop(p,proxy):
            proxy.shutdown();proxy.server_close();p.terminate();p.wait(timeout=12)
        def client():return httpx.Client(base_url=origin,verify=tls,trust_env=False,timeout=15,limits=httpx.Limits(max_keepalive_connections=0,max_connections=16))
        def policy():return {"allowed_engines":["fixture"],"allowed_capabilities":["develop","validate","review"],"allowed_paths":["**"],"max_parallel_executions":3,"max_attempts_per_phase":3,"max_failed_attempts_per_item":10,"lease":{"default_seconds":300,"min_seconds":60,"max_seconds":900,"hard_deadline_seconds":3600},"retry":{"base_seconds":10,"max_seconds":300,"max_reconciliation_seconds":1800},"validation":{"required":[{"check_key":"test","kind":"TEST","allowed_sources":["fixture"]}]},"review":{"min_distinct_approvals":1,"blocking_severities":["BLOCKER","HIGH"],"independent":True},"delivery":{"allowed_modes":["MANUAL_ACCEPT"],"require_owner_authorization":True},"resource_policy":{"require_isolated_worktree":True,"exclusive_keys":[]}}
        def snapshot():
            with sqlite3.connect(db) as c:
                names=[n for n, in c.execute("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' AND name<>'_sqlx_migrations' ORDER BY name")]
                return {n:c.execute(f'SELECT * FROM "{n}" ORDER BY rowid').fetchall() for n in names}
        def counts():
            with sqlite3.connect(db) as c:return tuple(c.execute("SELECT count(*) FROM "+n).fetchone()[0] for n in ["requirements","requirement_versions","requirement_runs","work_items","executions","reviews","deliveries"])
        def ident(h,headers,command):
            r=h.post("/ui/manage/identity",headers=headers,json={"operation_id":uid(),"command":command})
            assert r.status_code==200,(r.status_code,r.text[:200]);return r.json()
        pw="original-"+secrets.token_urlsafe(24);p2="second-"+secrets.token_urlsafe(24)
        server,proxy=launch(old)
        try:
            with client() as h:
                st=h.get("/ui/setup").json()
                first=h.post("/ui/setup",headers={"Origin":origin},json={"code":setup,"csrf":st["csrf"],"login":"fixtureadmin","display":"Fixture Owner","password":pw});assert first.status_code==200
                owner=first.json()["principal_id"]
                def old_oauth(login,password,scope):
                    v=secrets.token_urlsafe(32);state=secrets.token_urlsafe(32)
                    params={"client_id":"co-partner-workbench","redirect_uri":origin+"/oauth/callback","response_type":"code","resource":resource,"scope":scope,"state":state,"code_challenge":base64.urlsafe_b64encode(hashlib.sha256(v.encode()).digest()).decode().rstrip("="),"code_challenge_method":"S256"}
                    f=h.get("/oauth/authorize",params=params);cs=re.search(r'name="csrf" value="([^"]+)"',f.text).group(1)
                    r=h.post("/oauth/authorize",headers={"Origin":origin},data={"csrf":cs,"login":login,"password":password,"decision":"approve"});assert r.status_code==303
                    code=parse_qs(urlsplit(r.headers["location"]).query)["code"][0]
                    t=h.post("/oauth/token",data={"grant_type":"authorization_code","client_id":"co-partner-workbench","redirect_uri":origin+"/oauth/callback","code":code,"code_verifier":v,"resource":resource});assert t.status_code==200
                    return t.json()
                old_token=old_oauth("fixtureadmin",pw,"co-partner:mcp co-partner:admin")
                ah={"Authorization":"Bearer "+old_token["access_token"],"Origin":origin}
                worker=ident(h,ah,{"action":"createExecutor","display":"Fixture Service"})["id"]
                secret=ident(h,ah,{"action":"registerClient","client_id":"fixture-service","redirect_uri":None,"actor_id":worker,"client_type":"SERVICE"})["client_secret"]
                second=ident(h,ah,{"action":"inviteHuman","login":"secondadmin","display":"Second Owner","admin":True})
                st=h.get("/ui/setup").json()
                enrolled=h.post("/ui/invitation",headers={"Origin":origin},json={"code":second["invitation_code"],"csrf":st["csrf"],"login":"","display":"","password":p2});assert enrolled.status_code==200
                owner2=enrolled.json()["principal_id"]
                real=h.post("/ui/manage/business",headers=ah,json={"action":"projectCreate","input":{"idempotency_key":uid(),"slug":"existing-project","name":"Existing Project","repository_url":repo_url,"target_ref":"refs/heads/main","owner_principal_id":owner,"policy":policy()}});assert real.status_code==200,real.text[:150]
                existing=real.json()["project"]["id"]
                req=h.post("/ui/manage/business",headers=ah,json={"action":"requirementCreate","input":{"idempotency_key":uid(),"project_id":existing,"external_ref":"old-real-draft","title":"Old genuine draft","body_markdown":"pre-migration real requirement","acceptance_criteria":[{"id":"one","text":"check persistence"}],"references":[],"priority":50}});assert req.status_code==200
                svc=h.post("/oauth/token",data={"grant_type":"client_credentials","resource":resource},auth=("fixture-service",secret));assert svc.status_code==200
                old_machine=svc.json()["access_token"]
            before=snapshot();assert "historical_tasks" not in before and "web_jwt_sessions" not in before
            old_counts=counts()
        finally:stop(server,proxy)
        server,proxy=launch(new)
        try:
            after=snapshot()
            removed={"oauth_clients","oauth_tokens","oauth_pending","oauth_grants"}
            for name,values in before.items():
                if name in removed: assert name not in after;continue
                target=name.replace("oauth_","identity_",1) if name.startswith("oauth_") else name
                # 0017 retains legacy audit rows exactly, adding two nullable
                # public key-ID columns. No historical ID may be fabricated.
                expected=[tuple(row)+(None,None) for row in values] if target=="identity_admin_events" else values
                assert after[target]==expected,target
            assert not any(k.startswith("oauth_") for k in after)
            assert "historical_tasks" in after and "web_jwt_sessions" in after and not after["web_jwt_sessions"]
            def rpc(h,token):return h.post("/mcp",headers={"Authorization":"Bearer "+token,"Accept":"application/json, text/event-stream"},json={"jsonrpc":"2.0","id":1,"method":"tools/list"})
            with client() as h:
                assert rpc(h,old_machine).status_code==401
                assert rpc(h,old_token["access_token"]).status_code==401
                assert h.post("/ui/manage/identity",headers=ah,json={"operation_id":uid(),"command":{"action":"createExecutor","display":"Old bearer forbidden"}}).status_code==403
                renewed=h.post("/oauth/token",data={"grant_type":"refresh_token","client_id":"co-partner-workbench","resource":resource,"refresh_token":old_token["refresh_token"]});assert renewed.status_code==404
            def task(key,status,title):
                return {"key":key,"title":title,"external_status":status,"completed_at":"2025-01-01T01:00:00Z" if status=="COMPLETED" else None,"evidence_at":"2025-01-02T01:00:00Z","source":"synthetic independently inspected artifact","source_url":"https://example.invalid/evidence","commit_sha":sha,"ci_url":"https://example.invalid/ci","notes":"Synthetic uncertainty retained; no internal workflow fabricated."}
            meta={"key":"historical-only","name":"Metadata Fixture","repository_url":"https://example.invalid/unbound","owner_principal_id":None,"link":{"mode":"metadata"},"tasks":[task("completed.a","COMPLETED","Verified old external task"),task("candidate.b","CANDIDATE_DELIVERED","Candidate is not DONE")]}
            ex={"key":"existing-project","name":"Existing Project","repository_url":repo_url,"owner_principal_id":None,"link":{"mode":"metadata"},"tasks":[task("partial","PARTIAL","External partial fact")]}
            create={"key":"trusted-new","name":"Trusted Fixture","repository_url":repo_url,"owner_principal_id":None,"link":{"mode":"metadata"},"tasks":[task("device","DEVICE_UNVERIFIED","Device not verified")]}
            batch={"batch_id":uid(),"projects":[meta,ex,create]}
            file=root/"batch.json";file.write_text(json.dumps(batch))
            closed=[]
            with sync_playwright() as play:
                browser=play.chromium.launch(executable_path=os.environ.get("OBSERVER_CHROME","/usr/bin/chromium"),args=["--no-sandbox",f"--ignore-certificate-errors-spki-list={pinned}"],headless=True)
                page=browser.new_page(viewport={"width":1360,"height":1000});page.goto(origin)
                token,csrf=browser_login(page,"fixtureadmin",pw);headers=web_headers(token,csrf,origin)
                # Verify seven-day current server JWT and HttpOnly persistence; no token in JS storage.
                claims=jwt.decode(token,options={"verify_signature":False});assert claims["exp"]-claims["iat"]==604800
                assert page.evaluate("(t)=>!JSON.stringify(localStorage).includes(t)&&!JSON.stringify(sessionStorage).includes(t)&&!document.cookie.includes(t)",token)
                page.reload();page.get_by_role("button",name="管理",exact=True).wait_for(timeout=15000)
                page.get_by_role("button",name="管理",exact=True).click();page.get_by_role("tab",name="历史补录",exact=True).click()
                page.get_by_label("历史批次 JSON").set_input_files(str(file))
                for name in ["Metadata Fixture","Existing Project","Trusted Fixture"]:select_principal(page,"历史事实的实际所有者："+name,"Fixture Owner")
                cards=page.locator(".history-project-config")
                cards.filter(has=page.get_by_role("combobox",name="历史事实的实际所有者：Existing Project",exact=True)).get_by_label("关联方式").select_option("existing")
                cards.filter(has=page.get_by_role("combobox",name="历史事实的实际所有者：Existing Project",exact=True)).get_by_label("关联项目").select_option(existing)
                cards.filter(has=page.get_by_role("combobox",name="历史事实的实际所有者：Trusted Fixture",exact=True)).get_by_label("关联方式").select_option("create_trusted")
                with page.expect_response(lambda r:urlsplit(r.url).path=="/ui/manage/history-preview") as preview:
                    page.get_by_role("button",name="生成服务端预览").click()
                assert preview.value.status==200
                original=preview.value.request.post_data_json;receipt_preview=preview.value.json()
                assert sum(x["new_tasks"] for x in receipt_preview["projects"])==4 and counts()==old_counts
                assert not snapshot()["historical_tasks"]
                page.once("dialog",lambda d:d.accept())
                with page.expect_response(lambda r:urlsplit(r.url).path=="/ui/manage/history-commit") as committed:
                    page.get_by_role("button",name="确认并提交历史补录").click()
                assert committed.value.status==200,committed.value.status
                receipt=committed.value.json();assert receipt["new_tasks"]==4 and counts()==old_counts
                page.get_by_role("heading",name="提交完成").wait_for(timeout=10000)
                assert receipt["projects"][0]["linked_project_id"] is None
                linked=receipt["projects"][2]["linked_project_id"];assert linked and linked!=existing
                # Real browser user reopening the exact same selected batch gets
                # the existing receipt directly, never a second confirmation.
                page.get_by_label("历史批次 JSON").set_input_files(str(file))
                for name in ["Metadata Fixture","Existing Project","Trusted Fixture"]:select_principal(page,"历史事实的实际所有者："+name,"Fixture Owner")
                cards=page.locator(".history-project-config")
                cards.filter(has=page.get_by_role("combobox",name="历史事实的实际所有者：Existing Project",exact=True)).get_by_label("关联方式").select_option("existing")
                cards.filter(has=page.get_by_role("combobox",name="历史事实的实际所有者：Existing Project",exact=True)).get_by_label("关联项目").select_option(existing)
                cards.filter(has=page.get_by_role("combobox",name="历史事实的实际所有者：Trusted Fixture",exact=True)).get_by_label("关联方式").select_option("create_trusted")
                with page.expect_response(lambda r:urlsplit(r.url).path=="/ui/manage/history-preview") as reloaded:page.get_by_role("button",name="生成服务端预览").click()
                assert reloaded.value.status==200 and reloaded.value.json()=={"alreadyImported":True,"receipt":receipt}
                page.get_by_text("此批次已提交，未重复写入。",exact=True).wait_for(timeout=15000)
                assert page.get_by_role("button",name="确认并提交历史补录").count()==0
                # Hold the component's initial search debounce until after selection.
                # Releasing the actual callback (not sleeping) must not clear the first detail.
                page.evaluate("""() => {const real=window.setTimeout;let held;
                  window.setTimeout=function(cb,ms,...args){if(ms===220 && !held){held=()=>cb(...args);return 0}
                    return real.call(window,cb,ms,...args)};
                  window.releaseHistoryDebounce=()=>{window.setTimeout=real;if(!held)throw Error("no history debounce captured");held()};}""")
                page.get_by_title("Metadata Fixture · 历史记录").click(timeout=15000)
                page.get_by_role("button",name="Verified old external task",exact=True).click(timeout=15000)
                page.get_by_text("synthetic independently inspected artifact",exact=True).wait_for(timeout=15000)
                page.evaluate("() => window.releaseHistoryDebounce()")
                page.get_by_role("button",name="归档历史任务",exact=True).wait_for(timeout=5000)
                page.get_by_label("归档/恢复理由").fill("synthetic archived fact preserved")
                page.once("dialog",lambda d:d.accept())
                with page.expect_response(lambda r:urlsplit(r.url).path=="/ui/manage/history-archive") as archived:
                    page.get_by_role("button",name="归档历史任务",exact=True).click()
                assert archived.value.status==200
                page.locator(".history-filters select").select_option("ARCHIVED")
                page.get_by_role("button",name="Verified old external task",exact=True).click(timeout=15000)
                page.get_by_label("归档/恢复理由").fill("synthetic restore")
                page.once("dialog",lambda d:d.accept())
                with page.expect_response(lambda r:urlsplit(r.url).path=="/ui/manage/history-archive") as restored:page.get_by_role("button",name="恢复历史任务",exact=True).click()
                assert restored.value.status==200
                with client() as h:
                    assert rpc(h,token).status_code==401
                    # Reject missing/foreign CSRF, cross-origin, old OAuth bearer.
                    assert h.post("/ui/manage/history-preview",headers={"Cookie":headers["Cookie"],"Origin":origin},json=original).status_code==403
                    assert h.post("/ui/manage/history-preview",headers={**headers,"Origin":"https://outside.invalid"},json=original).status_code==403
                    assert h.post("/ui/manage/history-preview",headers=ah,json=original).status_code==403
                    exact={"preview_id":receipt_preview["preview_id"],"batch":original}
                    # True duplicate commit under concurrent requests: same immutable receipt.
                    def retry(_):
                        with client() as hh:r=hh.post("/ui/manage/history-commit",headers=headers,json=exact);assert r.status_code==200;return r.json()
                    with ThreadPoolExecutor(max_workers=3) as pool:assert all(r==receipt for r in pool.map(retry,range(3)))
                    conflict=copy.deepcopy(original);conflict["batch_id"]=uid();conflict["projects"]=[conflict["projects"][0]];conflict["projects"][0]["tasks"][0]["notes"]="different external fact"
                    assert h.post("/ui/manage/history-preview",headers=headers,json=conflict).status_code==409
                    untrusted=copy.deepcopy(original);untrusted["batch_id"]=uid();untrusted["projects"]=[untrusted["projects"][0]];untrusted["projects"][0].update(key="not-trusted",name="Not trusted",link={"mode":"create_trusted","target_ref":"refs/heads/main","policy":policy()})
                    assert h.post("/ui/manage/history-preview",headers=headers,json=untrusted).status_code==403
                    pending=copy.deepcopy(original);pending["batch_id"]=uid();pending["projects"]=[pending["projects"][0]];pending["projects"][0].update(key="new-metadata",name="New metadata")
                    p=h.post("/ui/manage/history-preview",headers=headers,json=pending);assert p.status_code==200
                    tampered=copy.deepcopy(pending);tampered["projects"][0]["tasks"][0]["notes"]="changed after preview"
                    assert h.post("/ui/manage/history-commit",headers=headers,json={"preview_id":p.json()["preview_id"],"batch":tampered}).status_code==409
                    with sqlite3.connect(db) as c:c.execute("UPDATE historical_import_previews SET expires_at_ms=0 WHERE id=?",(p.json()["preview_id"],))
                    assert h.post("/ui/manage/history-commit",headers=headers,json={"preview_id":p.json()["preview_id"],"batch":pending}).status_code==409
                    with client() as other:
                        other_header=web_login(other,"secondadmin",p2,origin)
                        assert other.post("/ui/manage/history-preview",headers=other_header,json=original).status_code in (403,404,409)
                    # Deliberate invalid JWT signatures/scope; database key is fixture only.
                    with sqlite3.connect(db) as c:kid,k=c.execute("SELECT key_id,signing_key FROM web_jwt_signing").fetchone()
                    for modified in [{**claims,"aud":origin+"/mcp"},{**claims,"iss":"https://wrong.invalid/web-session"},{**claims,"iat":claims["iat"]+86400,"exp":claims["exp"]+86400},{**claims,"iat":int(time.time())-604801,"exp":int(time.time())-1}]:
                        wrong=jwt.encode(modified,k,algorithm="HS256",headers={"typ":"cp-web+jwt","kid":kid})
                        assert h.post("/ui/manage/history-preview",headers=web_headers(wrong,csrf,origin),json=original).status_code==401
                    wrong=jwt.encode(claims,secrets.token_bytes(32),algorithm="HS256",headers={"typ":"cp-web+jwt","kid":kid})
                    assert h.post("/ui/manage/history-preview",headers=web_headers(wrong,csrf,origin),json=original).status_code==401
                    for alg,wrong_type,wrong_kid in [("HS384","cp-web+jwt",kid),("HS256","JWT",kid),("HS256","cp-web+jwt",uid())]:
                        wrong=jwt.encode(claims,k,algorithm=alg,headers={"typ":wrong_type,"kid":wrong_kid})
                        assert h.post("/ui/manage/history-preview",headers=web_headers(wrong,csrf,origin),json=original).status_code==401
                    alg_none=jwt.encode(claims,key="",algorithm="none",headers={"typ":"cp-web+jwt","kid":kid})
                    assert h.post("/ui/manage/history-preview",headers=web_headers(alg_none,csrf,origin),json=original).status_code==401
                    # Multiple cookie values or duplicate header values must not select
                    # whichever happens to be parsed first by the application.
                    assert h.post("/ui/manage/history-preview",headers={**headers,"Cookie":headers["Cookie"]+"; __Host-cp_web_session="+token},json=original).status_code==401
                    duplicate=[("Cookie",headers["Cookie"]),("Cookie",headers["Cookie"]),("Origin",origin),("X-CP-CSRF",csrf)]
                    assert h.post("/ui/manage/history-preview",headers=duplicate,json=original).status_code==401
                # Actual restart persists the current cookie but not authenticated old OAuth as Web.
                old_sid=claims["sid"];stop(server,proxy);server,proxy=launch(new)
                page.reload();page.get_by_role("button",name="管理",exact=True).wait_for(timeout=15000)
                # A second real authenticated browser context can be revoked from the first session.
                other=browser.new_page();other.on("websocket",lambda ws:ws.on("close",lambda _:closed.append(True)));other.goto(origin)
                other_token,other_csrf=browser_login(other,"fixtureadmin",pw)
                other.get_by_role("button",name="管理",exact=True).wait_for(timeout=15000)
                other_sid=jwt.decode(other_token,options={"verify_signature":False})["sid"]
                page.get_by_role("button",name="管理",exact=True).click()
                page.get_by_role("tab",name="Web 会话",exact=True).click()
                page.get_by_label("查找会话 ID 或姓名").fill(other_sid)
                target=page.locator(".admin-list article").filter(has_text=other_sid)
                target.get_by_role("button",name="撤销此会话").wait_for(timeout=15000)
                page.once("dialog",lambda d:d.accept())
                with page.expect_response(lambda r:urlsplit(r.url).path=="/ui/web/revoke") as revoked:
                    target.get_by_role("button",name="撤销此会话").click()
                assert revoked.value.status==200 and not revoked.value.json()["self_revoked"]
                with client() as h:
                    assert h.post("/ui/manage/history-preview",headers=web_headers(other_token,other_csrf,origin),json=original).status_code==401
                other.get_by_role("button",name="登录",exact=True).wait_for(timeout=15000);assert closed
                # Current OWNER permission is not the historical owner field nor global admin.
                # Grant a second independent actual owner, then revoke the original's access
                # while its browser is live. The old session and exact receipt must fail.
                def owner_role(h,hh,principal,enabled,target=existing):
                    with sqlite3.connect(db) as c:revision=str(c.execute("SELECT revision FROM projects WHERE id=?",(target,)).fetchone()[0])
                    return h.post("/ui/manage/business",headers=hh,json={"action":"memberSet","input":{"project_id":target,"principal_id":principal,"expected_revision":revision,"idempotency_key":uid(),"enabled":enabled,"roles":["OWNER"] if enabled else [],"reason":"synthetic exact history permission test"}})
                with client() as h:
                    assert owner_role(h,headers,owner2,True).status_code==200
                    with client() as second_client:second_headers=web_login(second_client,"secondadmin",p2,origin)
                    assert owner_role(h,second_headers,owner,False).status_code==200
                    assert h.post("/ui/manage/history-commit",headers=headers,json=exact).status_code==401
                page.get_by_role("button",name="登录",exact=True).wait_for(timeout=15000)
                token,csrf=browser_login(page,"fixtureadmin",pw);headers=web_headers(token,csrf,origin)
                with client() as h:
                    assert h.post("/ui/manage/history-commit",headers=headers,json=exact).status_code in (403,404)
                    assert owner_role(h,second_headers,owner,True).status_code==200
                    assert h.post("/ui/manage/history-commit",headers=headers,json=exact).status_code==200
                # An explicitly delegated history project for another real owner
                # returns only the creator's content-free own-batch acknowledgment,
                # even on the original request. It never grants a membership.
                delegation={"batch_id":uid(),"projects":[{"key":"delegated-project","name":"Delegated Fixture","repository_url":repo_url,"owner_principal_id":None,"link":{"mode":"metadata"},"tasks":[task("delegated","PARTIAL","Independent owner history fact")]}]}
                delegated_file=root/"delegation.json";delegated_file.write_text(json.dumps(delegation))
                page.get_by_role("button",name="管理",exact=True).click();page.get_by_role("tab",name="历史补录",exact=True).click()
                def choose_delegate():
                    page.get_by_label("历史批次 JSON").set_input_files(str(delegated_file))
                    select_principal(page,"历史事实的实际所有者：Delegated Fixture","Second Owner")
                    page.get_by_label("关联方式").select_option("create_trusted")
                choose_delegate()
                with page.expect_response(lambda r:urlsplit(r.url).path=="/ui/manage/history-preview") as dp:page.get_by_role("button",name="生成服务端预览").click()
                assert dp.value.status==200
                delegation=dp.value.request.post_data_json
                delegated_input={"preview_id":dp.value.json()["preview_id"],"batch":delegation}
                page.once("dialog",lambda d:d.accept())
                with page.expect_response(lambda r:urlsplit(r.url).path=="/ui/manage/history-commit") as ack:page.get_by_role("button",name="确认并提交历史补录").click()
                assert ack.value.status==200
                minimal={"batch_id":delegation["batch_id"],"kind":"HISTORICAL_IMPORTED","success":True,"receipt_limited":True,"request_digest":dp.value.json()["digest"]}
                assert ack.value.json()==minimal
                page.get_by_text("已确认该批次成功。委托其他真人 OWNER 的项目内容不能由此回执读取。",exact=True).wait_for(timeout=15000)
                choose_delegate()
                with page.expect_response(lambda r:urlsplit(r.url).path=="/ui/manage/history-preview") as reloaded:page.get_by_role("button",name="生成服务端预览").click()
                assert reloaded.value.status==200 and reloaded.value.json()=={"alreadyImported":True,"receipt":minimal}
                page.get_by_text("此批次已提交，未重复写入。",exact=True).wait_for(timeout=15000)
                assert page.get_by_role("button",name="确认并提交历史补录").count()==0
                with client() as h:
                    assert h.post("/ui/manage/history-commit",headers=headers,json=delegated_input).json()==minimal
                    assert h.post("/ui/manage/history-preview",headers=headers,json=delegation).json()=={"alreadyImported":True,"receipt":minimal}
                    with sqlite3.connect(db) as c:
                        delegated_project,delegated_task=c.execute("SELECT p.linked_project_id,t.id FROM historical_projects p JOIN historical_tasks t ON t.history_project_id=p.id WHERE p.external_key='delegated-project'").fetchone()
                        assert c.execute("SELECT count(*) FROM project_members WHERE project_id=? AND principal_id=?",(delegated_project,owner)).fetchone()==(0,)
                    deny_archive={"operation_id":uid(),"task_id":delegated_task,"expected_revision":"1","archived":True,"reason":"creator is not actual OWNER"}
                    assert h.post("/ui/manage/history-archive",headers=headers,json=deny_archive).status_code in (403,404)
                actual_owner=browser.new_page();actual_owner.goto(origin);browser_login(actual_owner,"secondadmin",p2)
                actual_owner.get_by_title("Delegated Fixture · 历史记录").click(timeout=15000)
                actual_owner.get_by_role("button",name="Independent owner history fact",exact=True).wait_for(timeout=15000)
                actual_owner.close()
                assert page.get_by_title("Delegated Fixture · 历史记录").count()==0
                with client() as h:
                    assert owner_role(h,second_headers,owner,True,delegated_project).status_code==200
                    full=h.post("/ui/manage/history-commit",headers=headers,json=delegated_input);assert full.status_code==200 and full.json()["projects"][0]["linked_project_id"]==delegated_project
                    assert owner_role(h,second_headers,owner,False,delegated_project).status_code==200
                    assert h.post("/ui/manage/history-commit",headers=headers,json=delegated_input).status_code==401
                page.get_by_role("button",name="登录",exact=True).wait_for(timeout=15000)
                token,csrf=browser_login(page,"fixtureadmin",pw);headers=web_headers(token,csrf,origin)
                with client() as h:
                    # A once-held and revoked role must not fall into the limited
                    # never-held-member receipt exception after fresh login.
                    assert h.post("/ui/manage/history-commit",headers=headers,json=delegated_input).status_code in (403,404)
                    assert h.post("/ui/manage/history-preview",headers=headers,json=delegation).status_code in (403,404)
                # Actual cross-tab logout clears auth; exact old JWT remains blacklisted.
                page.get_by_role("button",name="退出",exact=True).click()
                page.get_by_role("button",name="登录",exact=True).wait_for(timeout=15000)
                with client() as h:assert h.post("/ui/manage/history-preview",headers=headers,json=original).status_code==401
                # Emergency Web-only key rotation is a real protected UI operation.
                token,csrf=browser_login(page,"fixtureadmin",pw);headers=web_headers(token,csrf,origin)
                active_peer=browser.new_page();active_peer.goto(origin);active_peer_token,active_peer_csrf=browser_login(active_peer,"secondadmin",p2)
                page.get_by_role("button",name="管理",exact=True).click();page.get_by_role("tab",name="Web 会话",exact=True).click()
                page.get_by_text("紧急撤销全部 Web 会话",exact=True).click()
                def rotate_attempt(secret):
                    page.get_by_label("管理员当前密码").fill(secret);page.once("dialog",lambda d:d.accept())
                    with page.expect_response(lambda r:urlsplit(r.url).path=="/ui/web/rotate") as attempt:
                        page.get_by_role("button",name="轮换 Web 签名密钥").click()
                    return attempt.value.status
                assert rotate_attempt("wrong synthetic password")==403
                with client() as h:assert h.post("/ui/manage/history-preview",headers=headers,json=original).status_code==200
                assert rotate_attempt(pw)==204
                page.get_by_role("button",name="登录",exact=True).wait_for(timeout=15000)
                active_peer.get_by_role("button",name="登录",exact=True).wait_for(timeout=15000)
                with client() as h:
                    assert h.post("/ui/manage/history-preview",headers=headers,json=original).status_code==401
                    assert h.post("/ui/manage/history-preview",headers=web_headers(active_peer_token,active_peer_csrf,origin),json=original).status_code==401
                    assert rpc(h,old_machine).status_code==401
                browser.close()
            with sqlite3.connect(db) as c:
                assert c.execute("PRAGMA integrity_check").fetchone()==("ok",) and not c.execute("PRAGMA foreign_key_check").fetchall()
                assert c.execute("SELECT count(*) FROM historical_tasks").fetchone()==(5,)
                assert c.execute("SELECT count(*) FROM historical_archive_events").fetchone()==(2,)
                assert c.execute("SELECT count(*) FROM historical_import_batches").fetchone()==(2,)
                assert c.execute("SELECT revoked_sec FROM web_jwt_sessions WHERE id=?",(old_sid,)).fetchone()[0] is not None
                assert c.execute("SELECT count(*) FROM projects").fetchone()==(3,)
                assert counts()==old_counts
                assert git("worktree","list","--porcelain").count("worktree ")==1
                assert token not in "\n".join(c.iterdump()) and secret not in "\n".join(c.iterdump())
            print("PASS old 520 exact nonempty rows preserved, rejected retired service/access/refresh, native 7-day HttpOnly browser JWT, current session revocation/restart, real historical upload/preview/confirmation/navigation/archive/restore, trusted and metadata link, immutable receipt/concurrent replay, delegated content-free acknowledgment, later revoked membership denied, actual Web-only key rotation and no fake execution records",flush=True)
        finally:stop(server,proxy)
if __name__=="__main__":main(sys.argv[1],sys.argv[2])
