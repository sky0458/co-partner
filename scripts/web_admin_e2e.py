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
    sibling=client.get("/ui/web/status")
    assert sibling.status_code==200 and sibling.json()["csrf"]==csrf
    assert "set-cookie" not in sibling.headers  # neither rotate nor extend validity by reading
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
        env={**os.environ,"CO_PARTNER_LOCAL_OPERATOR":"1","CO_PARTNER_ORIGIN":origin,"CO_PARTNER_HTTP_ENABLED":"1","CO_PARTNER_HTTP_BIND":"127.0.0.1:0","CO_PARTNER_WORKBENCH_ASSETS":assets,"CO_PARTNER_TRUSTED_GIT_URL":repo_url,"CO_PARTNER_TRUSTED_GIT_CHECKOUT":str(repo),"TOKIO_WORKER_THREADS":"2"}
        workspace=root/"workspaces";workspace.mkdir(mode=0o700);registry=root/"trusted-git.json"
        old_project=str(uuid.uuid4())
        def bind_repo(projects):
            registry.write_text(json.dumps([{"repository_url":repo_url,"checkout":str(repo),"workspace_root":str(workspace),"projects":projects}]))
            registry.chmod(0o600)
        bind_repo([old_project]);env["CO_PARTNER_GIT_REGISTRY"]=str(registry)
        env.pop("CO_PARTNER_TRUSTED_GIT_URL",None);env.pop("CO_PARTNER_TRUSTED_GIT_CHECKOUT",None)
        def issue(path,ok=True):
            child=pexpect.spawn(binary,["account-setup-issue",path],env=env,encoding="utf8",timeout=45)
            try:
                child.expect_exact("Type exactly ISSUE WEB SETUP to confirm the inspected local action.");child.sendline("ISSUE WEB SETUP");child.expect(pexpect.EOF);out=child.before;child.close()
                assert (child.exitstatus==0)==ok
                if ok:return re.search(r"authorization \(one-time, ten minutes, do not paste into chat\): (cpset_[A-Za-z0-9_-]{43})",out).group(1)
            finally:
                if child.isalive():child.terminate(force=True)
        def disable_login(path,login,ok):
            child=pexpect.spawn(binary,["account-disable-login",path,login],env=env,encoding="utf8",timeout=45)
            try:
                child.expect_exact("Type exactly DISABLE LOGIN "+login+" to confirm the inspected local action.")
                child.sendline("DISABLE LOGIN "+login);child.expect(pexpect.EOF);child.close()
                assert (child.exitstatus==0)==ok
            finally:
                if child.isalive():child.terminate(force=True)
        assert subprocess.run([binary,"account-setup-issue",db],env=env,input=b"ISSUE WEB SETUP\n",capture_output=True).returncode!=0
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
                page.get_by_role("tab",name="接入邀请",exact=True).click()
                select_principal(page,"选择已有代理","Fixture Agent")
                result=mutation("identity",lambda:page.get_by_role("button",name="生成邀请链接",exact=True).click())
                invite=result["invitation_url"];raw=invite.split("#invite=")[1]
                with client() as h:
                    assert h.get("/connect").status_code==200
                    assert h.get("/api/clients/register").status_code==405
                    assert h.post("/api/clients/register",headers={"Origin":"https://outside.invalid"},json={"invitation":raw,"name":"unexpected"}).status_code==403
                recipient=browser.new_page();recipient.goto(invite)
                recipient.get_by_label("客户端名称").fill("Muse Fixture")
                recipient.wait_for_function("() => !location.hash",timeout=8000)
                with recipient.expect_response(lambda r:urlsplit(r.url).path=="/api/clients/register") as r:recipient.get_by_role("button",name="登记并生成访问密钥").click()
                assert r.value.status==201,r.value.status
                enrolled=r.value.json();ck=enrolled["key"]["access_key"];cid=enrolled["client_id"];kid=enrolled["key"]["id"];assert ck.startswith("cpk_")
                recipient.get_by_text(ck,exact=True).wait_for()
                recipient.get_by_role("button",name="我已保存").click();assert recipient.get_by_text(ck,exact=True).count()==0
                recipient.close()
                async def sdk():
                    from mcp import ClientSession
                    from mcp.client.streamable_http import streamable_http_client
                    async with httpx.AsyncClient(verify=tls,trust_env=False,headers={"Authorization":"Bearer "+ck}) as http:
                        async with streamable_http_client(resource,http_client=http) as (read,write,_):
                            async with ClientSession(read,write) as session:
                                await session.initialize(); available=await session.list_tools();assert len(available.tools)==41
                                read=await session.call_tool("co_partner_project_list",{});assert not read.isError
                                write=await session.call_tool("co_partner_project_register",{});assert write.isError
                with ThreadPoolExecutor(max_workers=1) as pool:pool.submit(asyncio.run,sdk()).result()
                with client() as h:
                    header=web_headers(admin_token,admin_csrf,origin)
                    def admin(action,op=None):
                        return h.post("/ui/manage/identity",headers=header,json={"operation_id":op or str(uuid.uuid4()),"command":action})
                    def auth(raw):
                        return h.post("/mcp",headers={"Authorization":"Bearer "+raw,"Accept":"application/json, text/event-stream"},json={"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"fixture","version":"1"}}}).status_code
                    assert auth(ck)==200 and auth(admin_token)==401
                    assert h.post("/oauth/token",data={"grant_type":"client_credentials"}).status_code==404
                    assert h.get("/.well-known/oauth-authorization-server").status_code==404
                    assert h.post("/mcp",headers={"Authorization":"Basic Zml4dHVyZTo="}).status_code==401
                    assert h.post("/api/clients/register",json={"invitation":raw,"name":"replay"}).status_code==401
                    more=admin({"action":"inviteClient","actor_id":worker,"read_only":True}).json()["invitation_url"].split("#invite=")[1]
                    def reg(i):
                        with client() as live:return live.post("/api/clients/register",json={"invitation":more,"name":"race","defer_key":True})
                    with ThreadPoolExecutor(max_workers=5) as pool:races=list(pool.map(reg,range(5)))
                    assert sorted(r.status_code for r in races)==[201,401,401,401,401]
                    deferred=[r.json() for r in races if r.status_code==201][0];receipt=deferred["receipt"];assert auth(receipt)==401
                    def first(id):return h.post("/api/clients/first-key",json={"receipt":receipt,"client_id":id})
                    assert first(cid).status_code==401
                    fresh=first(deferred["client_id"]);assert fresh.status_code==201;assert first(deferred["client_id"]).status_code==401
                    assert admin({"action":"revokeKey","client_id":cid,"id":fresh.json()["id"]}).status_code not in (200,201)
                    assert auth(fresh.json()["access_key"])==200
                    assert admin({"action":"disableClient","id":deferred["client_id"]}).status_code==200
                    assert auth(fresh.json()["access_key"])==401
                    # Create/rotate/revoke/delete a distinct key via the actual browser.
                    page.get_by_role("tab",name="接入客户端",exact=True).click()
                    row=page.locator("article").filter(has_text="Muse Fixture");row.get_by_role("button",name="新增密钥").click();row.get_by_label("密钥名称").fill("Spare Fixture")
                    extra=mutation("identity",lambda:row.get_by_role("button",name="生成",exact=True).click());assert auth(extra["access_key"])==200
                    page.get_by_role("tab",name="访问密钥",exact=True).click()
                    row=page.locator(f'article[data-key-id="{extra["id"]}"]')
                    page.once("dialog",lambda d:d.accept());rot=mutation("identity",lambda:row.get_by_role("button",name="轮换密钥").click());assert auth(extra["access_key"])==401 and auth(rot["access_key"])==200 and auth(ck)==200
                    assert not row.get_by_role("button",name="废弃",exact=True).is_visible(),"retired key must not remain actionable"
                    live=page.locator(f'article[data-key-id="{rot["id"]}"]')
                    page.once("dialog",lambda d:d.accept());mutation("identity",lambda:live.get_by_role("button",name="废弃",exact=True).click());assert auth(rot["access_key"])==401
                    page.once("dialog",lambda d:d.accept());mutation("identity",lambda:live.get_by_role("button",name="删除",exact=True).click())
                    replay_id=str(uuid.uuid4());act={"action":"createKey","client_id":cid,"label":"Idempotent"}
                    v=admin(act,replay_id).json();assert v["access_key"] and admin(act,replay_id).json().get("secretAlreadyShown") is True
                    assert "access_key" not in admin(act,replay_id).json()
                    past=admin({"action":"createKey","client_id":cid,"label":"expired","expires_sec":1});assert not past.is_success
                    assert auth(ck)==200
                browser.close()
            stop(server,proxy);server,proxy=launch(db)
            with client() as h:
                assert auth(ck)==200 and auth(rot["access_key"])==401
            with sqlite3.connect(db) as con:
                raw_dump="\n".join(con.iterdump());assert all(x not in raw_dump for x in [ck,raw,receipt,extra["access_key"],rot["access_key"],fresh.json()["access_key"]])
                assert con.execute("pragma integrity_check").fetchone()==("ok",) and not con.execute("pragma foreign_key_check").fetchall()
                assert con.execute("SELECT COUNT(*) FROM projects").fetchone()[0]==1
            assert page_errors==[],page_errors
            print("PASS Chromium administrator / enrollment / key lifecycle; unchanged Web JWT + project/review/requirements; official MCP initialize + 41 tools + read + denied write; five-way invite race; scoped receipts; old credential rejection; restart and digest-only DB",flush=True)
        finally:stop(server,proxy)
if __name__=="__main__":
    import sys
    main(sys.argv[1])
