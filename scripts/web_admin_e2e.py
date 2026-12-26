"""Disposable native-only actual browser first run, management CRUD, SDK and reset isolation."""
import asyncio,base64,hashlib,json,os,re,secrets,socket,sqlite3,ssl,subprocess,tempfile,time,uuid
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from urllib.parse import parse_qs,urlsplit
import httpx,pexpect
from playwright.sync_api import sync_playwright
from loopback_tls_bridge import start as tls_start

def port():
    with socket.socket() as s:s.bind(("127.0.0.1",0));return s.getsockname()[1]
def web_headers(token,csrf,origin):
    return {"Cookie":"__Host-cp_web_session="+token,"X-CP-CSRF":csrf,"Origin":origin}
def web_login(client,login,password,origin):
    status=client.get("/ui/web/status");assert status.status_code==200
    # Independent fixture client may have another previous cookie. Explicitly clear
    # this test transport's browser JWT before establishing a separate session.
    if status.json()["authenticated"]:
        client.cookies.delete("__Host-cp_web_session")
        status=client.get("/ui/web/status");assert status.status_code==200
    csrf=status.json()["csrf"]
    response=client.post("/ui/web/login",json={"login":login,"password":password,"csrf":csrf},headers={"Origin":origin,"X-CP-CSRF":csrf})
    assert response.status_code==200,response.status_code
    return web_headers(response.cookies.get("__Host-cp_web_session"),response.json()["session"]["csrf"],origin)
def browser_login(page,login,password):
    page.get_by_label("登录名").fill(login);page.get_by_label("密码").fill(password)
    with page.expect_response(lambda r:urlsplit(r.url).path=="/ui/web/login" and r.request.method=="POST",timeout=20000) as result:
        page.get_by_role("button",name="登录",exact=True).click()
    assert result.value.status==200
    info=result.value.json()["session"];cookie=next(c for c in page.context.cookies() if c["name"]=="__Host-cp_web_session")
    assert cookie["httpOnly"] and cookie["secure"] and cookie["sameSite"]=="Strict"
    return cookie["value"],info["csrf"]
def select_principal(page,label,name):
    field=page.get_by_role("combobox",name=label,exact=True)
    field.fill(name);page.get_by_role("option",name=re.compile(re.escape(name))).click(timeout=15000)
def main(binary):
    binary=str(Path(binary).resolve())
    assets=str(Path(__file__).resolve().parents[1]/"frontend-svelte/build")
    with tempfile.TemporaryDirectory(prefix="cp-web-admin-real-") as tmp:
        root=Path(tmp);db=str(root/"native.db");apiport=port();origin=f"https://127.0.0.1:{apiport}";resource=origin+"/mcp"
        repo=root/"repo";repo.mkdir(mode=0o700)
        repo_url="https://example.invalid/co-partner-fixture"
        def git(*args):return subprocess.check_output(["git","-C",str(repo),*args],stderr=subprocess.DEVNULL,text=True).strip()
        git("init","-b","main");git("remote","add","origin",repo_url);git("-c","user.name=fixture","-c","user.email=fixture@example.invalid","commit","--allow-empty","-m","base");sha=git("rev-parse","HEAD")
        env={**os.environ,"CO_PARTNER_LOCAL_OPERATOR":"1","CO_PARTNER_NATIVE_ONLY":"1","CO_PARTNER_NATIVE_OAUTH_ORIGIN":origin,"CO_PARTNER_HTTP_ENABLED":"1","CO_PARTNER_HTTP_BIND":"127.0.0.1:0","CO_PARTNER_WORKBENCH_ASSETS":assets,"CO_PARTNER_TRUSTED_GIT_URL":repo_url,"CO_PARTNER_TRUSTED_GIT_CHECKOUT":str(repo),"TOKIO_WORKER_THREADS":"2"}
        workspace=root/"workspaces";workspace.mkdir(mode=0o700);registry=root/"trusted-git.json"
        old_project=str(uuid.uuid4())
        def bind_repo(projects):
            registry.write_text(json.dumps([{"repository_url":repo_url,"checkout":str(repo),"workspace_root":str(workspace),"projects":projects}]))
            registry.chmod(0o600)
        bind_repo([old_project]);env["CO_PARTNER_GIT_REGISTRY"]=str(registry)
        env.pop("CO_PARTNER_TRUSTED_GIT_URL",None);env.pop("CO_PARTNER_TRUSTED_GIT_CHECKOUT",None)
        for k in ("CO_PARTNER_OAUTH_ISSUER","CO_PARTNER_OAUTH_RESOURCE","CO_PARTNER_OAUTH_JWKS_FILE","CO_PARTNER_OAUTH_ADMIN_SUBJECTS","CO_PARTNER_FEDERATED_PROFILE"):env.pop(k,None)
        def issue(path,ok=True):
            child=pexpect.spawn(binary,["oauth-setup-issue",path],env=env,encoding="utf8",timeout=45)
            try:
                child.expect_exact("Type exactly ISSUE WEB SETUP to confirm the inspected local action.");child.sendline("ISSUE WEB SETUP");child.expect(pexpect.EOF);out=child.before;child.close()
                assert (child.exitstatus==0)==ok
                if ok:return re.search(r"authorization \(one-time, ten minutes, do not paste into chat\): (cpset_[A-Za-z0-9_-]{43})",out).group(1)
            finally:
                if child.isalive():child.terminate(force=True)
        def disable_login(path,login,ok):
            child=pexpect.spawn(binary,["oauth-disable-login",path,login],env=env,encoding="utf8",timeout=45)
            try:
                child.expect_exact("Type exactly DISABLE LOGIN "+login+" to confirm the inspected local action.")
                child.sendline("DISABLE LOGIN "+login);child.expect(pexpect.EOF);child.close()
                assert (child.exitstatus==0)==ok
            finally:
                if child.isalive():child.terminate(force=True)
        assert subprocess.run([binary,"oauth-setup-issue",db],env=env,input=b"ISSUE WEB SETUP\n",capture_output=True).returncode!=0
        rotated=issue(db);setup=issue(db)
        cert=root/"ca.pem";pk=root/"key.pem"
        subprocess.run(["openssl","req","-x509","-newkey","rsa:2048","-nodes","-days","1","-subj","/CN=127.0.0.1","-addext","subjectAltName=IP:127.0.0.1","-keyout",str(pk),"-out",str(cert)],check=True,capture_output=True)
        spki=subprocess.check_output(["openssl","pkey","-pubin","-outform","DER"],input=subprocess.check_output(["openssl","x509","-in",str(cert),"-pubkey","-noout"]))
        spki_hash=base64.b64encode(hashlib.sha256(spki).digest()).decode();tls=ssl.create_default_context(cafile=str(cert))
        def launch(path):
            p=subprocess.Popen([binary,"serve-http",path],env=env,stderr=subprocess.PIPE,stdout=subprocess.DEVNULL,text=True)
            line=p.stderr.readline();m=re.search(r"listening at 127\.0\.0\.1:(\d+)",line);assert m,"server did not start"
            return p,tls_start(int(m.group(1)),apiport,cert,pk)
        def stop(p,proxy):
            proxy.shutdown();proxy.server_close();p.terminate();p.wait(timeout=12)
        def client():return httpx.Client(base_url=origin,verify=tls,trust_env=False,timeout=15,limits=httpx.Limits(max_keepalive_connections=0,max_connections=8))
        server,proxy=launch(db);password="fixture-"+secrets.token_urlsafe(22);invite_password="invite-"+secrets.token_urlsafe(22)
        admin_token=None;machine_secret=None;machine_id=None
        try:
            with client() as h:
                q=h.get("/ui/setup");assert q.status_code==200 and q.json()["available"] and not q.json()["initialized"];assert "HttpOnly" in q.headers["set-cookie"] and "Secure" in q.headers["set-cookie"] and "SameSite=Strict" in q.headers["set-cookie"]
                negative={"code":rotated,"csrf":q.json()["csrf"],"login":"wrong","display":"Wrong","password":password}
                assert h.post("/ui/setup",json=negative,headers={"Origin":"https://outside.invalid"}).status_code==403
                assert h.post("/ui/setup",json={**negative,"csrf":str(uuid.uuid4())},headers={"Origin":origin}).status_code==403
                assert h.post("/ui/setup",json=negative,headers={"Origin":origin}).status_code==403
                assert h.post("/ui/setup",json={**negative,"code":setup},headers={"Origin":origin}).status_code==403 # old CSRF cookie consumed
            with sync_playwright() as play:
                browser=play.chromium.launch(executable_path=os.environ.get("OBSERVER_CHROME","/usr/bin/chromium"),args=["--no-sandbox",f"--ignore-certificate-errors-spki-list={spki_hash}"],headless=True)
                page=browser.new_page();page_errors=[];page.on("pageerror",lambda e:page_errors.append(str(e)))
                page.goto(origin);page.get_by_role("heading",name="首次初始化").wait_for(timeout=15000)
                page.get_by_label("一次性初始化授权").fill(setup)
                page.get_by_label("本人登录名").fill("fixtureadmin");page.get_by_label("显示名称").fill("Fixture Administrator")
                page.get_by_label("新口令",exact=True).fill(password);page.get_by_label("重复新口令").fill(password)
                with page.expect_response(lambda r:urlsplit(r.url).path=="/ui/setup" and r.request.method=="POST") as rr:page.get_by_role("button",name="确认初始化并建立本人管理员").click()
                assert rr.value.status==200
                admin_id=rr.value.json()["principal_id"];recovery=rr.value.json()["recovery_code"];assert len(recovery)==43
                page.get_by_test_id("recovery-code").wait_for()
                page.get_by_role("button",name="我已妥善保存，继续登录").click()
                admin_token,admin_csrf=browser_login(page,"fixtureadmin",password)
                page.get_by_role("button",name="管理",exact=True).wait_for(timeout=15000);page.get_by_role("button",name="管理",exact=True).click()
                page.get_by_role("heading",name="管理工作台").wait_for()
                page.get_by_text("新建项目",exact=True).wait_for()
                def mutation(path,click):
                    with page.expect_response(lambda r:urlsplit(r.url).path=="/ui/manage/"+path and r.request.method=="POST",timeout=20000) as result:click()
                    assert result.value.status==200,(path,result.value.status,result.value.json().get("error"),result.value.json().get("message"))
                    return result.value.json()
                page.get_by_label("项目标识").fill("fixture-web");page.get_by_label("项目名称").fill("Fixture Project");page.get_by_label("可信仓库 URL").select_option(repo_url)
                page.get_by_role("button",name="明确指定我本人为新项目 OWNER").click()
                registered=mutation("business",lambda:page.get_by_role("button",name="创建项目",exact=True).click());project=registered["project"]["id"]
                assert project!=old_project
                with client() as h:
                    rejected={"action":"projectCreate","input":{"idempotency_key":str(uuid.uuid4()),"slug":"untrusted","name":"Arbitrary URL","repository_url":"https://outside.invalid/other","target_ref":"refs/heads/main","owner_principal_id":admin_id,"policy":registered["policy"]["policy"]}}
                    assert h.post("/ui/manage/business",headers=web_headers(admin_token,admin_csrf,origin),json=rejected).status_code==403
                page.get_by_text("Fixture Project",exact=True).last.wait_for()
                page.get_by_text("待操作员绑定新项目 UUID",exact=False).wait_for(timeout=15000)
                # Project rename uses authoritative revision and realtime reread.
                page.get_by_label("新名称",exact=True).wait_for(timeout=12000);page.get_by_label("新名称",exact=True).fill("Renamed Fixture")
                mutation("business",lambda:page.get_by_role("button",name="保存名称",exact=True).click())
                page.get_by_text("Renamed Fixture",exact=True).last.wait_for()
                page.get_by_role("tab",name="用户与代理",exact=True).click()
                page.get_by_label("真人登录名").fill("reviewer");page.get_by_label("真人显示名").fill("Independent reviewer")
                invitation=mutation("identity",lambda:page.get_by_role("button",name="生成本人登记邀请").click())["invitation_code"]
                page.get_by_role("button",name="我已保存",exact=True).click()
                # Second genuine browser context. Admin never sees or sets the recipient password.
                other=browser.new_page();other.goto(origin);other.get_by_role("button",name="接受账号邀请").click()
                other.get_by_label("本人收到的邀请授权").fill(invitation);other.get_by_label("新口令",exact=True).fill(invite_password);other.get_by_label("重复新口令").fill(invite_password)
                with other.expect_response(lambda r:urlsplit(r.url).path=="/ui/invitation" and r.request.method=="POST") as enrolled:other.get_by_role("button",name="确认建立本人账户").click()
                assert enrolled.value.status==200;reviewer=enrolled.value.json()["principal_id"]
                other.close()
                page.get_by_role("button",name="Independent reviewer · HUMAN",exact=True).wait_for(timeout=15000)
                page.get_by_role("button",name="Independent reviewer · HUMAN",exact=True).click()
                mutation("business",lambda:page.get_by_role("button",name="保存档案",exact=True).click())
                page.get_by_label("独立代理名称").fill("Fixture Agent")
                worker=mutation("identity",lambda:page.get_by_role("button",name="新增代理主体").click())["id"]
                page.get_by_role("button",name="Fixture Agent · EXECUTOR",exact=True).click()
                mutation("business",lambda:page.get_by_role("button",name="保存档案",exact=True).click())
                page.get_by_role("tab",name="成员与角色",exact=True).click();page.get_by_label("当前项目").select_option(project)
                try:page.get_by_label("已登记主体 UUID").wait_for(timeout=7000)
                except Exception:
                    print("Member UI diagnostic (synthetic only):",page.locator(".admin-desk").inner_text(),flush=True)
                    print("Project selection:",page.get_by_label("当前项目").input_value(),flush=True)
                    raise
                page.get_by_label("已登记主体 UUID").fill(worker)
                page.get_by_label("DEVELOPER",exact=True).check()
                mutation("business",lambda:page.get_by_role("button",name="保存成员角色").click())
                page.get_by_role("button",name="Fixture Agent · EXECUTOR",exact=True).wait_for(timeout=15000)
                page.get_by_label("已登记主体 UUID").fill(reviewer)
                page.get_by_label("DEVELOPER",exact=True).uncheck()
                page.get_by_label("REVIEWER",exact=True).check()
                page.get_by_label("EDITOR",exact=True).check()
                mutation("business",lambda:page.get_by_role("button",name="保存成员角色").click())
                page.get_by_role("tab",name="需求",exact=True).click();page.get_by_label("当前项目").select_option(project)
                page.get_by_role("button",name="新建需求",exact=True).click()
                page.get_by_label("标题",exact=True).fill("Fixture requirement A");page.get_by_label("Markdown 正文").fill("# Original")
                page.get_by_label("验收条件 1",exact=True).fill("Observe actual success")
                created=mutation("business",lambda:page.get_by_role("button",name="创建草稿").click());req=created["requirement"]["id"]
                # The registered URL and old project UUID do not authorize a new project.
                with client() as h:
                    header=web_headers(admin_token,admin_csrf,origin)
                    with sqlite3.connect(db) as c:revision=str(c.execute("SELECT revision FROM requirements WHERE id=?",(req,)).fetchone()[0])
                    op={"action":"requirementActivate","input":{"idempotency_key":str(uuid.uuid4()),"project_id":project,"requirement_id":req,"expected_revision":revision,"version":"1","base_sha":sha,"plan":None,"rerun_from":None}}
                    assert h.post("/ui/manage/business",headers=header,json=op).status_code==403
                # The local fixture deployment operator explicitly binds the *new* UUID.
                # Only operator-maintained private config changes; no arbitrary Web paths.
                stop(server,proxy);bind_repo([project]);server,proxy=launch(db)
                page.get_by_label("管理分类").get_by_role("tab",name="项目",exact=True).click()
                page.get_by_text("已绑定可信仓库，可选择独立需求基线。",exact=True).wait_for(timeout=25000)
                page.get_by_role("tab",name="需求",exact=True).click()
                page.get_by_role("button",name="Fixture requirement A · 草稿").click()
                page.get_by_label("独立需求仓库").select_option(repo_url)
                page.get_by_role("button",name="保存新版本").wait_for(timeout=15000)
                page.get_by_label("标题",exact=True).fill("Fixture requirement B")
                mutation("business",lambda:page.get_by_role("button",name="保存新版本").click())
                page.get_by_role("button",name="Fixture requirement B · 草稿").wait_for(timeout=15000)
                page.once("dialog",lambda d:d.accept());mutation("business",lambda:page.get_by_role("button",name="归档需求",exact=True).click())
                page.get_by_role("button",name="恢复需求",exact=True).wait_for(timeout=15000)
                page.once("dialog",lambda d:d.accept());mutation("business",lambda:page.get_by_role("button",name="恢复需求",exact=True).click())
                page.get_by_role("button",name="Fixture requirement B · 草稿").click()
                page.get_by_label("已核验的基准提交 SHA").fill(sha)
                page.once("dialog",lambda d:d.accept());mutation("business",lambda:page.get_by_role("button",name="转可执行").click())
                # An independently authenticated EDITOR can select the project-bound
                # repository and create a draft, but cannot activate as OWNER.
                editor=browser.new_page();editor.goto(origin);browser_login(editor,"reviewer",invite_password)
                editor.get_by_role("button",name="管理",exact=True).wait_for(timeout=15000);editor.get_by_role("button",name="管理",exact=True).click()
                editor.get_by_label("管理分类").get_by_role("tab",name="需求",exact=True).click()
                editor.get_by_label("当前项目").select_option(project)
                editor.get_by_role("button",name="新建需求",exact=True).click()
                editor.get_by_label("独立需求仓库").select_option(repo_url)
                editor.get_by_label("标题",exact=True).fill("Independent EDITOR draft");editor.get_by_label("Markdown 正文").fill("Draft only")
                editor.get_by_label("验收条件 1").fill("No independent execution yet")
                with editor.expect_response(lambda r:urlsplit(r.url).path=="/ui/manage/business" and r.request.method=="POST") as draft:
                    editor.get_by_role("button",name="创建草稿").click()
                assert draft.value.status==200
                editor.get_by_label("已核验的基准提交 SHA").fill(sha)
                assert editor.get_by_role("button",name="转可执行").is_disabled()
                editor.close()
                page.get_by_role("tab",name="OAuth 客户端",exact=True).click()
                page.get_by_label("独立客户端 ID").fill("fixture-muse");select_principal(page,"代理主体","Fixture Agent");select_principal(page,"授权真人（可选）","Fixture Administrator");page.get_by_label("实际客户端登记的精确回调 URI").fill("http://127.0.0.1:18902/callback")
                mutation("identity",lambda:page.get_by_role("button",name="登记客户端").click())
                # A different real enabled HUMAN, not the acting admin, is explicitly
                # selected through the live search control. Consent can be performed
                # only by that selected actual grantor.
                # Each active OAuth actor intentionally has one unique independent client.
                page.get_by_role("tab",name="用户与代理",exact=True).click()
                page.get_by_label("独立代理名称").fill("Peer Agent")
                peer_actor=mutation("identity",lambda:page.get_by_role("button",name="新增代理主体").click())["id"]
                page.get_by_role("tab",name="OAuth 客户端",exact=True).click()
                page.get_by_label("独立客户端 ID").fill("fixture-peer")
                select_principal(page,"代理主体","Peer Agent")
                select_principal(page,"授权真人（可选）","Independent reviewer")
                page.get_by_label("实际客户端登记的精确回调 URI").fill("http://127.0.0.1:18903/callback")
                mutation("identity",lambda:page.get_by_role("button",name="登记客户端").click())
                with client() as h:
                    ah=web_headers(admin_token,admin_csrf,origin)
                    with sqlite3.connect(db) as c:rev=str(c.execute("SELECT revision FROM projects WHERE id=?",(project,)).fetchone()[0])
                    peer_member={"action":"memberSet","input":{"idempotency_key":str(uuid.uuid4()),"project_id":project,"principal_id":peer_actor,"expected_revision":rev,"enabled":True,"roles":["READER"],"reason":"fixture peer explicit independent read role"}}
                    assert h.post("/ui/manage/business",headers=ah,json=peer_member).status_code==200
                    peer_uri="http://127.0.0.1:18903/callback"
                    def peer_consent(login,pw,expected):
                        v=secrets.token_urlsafe(32);st=secrets.token_urlsafe(32)
                        params={"client_id":"fixture-peer","redirect_uri":peer_uri,"response_type":"code","resource":resource,"scope":"co-partner:mcp","state":st,"code_challenge":base64.urlsafe_b64encode(hashlib.sha256(v.encode()).digest()).decode().rstrip("="),"code_challenge_method":"S256"}
                        f=h.get("/oauth/authorize",params=params);assert f.status_code==200
                        cs=re.search(r'name="csrf" value="([^"]+)"',f.text).group(1)
                        r=h.post("/oauth/authorize",headers={"Origin":origin},data={"csrf":cs,"login":login,"password":pw,"decision":"approve"});assert r.status_code==expected
                        if expected==303:
                            co=parse_qs(urlsplit(r.headers["location"]).query)["code"][0]
                            t=h.post("/oauth/token",data={"grant_type":"authorization_code","client_id":"fixture-peer","redirect_uri":peer_uri,"code":co,"code_verifier":v,"resource":resource})
                            assert t.status_code==200
                            return t.json()["access_token"]
                    peer_consent("fixtureadmin",password,403)
                    peer_token=peer_consent("reviewer",invite_password,303)
                    assert h.post("/mcp",headers={"Authorization":"Bearer "+peer_token,"Accept":"application/json, text/event-stream"},json={"jsonrpc":"2.0","id":1,"method":"tools/list"}).status_code==200
                    peek=h.post("/mcp",headers={"Authorization":"Bearer "+peer_token,"Accept":"application/json, text/event-stream"},json={"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"co_partner_project_get","arguments":{"project_id":project}}})
                    assert peek.status_code==200 and '"isError":false' in peek.text.replace(" ","")
                    with sqlite3.connect(db) as c:assert c.execute("SELECT actor_id,grantor_id FROM oauth_grants WHERE client_id='fixture-peer' AND revoked_sec IS NULL").fetchone()==(peer_actor,reviewer)
                    ah=web_headers(admin_token,admin_csrf,origin)
                    def register_bad(cid,kind,grantor,redirect):
                        return h.post("/ui/manage/identity",headers=ah,json={"operation_id":str(uuid.uuid4()),"command":{"action":"registerClient","client_id":cid,"client_type":kind,"grantor_id":grantor,"actor_id":worker,"redirect_uri":redirect}})
                    assert register_bad("fixture-wrongkind","PUBLIC",worker,peer_uri).status_code==403
                    assert register_bad("fixture-badservice","SERVICE",reviewer,None).status_code==400
                # Token/client old reset evidence: independently create dedicated service
                page.get_by_role("tab",name="用户与代理",exact=True).click();page.get_by_label("独立代理名称").fill("Machine Agent")
                machine_id=mutation("identity",lambda:page.get_by_role("button",name="新增代理主体").click())["id"]
                page.get_by_role("tab",name="OAuth 客户端",exact=True).click()
                page.get_by_label("独立客户端 ID").fill("fixture-machine");select_principal(page,"代理主体","Machine Agent");page.get_by_label("客户端类型").select_option("SERVICE")
                # No clipboard write before explicit click; same receipt only.
                page.context.grant_permissions(["clipboard-read","clipboard-write"],origin=origin)
                page.evaluate("navigator.clipboard.writeText('clipboard-fixture-before')")
                machine_secret=mutation("identity",lambda:page.get_by_role("button",name="登记客户端").click())["client_secret"]
                assert page.evaluate("navigator.clipboard.readText()")=="clipboard-fixture-before"
                page.get_by_role("button",name="复制客户端密钥",exact=True).click(timeout=3000)
                expect=__import__("playwright.sync_api",fromlist=["expect"]).expect
                expect(page.get_by_text("客户端密钥已复制",exact=True)).to_be_visible()
                assert page.evaluate("navigator.clipboard.readText()")==machine_secret
                page.get_by_role("button",name="我已保存",exact=True).click()
                assert page.get_by_role("button",name="复制客户端密钥",exact=True).count()==0
                page.evaluate("navigator.clipboard.writeText('')")
                # Actual API denies privileged mutations from stale or crossed identity/Origin.
                with client() as h:
                    auth=web_headers(admin_token,admin_csrf,origin)
                    ident={"operation_id":str(uuid.uuid4()),"command":{"action":"createExecutor","display":"Idempotent Agent"}}
                    assert h.post("/ui/manage/identity",json=ident,headers={**auth,"Origin":"https://outside.invalid"}).status_code==403
                    first=h.post("/ui/manage/identity",json=ident,headers=auth);second=h.post("/ui/manage/identity",json=ident,headers=auth)
                    assert first.status_code==second.status_code==200 and first.json()==second.json()
                    deny={"action":"principalDisable","input":{"idempotency_key":str(uuid.uuid4()),"principal_id":admin_id,"reason":"fixture self/last"}}
                    assert h.post("/ui/manage/business",json=deny,headers=auth).status_code==403
                    # Old initial ticket cannot be replayed after genuine account appears.
                    st=h.get("/ui/setup").json();assert st["initialized"] and not st["available"]
                    assert h.post("/ui/setup",headers={"Origin":origin},json={"code":setup,"csrf":st["csrf"],"login":"attacker","display":"Attacker","password":password}).status_code==403
                    old_machine=h.post("/oauth/token",data={"grant_type":"client_credentials","resource":resource},auth=("fixture-machine",machine_secret));assert old_machine.status_code==200
                    old_machine_token=old_machine.json()["access_token"]
                    # OAuth diagnostics: real HTTP, fixed types only; no input or identity leakage.
                    import select
                    scope="co-partner:mcp"; grant={"grant_type":"client_credentials","resource":resource,"scope":scope}
                    basic=("fixture-machine",machine_secret); badsecret="X"*43
                    malicious="unsafe-fixture-request-marker"
                    failures={}
                    def failed(path,reason,error,status,**kw):
                        response=h.post(path,**kw)
                        assert response.status_code==status
                        assert response.json()=={"error":error}
                        rid=response.headers.get("x-request-id","")
                        assert str(uuid.UUID(rid))==rid and rid not in failures
                        failures[rid]=reason
                        if error=="invalid_client":assert response.headers["www-authenticate"]=='Basic realm="co-partner"'
                    path="/oauth/token"
                    failed(path,"credential_mismatch","invalid_client",401,data=grant,auth=(basic[0],badsecret))
                    failed(path,"client_not_registered","invalid_client",401,data=grant,auth=(malicious,badsecret),headers={"X-Request-Id":malicious})
                    failed(path,"credential_shape","invalid_client",401,data=grant,auth=(basic[0],"incorrect"))
                    failed(path,"mixed_auth","invalid_client",401,data={**grant,"client_id":basic[0]},auth=basic)
                    failed(path,"malformed_basic","invalid_client",401,data=grant,headers={"Authorization":"Basic !!!"})
                    failed(path,"multiple_authorization","invalid_client",401,data=grant,headers=[("Authorization","Basic !!!"),("Authorization","Basic ###")])
                    failed(path,"missing_client_id","invalid_client",401,data=grant)
                    failed(path,"invalid_target","invalid_target",400,data={**grant,"resource":origin+"/"+malicious},auth=basic)
                    failed(path,"invalid_scope","invalid_scope",400,data={**grant,"scope":malicious},auth=basic)
                    failed(path,"unexpected_grant_fields","invalid_client",401,data={**grant,"code":""},auth=basic)
                    failed(path,"unsupported_grant_type","unsupported_grant_type",400,data={**grant,"grant_type":malicious},auth=basic)
                    failed(path,"malformed_form","invalid_request",422,data={"client_secret":malicious},headers={"X-Request-Id":malicious})
                    failed("/oauth/revoke","credential_mismatch","invalid_client",401,data={"token":old_machine_token},auth=(basic[0],badsecret))
                    failed(path,"client_id_shape","invalid_client",401,data={**grant,"client_id":"/"+malicious,"client_secret":badsecret})
                    failed(path,"credential_method","invalid_client",401,data={**grant,"client_id":basic[0]})
                    failed(path,"client_grant_type","invalid_client",401,data={**grant,"grant_type":"authorization_code"},auth=basic)
                    good=h.post(path,data={**grant,"client_id":basic[0],"client_secret":machine_secret})
                    assert good.status_code==200 and "refresh_token" not in good.json()
                    temporary=good.json()["access_token"]
                    assert h.post("/oauth/revoke",data={"token":temporary},auth=basic).status_code==200
                    assert h.post("/mcp",headers={"Authorization":"Bearer "+temporary,"Accept":"application/json, text/event-stream"},json={"jsonrpc":"2.0","id":1,"method":"tools/list"}).status_code==401
                    assert h.post("/oauth/revoke",data={"token":malicious},auth=basic).status_code==200
                    assert h.post("/mcp",headers={"Authorization":"Bearer "+admin_token,"Accept":"application/json, text/event-stream"},json={"jsonrpc":"2.0","id":1,"method":"tools/list"}).status_code==401
                    # Disable the same synthetic client, then verify the externally identical 401.
                    assert h.post("/ui/manage/identity",headers=auth,json={"operation_id":str(uuid.uuid4()),"command":{"action":"disableClient","id":basic[0]}}).status_code==200
                    failed(path,"client_disabled","invalid_client",401,data=grant,auth=basic)
                    captured=b""
                    while select.select([server.stderr],[],[],0.2)[0]:
                        chunk=os.read(server.stderr.fileno(),65536)
                        if not chunk:break
                        captured+=chunk
                    for private in [machine_secret,old_machine_token,temporary,admin_token,malicious,badsecret,basic[0],password]:
                        assert private.encode() not in captured
                    logs={}
                    for line in captured.splitlines():
                        if line.startswith(b'{"event":"oauth_failure"'):
                            obj=json.loads(line)
                            assert set(obj)=={"event","request_id","endpoint","auth_method","grant_type","reason"}
                            assert obj["request_id"] not in logs
                            logs[obj["request_id"]]=obj["reason"]
                    assert all(logs.get(rid)==reason for rid,reason in failures.items())
                    assert len(failures)==17
                    print("PASS: synthetic OAuth diagnostic correlation; fixed 17 failure cases, Basic/form, revoke, JWT isolation; secret and raw marker absent from logs",flush=True)
                    # Ordinary user requests admin scope, server must reject rather than silently elevate.
                    state=secrets.token_urlsafe(32);verifier=secrets.token_urlsafe(32);challenge=base64.urlsafe_b64encode(hashlib.sha256(verifier.encode()).digest()).decode().rstrip("=")
                    args={"client_id":"co-partner-workbench","redirect_uri":origin+"/oauth/callback","response_type":"code","resource":resource,"scope":"co-partner:mcp co-partner:admin","state":state,"code_challenge":challenge,"code_challenge_method":"S256"}
                    form=h.get("/oauth/authorize",params=args);csrf=re.search(r'name="csrf" value="([^"]+)"',form.text).group(1)
                    assert h.post("/oauth/authorize",headers={"Origin":origin},data={"csrf":csrf,"login":"reviewer","password":invite_password,"decision":"approve"}).status_code==403
                    def wb(login,pw,admin=False):
                        with client() as isolated:
                            return web_login(isolated,login,pw,origin)
                    ordinary=wb("reviewer",invite_password)
                    assert h.post("/ui/manage/identity",json={"operation_id":str(uuid.uuid4()),"command":{"action":"createExecutor","display":"Unauthorized"}},headers=ordinary).status_code==403
                    with sqlite3.connect(db) as c:pr_rev=str(c.execute("SELECT revision FROM projects WHERE id=?",(project,)).fetchone()[0]);rq_rev=str(c.execute("SELECT revision FROM requirements WHERE id=?",(req,)).fetchone()[0])
                    rename={"action":"projectRename","input":{"project_id":project,"expected_revision":pr_rev,"idempotency_key":str(uuid.uuid4()),"name":"Forbidden rename"}}
                    assert h.post("/ui/manage/business",headers=ordinary,json=rename).status_code==403
                    archive={"action":"requirementArchive","input":{"project_id":project,"requirement_id":req,"expected_revision":rq_rev,"idempotency_key":str(uuid.uuid4()),"archived":True,"reason":"active run should refuse"}}
                    assert h.post("/ui/manage/business",headers=auth,json=archive).status_code==409
                    def ident_action(command,headers=auth,operation=None):
                        return h.post("/ui/manage/identity",headers=headers,json={"operation_id":operation or str(uuid.uuid4()),"command":command})
                    assert ident_action({"action":"setAdministrator","id":reviewer,"admin":True}).status_code==200
                    assert h.post("/ui/manage/identity",json=ident,headers=ordinary).status_code==401
                    reviewer_admin=wb("reviewer",invite_password,True)
                    assert h.post("/ui/manage/business",headers=reviewer_admin,json=deny).status_code==403 # another admin cannot disable last owner
                    # While a second admin exists, the only actual project owner still
                    # cannot lose native login through the real local TTY.
                    disable_login(db,"fixtureadmin",False)
                    old_pending=ident_action({"action":"inviteHuman","login":"demoted-invite","display":"Demoted invitation","admin":False},headers=reviewer_admin)
                    assert old_pending.status_code==200
                    race_pending=ident_action({"action":"inviteHuman","login":"race-invite","display":"Race invitation","admin":False},headers=reviewer_admin)
                    assert race_pending.status_code==200
                    def redeem_invite(code):
                        with client() as c:
                            csrf=c.get("/ui/setup").json()["csrf"]
                            return c.post("/ui/invitation",headers={"Origin":origin},json={"code":code,"csrf":csrf,"login":"","display":"","password":"test-"+secrets.token_urlsafe(24)}).status_code
                    # HTTP exchange races a real serialized admin demotion; never revive an
                    # unused invitation when the inviter is legally promoted again.
                    with ThreadPoolExecutor(max_workers=2) as workers:
                        future=workers.submit(redeem_invite,race_pending.json()["invitation_code"])
                        assert ident_action({"action":"setAdministrator","id":reviewer,"admin":False}).status_code==200
                        raced=future.result()
                    assert raced in (200,403),raced
                    assert h.post("/ui/manage/identity",json=ident,headers=reviewer_admin).status_code==401
                    assert ident_action({"action":"setAdministrator","id":reviewer,"admin":True}).status_code==200
                    assert redeem_invite(old_pending.json()["invitation_code"])==403
                    assert redeem_invite(race_pending.json()["invitation_code"])==403
                    with sqlite3.connect(db) as c:
                        assert c.execute("SELECT revoked_sec FROM oauth_web_invites WHERE id=?",(old_pending.json()["id"],)).fetchone()[0] is not None
                        settled=c.execute("SELECT consumed_sec,revoked_sec FROM oauth_web_invites WHERE id=?",(race_pending.json()["id"],)).fetchone()
                        assert (settled[0] is not None)==(raced==200) and (settled[0] is not None or settled[1] is not None)
                    assert ident_action({"action":"setAdministrator","id":reviewer,"admin":False}).status_code==200
                    # Another OWNER is real and active when assigned, then allowed to
                    # lose its native login because the primary actual owner remains.
                    def member_set(id,enable,roles):
                        with sqlite3.connect(db) as c:rev=str(c.execute("SELECT revision FROM projects WHERE id=?",(project,)).fetchone()[0])
                        cmd={"action":"memberSet","input":{"idempotency_key":str(uuid.uuid4()),"project_id":project,"principal_id":id,"expected_revision":rev,"enabled":enable,"roles":roles,"reason":"fixture lifecycle"}}
                        return h.post("/ui/manage/business",headers=auth,json=cmd)
                    assert member_set(reviewer,True,["OWNER","REVIEWER"]).status_code==200
                    disable_login(db,"reviewer",True)
                    assert h.post("/mcp",headers={"Authorization":"Bearer "+peer_token,"Accept":"application/json, text/event-stream"},json={"jsonrpc":"2.0","id":1,"method":"tools/list"}).status_code==401
                    assert ident_action({"action":"registerClient","client_id":"fixture-disabled-grantor","client_type":"PUBLIC","grantor_id":reviewer,"actor_id":worker,"redirect_uri":peer_uri}).status_code==403
                    assert member_set(admin_id,False,[]).status_code==409
                    assert member_set(reviewer,True,["OWNER"]).status_code==400
                    bad_owner={"action":"projectCreate","input":{"idempotency_key":str(uuid.uuid4()),"slug":"inactive-owner","name":"Disabled Owner","repository_url":repo_url,"target_ref":"refs/heads/main","owner_principal_id":reviewer,"policy":registered["policy"]["policy"]}}
                    assert h.post("/ui/manage/business",headers=auth,json=bad_owner).status_code==400
                    assert member_set(reviewer,False,[]).status_code==200
                    disable_login(db,"fixtureadmin",False)
                    temp_agent=first.json()["id"]
                    assert ident_action({"action":"rename","id":temp_agent,"display":"Renamed temporary actor"}).status_code==200
                    assert h.post("/ui/manage/business",headers=auth,json={"action":"principalDisable","input":{"principal_id":temp_agent,"idempotency_key":str(uuid.uuid4()),"reason":"fixture retire"}}).status_code==200
                    invite_id=str(uuid.uuid4());invite_cmd={"action":"inviteHuman","login":"revoked-invite","display":"Revoked invitation","admin":False}
                    invited=ident_action(invite_cmd,operation=invite_id);assert invited.status_code==200
                    replay_invite=ident_action(invite_cmd,operation=invite_id);assert replay_invite.status_code==200 and replay_invite.json().get("secretAlreadyShown") and "invitation_code" not in replay_invite.json()
                    assert ident_action({"action":"revokeInvite","id":invited.json()["id"]}).status_code==200
                    invite_csrf=h.get("/ui/setup").json()["csrf"]
                    assert h.post("/ui/invitation",headers={"Origin":origin},json={"code":invited.json()["invitation_code"],"csrf":invite_csrf,"login":"","display":"","password":invite_password}).status_code==403
                assert not page_errors,page_errors
                browser.close()
            issue(db,ok=False)
            # Real official SDK uses preregistered OAuth; no hand-copied bearer.
            from mcp import ClientSession
            from mcp.client.auth import OAuthClientProvider
            from mcp.client.streamable_http import streamable_http_client
            from mcp.shared.auth import OAuthClientMetadata,OAuthClientInformationFull
            import sys
            sys.path.insert(0,str(Path(__file__).resolve().parents[1]/"ops/oauth"))
            from local_owner_console import MemoryStorage
            sdk_tokens={}
            async def sdk():
                md=OAuthClientMetadata(redirect_uris=["http://127.0.0.1:18902/callback"],token_endpoint_auth_method="none",scope="co-partner:mcp")
                storage=MemoryStorage(OAuthClientInformationFull(client_id="fixture-muse",**md.model_dump()));captured=None
                async def open_authorization(url):
                    nonlocal captured
                    async with httpx.AsyncClient(verify=tls,trust_env=False,timeout=20) as h:
                        r=await h.get(url);csrf=re.search(r'name="csrf" value="([^"]+)"',r.text).group(1)
                        consent=await h.post(origin+"/oauth/authorize",headers={"Origin":origin},data={"csrf":csrf,"login":"fixtureadmin","password":password,"decision":"approve"});assert consent.status_code==303
                        fields=parse_qs(urlsplit(consent.headers["location"]).query);captured=(fields["code"][0],fields["state"][0])
                async def callback():return captured
                auth=OAuthClientProvider(resource,md,storage,open_authorization,callback)
                async with httpx.AsyncClient(auth=auth,verify=tls,trust_env=False,timeout=20,limits=httpx.Limits(max_keepalive_connections=0,max_connections=8)) as transport:
                    async with streamable_http_client(resource,http_client=transport) as (read,write,_):
                        async with ClientSession(read,write) as session:
                            await session.initialize();assert len((await session.list_tools()).tools)==41
                            assert not (await session.call_tool("co_partner_project_get",{"project_id":project})).isError
                            result=await session.call_tool("co_partner_work_item_claim",{"project_id":project,"idempotency_key":str(uuid.uuid4()),"phase":"DEVELOP"})
                            assert not result.isError
                            payload=result.structuredContent or json.loads(result.content[0].text)
                            assignment=payload["result"]["assignment"]
                            spec=assignment["workspace_spec"]
                            actual=Path(spec["worktree_path"])
                            assert spec["base_sha"]==sha and workspace in actual.parents and actual.is_dir()
                            assert subprocess.check_output(["git","-C",str(actual),"rev-parse","HEAD"],text=True).strip()==sha
                assert storage.tokens and storage.tokens.refresh_token
                sdk_tokens["access"]=storage.tokens.access_token;sdk_tokens["refresh"]=storage.tokens.refresh_token
            asyncio.run(sdk())
            with client() as h:
                headers=web_headers(admin_token,admin_csrf,origin)
                with sqlite3.connect(db) as c:
                    gid=c.execute("SELECT grant_id FROM oauth_grants WHERE client_id='fixture-muse' AND revoked_sec IS NULL").fetchone()[0]
                assert h.post("/ui/manage/identity",headers=headers,json={"operation_id":str(uuid.uuid4()),"command":{"action":"revokeGrant","id":gid}}).status_code==200
                assert h.post("/mcp",headers={"Authorization":"Bearer "+sdk_tokens["access"],"Accept":"application/json, text/event-stream"},json={"jsonrpc":"2.0","id":1,"method":"tools/list"}).status_code==401
                assert h.post("/ui/manage/identity",headers=headers,json={"operation_id":str(uuid.uuid4()),"command":{"action":"disableClient","id":"fixture-muse"}}).status_code==200
                assert h.post("/oauth/token",data={"grant_type":"refresh_token","client_id":"fixture-muse","resource":resource,"refresh_token":sdk_tokens["refresh"]}).status_code in (400,401)

            with sqlite3.connect(db) as c:
                assert c.execute("PRAGMA integrity_check").fetchone()==("ok",) and not c.execute("PRAGMA foreign_key_check").fetchall()
                assert c.execute("SELECT count(*) FROM requirement_versions WHERE requirement_id=?",(req,)).fetchone()==(2,)
                assert c.execute("SELECT archived_at_ms FROM requirements WHERE id=?",(req,)).fetchone()==(None,)
                assert c.execute("SELECT count(*) FROM oauth_web_receipts WHERE result_json LIKE '%invitation_code%' OR result_json LIKE '%client_secret%'").fetchone()==(0,)
                dump="\n".join(c.iterdump())
                for raw in [setup,rotated,password,invite_password,recovery,invitation,machine_secret,admin_token,old_machine_token]:assert raw not in dump
            print("PASS: real Chromium initial admin, invite recipient, independent reviewer/actor profile, project rename, membership, requirement create/version/archive/restore/activation, native registered OAuth clients; distinct selected HUMAN consent, wrong/disabled grantor and invalid SERVICE grantor rejected; manual roles, actual login OWNER/admin protection via TTY, concurrent demotion and invitation redemption, no invite resurrection after regrant, explicit operator repository UUID binding, arbitrary URL rejection, archived active Run refusal, user/client/grant/invite revocation, exact API idempotency, no secrets in persisted receipts; official SDK 41 tools, authorized query and manual isolated Git claim",flush=True)
        finally:stop(server,proxy)
        # New runtime DB at the SAME canonical issuer; old credentials cannot be authorized.
        fresh=str(root/"fresh.db");bind_repo([])
        pre_restore=issue(fresh)
        child=pexpect.spawn(binary,["oauth-invalidate-grants",fresh],env=env,encoding="utf8",timeout=45)
        try:
            child.expect_exact("Type exactly INVALIDATE ALL NATIVE GRANTS AND LOGINS to confirm the inspected local action.")
            child.sendline("INVALIDATE ALL NATIVE GRANTS AND LOGINS");child.expect(pexpect.EOF);child.close();assert child.exitstatus==0
        finally:
            if child.isalive():child.terminate(force=True)
        server,proxy=launch(fresh)
        try:
            with client() as h:assert not h.get("/ui/setup").json()["available"]
        finally:stop(server,proxy)
        fresh_code=issue(fresh);server,proxy=launch(fresh)
        try:
            with client() as h:
                assert h.post("/mcp",headers={"Authorization":"Bearer "+admin_token,"Accept":"application/json, text/event-stream"},json={"jsonrpc":"2.0","id":1,"method":"tools/list"}).status_code==401
                assert h.post("/oauth/token",data={"grant_type":"client_credentials","resource":resource},auth=("fixture-machine",machine_secret)).status_code==401
                st=h.get("/ui/setup").json();assert st["available"]
                assert h.post("/ui/setup",headers={"Origin":origin},json={"code":pre_restore,"csrf":st["csrf"],"login":"stale","display":"Stale setup","password":"test-"+secrets.token_urlsafe(24)}).status_code==403
            def race(i):
                with client() as h:
                    status=h.get("/ui/setup").json()
                    return h.post("/ui/setup",headers={"Origin":origin},json={"code":fresh_code,"csrf":status["csrf"],"login":f"racer{i}","display":"Independent fixture contender","password":"race-"+secrets.token_urlsafe(24)}).status_code
            with ThreadPoolExecutor(max_workers=2) as workers:statuses=list(workers.map(race,range(2)))
            assert sorted(statuses)==[200,403],statuses
            issue(fresh,ok=False)
            with sqlite3.connect(fresh) as c:
                winner=c.execute("SELECT login_name FROM oauth_accounts WHERE is_admin=1").fetchone()[0]
            disable_login(fresh,winner,False)
            with sqlite3.connect(fresh) as c:
                assert c.execute("SELECT count(*) FROM oauth_accounts WHERE is_admin=1 AND enabled=1").fetchone()==(1,)
                assert c.execute("SELECT count(*) FROM projects").fetchone()==(0,)
            with sqlite3.connect(db) as c:assert c.execute("SELECT count(*) FROM projects").fetchone()==(1,)
            print("PASS: fresh empty DB same issuer rejects previous access/client secret, two actual concurrent setup submissions exactly one admin, consumed setup cannot reopen, old fixture DB unaffected",flush=True)
        finally:stop(server,proxy)
if __name__=="__main__":
    import sys
    main(sys.argv[1])
