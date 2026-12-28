"""Disposable native-only actual browser first run, management CRUD, SDK and reset isolation."""
import asyncio,base64,hashlib,json,os,re,secrets,socket,sqlite3,ssl,subprocess,tempfile,time,uuid
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from urllib.parse import urlsplit
import httpx,pexpect
from playwright.sync_api import sync_playwright
from loopback_tls_bridge import start as tls_start

def port():
    with socket.socket() as s:s.bind(("127.0.0.1",0));return s.getsockname()[1]
def web_headers(token,csrf,origin):
    return {"Cookie":"__Host-cp_web_session="+token,"X-CP-CSRF":csrf,"Origin":origin}
def web_login(client,login,password,origin):
    status=client.get("/ui/web/status");assert status.status_code==200
    if status.json()["authenticated"]:
        client.cookies.delete("__Host-cp_web_session")
        status=client.get("/ui/web/status");assert status.status_code==200
    csrf=status.json()["csrf"]
    sibling=client.get("/ui/web/status")
    assert sibling.status_code==200 and sibling.json()["csrf"]==csrf
    assert "set-cookie" not in sibling.headers
    response=client.post("/ui/web/login",json={"login":login,"password":password,"csrf":csrf},headers={"Origin":origin,"X-CP-CSRF":csrf})
    assert response.status_code==200,response.status_code
    return web_headers(response.cookies.get("__Host-cp_web_session"),response.json()["session"]["csrf"],origin)
def browser_login(page,login,password):
    form=page.get_by_role("form",name="登录工作台",exact=True)
    form.wait_for(state="visible")
    form.get_by_label("登录名",exact=True).fill(login);form.get_by_label("密码",exact=True).fill(password)
    with page.expect_response(lambda r:urlsplit(r.url).path=="/ui/web/login" and r.request.method=="POST",timeout=20000) as result:
        page.get_by_role("button",name="登录",exact=True).click()
    assert result.value.status==200
    info=result.value.json()["session"];cookie=next(c for c in page.context.cookies() if c["name"]=="__Host-cp_web_session")
    assert cookie["httpOnly"] and cookie["secure"] and cookie["sameSite"]=="Strict"
    return cookie["value"],info["csrf"]
def main(binary):
    binary=str(Path(binary).resolve())
    assets=str(Path(__file__).resolve().parents[1]/"frontend-svelte/build")
    with tempfile.TemporaryDirectory(prefix="cp-web-admin-real-") as tmp:
        root=Path(tmp);db=str(root/"native.db");apiport=port();origin=f"https://127.0.0.1:{apiport}";resource=origin+"/mcp"
        repo=root/"repo";repo.mkdir(mode=0o700)
        repo_url="https://example.invalid/co-partner-fixture"
        def git(*args):return subprocess.check_output(["git","-C",str(repo),*args],stderr=subprocess.DEVNULL,text=True).strip()
        git("init","-b","main");git("remote","add","origin",repo_url);git("-c","user.name=fixture","-c","user.email=fixture@example.invalid","commit","--allow-empty","-m","base");sha=git("rev-parse","HEAD")
        env={**os.environ,"CO_PARTNER_LOCAL_OPERATOR":"1","CO_PARTNER_ORIGIN":origin,"CO_PARTNER_HTTP_ENABLED":"1","CO_PARTNER_HTTP_BIND":"127.0.0.1:0","CO_PARTNER_WORKBENCH_ASSETS":assets,"TOKIO_WORKER_THREADS":"2"}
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
        server,proxy=launch(db);password="fixture-"+secrets.token_urlsafe(22)
        try:
            with client() as h:
                q=h.get("/ui/setup");assert q.status_code==200 and q.json()["available"] and not q.json()["initialized"];assert "HttpOnly" in q.headers["set-cookie"] and "Secure" in q.headers["set-cookie"] and "SameSite=Strict" in q.headers["set-cookie"]
                negative={"code":rotated,"csrf":q.json()["csrf"],"login":"wrong","display":"Wrong","password":password}
                assert h.post("/ui/setup",json=negative,headers={"Origin":"https://outside.invalid"}).status_code==403
                assert h.post("/ui/setup",json={**negative,"csrf":str(uuid.uuid4())},headers={"Origin":origin}).status_code==403
                assert h.post("/ui/setup",json=negative,headers={"Origin":origin}).status_code==403
                assert h.post("/ui/setup",json={**negative,"code":setup},headers={"Origin":origin}).status_code==403
                # Multi-human web invitation endpoint is removed in single-admin design.
                assert h.post("/ui/invitation",json=negative,headers={"Origin":origin}).status_code==404
            with sync_playwright() as play:
                browser=play.chromium.launch(executable_path=os.environ.get("OBSERVER_CHROME","/usr/bin/chromium"),args=["--no-sandbox",f"--ignore-certificate-errors-spki-list={spki_hash}"],headless=True)
                page=browser.new_page(viewport={"width":1360,"height":900});page_errors=[];page.on("pageerror",lambda e:page_errors.append(str(e)))
                # Preserve the real TLS/WSS connection. Delay only receipt-related
                # manageKeys messages inside this browser, including the fresh
                # post-commit snapshot; exercise legal HTTP-before-WS ordering.
                page.add_init_script("""(() => {
                  const descriptor=Object.getOwnPropertyDescriptor(WebSocket.prototype,"onmessage");
                  const send=WebSocket.prototype.send, keyIds=new Set(), held=[];
                  let holding=false;
                  window.holdKeyFrames=()=>{holding=true;delete document.documentElement.dataset.cpHeldKeySnapshot};
                  window.releaseKeyFrames=()=>{
                    holding=false;
                    delete document.documentElement.dataset.cpHeldKeySnapshot;
                    for(const deliver of held.splice(0))deliver();
                  };
                  WebSocket.prototype.send=function(data){
                    if(typeof data==="string"){
                      const m=JSON.parse(data);
                      if(m.op==="subscribe" && m.query?.topic==="manageKeys")keyIds.add(m.id);
                    }
                    return send.call(this,data);
                  };
                  Object.defineProperty(WebSocket.prototype,"onmessage",{
                    ...descriptor,set(handler){
                      descriptor.set.call(this,function(e){
                        const f=JSON.parse(e.data);
                        if(holding && keyIds.has(f.id)){
                          held.push(()=>handler.call(this,e));
                          // A test-only DOM marker allows Playwright's native
                          // locator wait without page-side eval under strict CSP.
                          if(f.type==="snapshot")document.documentElement.dataset.cpHeldKeySnapshot="true";
                          return;
                        }
                        handler.call(this,e);
                      });
                    }
                  });
                })()""")
                page.goto(origin);page.get_by_role("heading",name="首次初始化管理员").wait_for(timeout=15000)
                page.get_by_label("一次性初始化授权码").fill(setup)
                page.get_by_label("登录名").fill("fixtureadmin");page.get_by_label("显示名称").fill("Fixture Administrator")
                page.get_by_label("登录密码（至少 14 位）",exact=True).fill(password);page.get_by_label("重复密码").fill(password)
                with page.expect_response(lambda r:urlsplit(r.url).path=="/ui/setup" and r.request.method=="POST") as rr:page.get_by_role("button",name="确认初始化并建立管理员").click()
                assert rr.value.status==200
                admin_id=rr.value.json()["principal_id"];recovery=rr.value.json()["recovery_code"];assert len(recovery)==43
                page.get_by_test_id("recovery-code").wait_for()
                saved=page.get_by_role("button",name="我已妥善保存，前往登录")
                # A failed status refresh must not restore the consumed setup form.
                page.route("**/ui/setup",lambda route:route.abort(),times=1)
                saved.click()
                page.get_by_role("alert").wait_for()
                assert page.locator("#cp-setup-code").count()==0
                assert page.get_by_test_id("recovery-code").is_visible()
                saved.click()
                admin_token,admin_csrf=browser_login(page,"fixtureadmin",password)

                def mutation(path,click):
                    with page.expect_response(lambda r:urlsplit(r.url).path=="/ui/manage/"+path and r.request.method=="POST",timeout=20000) as result:click()
                    assert result.value.status==200,(path,result.value.status,result.value.json().get("error"),result.value.json().get("message"))
                    return result.value.json()

                # Create project via Projects view (auto-binds current admin as OWNER).
                page.get_by_role("button",name="项目",exact=True).click()
                page.get_by_role("button",name="新建项目",exact=True).first.click()
                proj_dlg=page.get_by_role("dialog",name="新建项目")
                proj_dlg.get_by_label("项目名称").fill("Fixture Project")
                proj_dlg.get_by_label("短标识（小写字母、数字、连字符）").fill("fixture-web")
                proj_dlg.get_by_label("受信 Git 仓库").select_option(repo_url)
                registered=mutation("business",lambda:proj_dlg.get_by_role("button",name="创建项目",exact=True).click());project=registered["project"]["id"]
                assert project!=old_project
                with client() as h:
                    rejected={"action":"projectCreate","input":{"idempotency_key":str(uuid.uuid4()),"slug":"untrusted","name":"Arbitrary URL","repository_url":"https://outside.invalid/other","target_ref":"refs/heads/main","owner_principal_id":admin_id,"policy":registered["policy"]["policy"]}}
                    assert h.post("/ui/manage/business",headers=web_headers(admin_token,admin_csrf,origin),json=rejected).status_code==403

                # Rename project in ProjectDetailView and verify deep-link reload.
                page.get_by_role("heading",name="Fixture Project").wait_for(timeout=15000)
                page.get_by_role("button",name="重命名",exact=True).click()
                ren_dlg=page.get_by_role("dialog",name="重命名项目")
                ren_dlg.get_by_label("新项目名称").fill("Renamed Fixture")
                mutation("business",lambda:ren_dlg.get_by_role("button",name="确认修改",exact=True).click())
                page.get_by_role("heading",name="Renamed Fixture").wait_for(timeout=15000)
                page.reload()
                page.get_by_role("heading",name="Renamed Fixture").wait_for(timeout=15000)

                # Create executor agent in Connections view and auto-join project.
                page.get_by_role("button",name="连接与权限",exact=True).click()
                page.get_by_role("button",name="新建代理",exact=True).first.click()
                ex_dlg=page.get_by_role("dialog",name="新建执行代理")
                ex_dlg.get_by_label("代理名称").fill("Fixture Agent")
                ex_dlg.get_by_label("执行引擎").fill("claude-code")
                ex_dlg.get_by_label("立即加入项目（选填）").select_option(project)
                worker=mutation("identity",lambda:ex_dlg.get_by_role("button",name="创建代理",exact=True).click())["id"]
                page.get_by_role("heading",name="Fixture Agent").wait_for(timeout=15000)

                # Verify membership in Project -> Members & Roles.
                page.get_by_role("button",name="Renamed Fixture").first.click()
                page.get_by_role("button",name="成员与角色",exact=True).click()
                page.get_by_text("Fixture Agent").wait_for(timeout=15000)

                # Create requirement via topbar New Requirement CTA.
                page.get_by_role("button",name="需求",exact=True).click()
                page.get_by_role("button",name="新建需求",exact=True).first.click()
                req_dlg=page.get_by_role("dialog",name="新建需求")
                req_dlg.get_by_label("需求标题").fill("Fixture requirement A")
                req_dlg.get_by_label("需求正文（Markdown）").fill("# Original")
                req_dlg.get_by_label("验收标准内容").first.fill("Observe actual success")
                created=mutation("business",lambda:req_dlg.get_by_role("button",name="创建需求草稿",exact=True).click());req=created["requirement"]["id"]

                # Unbound project cannot activate via API.
                with client() as h:
                    header=web_headers(admin_token,admin_csrf,origin)
                    with sqlite3.connect(db) as c:revision=str(c.execute("SELECT revision FROM requirements WHERE id=?",(req,)).fetchone()[0])
                    op={"action":"requirementActivate","input":{"idempotency_key":str(uuid.uuid4()),"project_id":project,"requirement_id":req,"expected_revision":revision,"version":"1","base_sha":sha,"plan":None,"rerun_from":None}}
                    assert h.post("/ui/manage/business",headers=header,json=op).status_code==403

                # Bind new project UUID in trusted-git registry and restart server.
                stop(server,proxy);bind_repo([project]);server,proxy=launch(db)
                page.reload()
                drawer=page.get_by_test_id("requirement-drawer")
                drawer.get_by_role("heading",name="Fixture requirement A").wait_for(timeout=20000)
                drawer.get_by_role("button",name="编辑",exact=True).click()
                edit_dlg=page.get_by_role("dialog",name="编辑需求（生成新版本）")
                edit_dlg.get_by_label("需求标题").wait_for(timeout=15000)
                edit_dlg.get_by_text("覆盖需求级仓库基线（选填）").click()
                edit_dlg.get_by_label("受信仓库").select_option(repo_url)
                edit_dlg.get_by_label("需求标题").fill("Fixture requirement B")
                edit_dlg.get_by_label("变更说明（必填）").fill("Update requirement fixture")
                mutation("business",lambda:edit_dlg.get_by_role("button",name="保存新版本",exact=True).click())
                drawer.get_by_role("heading",name="Fixture requirement B").wait_for(timeout=15000)

                # Archive -> restore in-place from drawer.
                mutation("business",lambda:drawer.get_by_role("button",name="归档",exact=True).click())
                drawer.get_by_role("button",name="恢复归档",exact=True).wait_for(timeout=15000)
                mutation("business",lambda:drawer.get_by_role("button",name="恢复归档",exact=True).click())
                drawer.get_by_role("button",name="归档",exact=True).wait_for(timeout=15000)

                # Activate requirement using auto-populated trustedHead SHA.
                drawer.get_by_role("button",name="转为可执行",exact=True).first.click()
                act_dlg=page.get_by_role("dialog",name="激活需求为可执行")
                act_dlg.get_by_text(sha[:7],exact=False).wait_for(timeout=15000)
                activated=mutation("business",lambda:act_dlg.get_by_role("button",name="确认激活",exact=True).click())
                # Run is truly ACTIVE while the unexecuted current requirement is READY.
                # The drawer now displays the authoritative head status, not the raw Run state.
                assert activated["run"]["state"]=="ACTIVE" and activated["requirement"]["derived_status"]=="READY"
                drawer.get_by_text("待执行",exact=True).first.wait_for(timeout=15000)
                drawer.get_by_role("button",name="外部结案",exact=True).wait_for(timeout=15000)
                drawer.get_by_role("button",name="关闭需求详情").click()

                # Client onboarding 3-step wizard -> /connect -> MCP SDK 42 tools.
                page.get_by_role("button",name="连接与权限",exact=True).click()
                page.get_by_role("button",name="接入新客户端",exact=True).click()
                wiz=page.get_by_role("dialog",name="接入新 MCP 客户端")
                wiz.get_by_label("执行代理").select_option(worker)
                wiz.get_by_role("button",name="下一步",exact=True).click()
                wiz.get_by_text("仅只读观察（Read-Only）").click()
                result=mutation("identity",lambda:wiz.get_by_role("button",name="生成一次性邀请链接",exact=True).click())
                invite=result["invitation_url"];raw=invite.split("#invite=")[1]
                wiz.get_by_test_id("client-invitation-url").wait_for()
                wiz.get_by_role("button",name="完成",exact=True).click()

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
                                await session.initialize(); available=await session.list_tools();assert len(available.tools)==42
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

                    # Browser key create -> grace-period rotate -> immediate rotate -> revoke -> delete.
                    # The newest client is the concurrent-registration fixture we just disabled.
                    # Wait for its authoritative WS state and target the exact original client,
                    # never a positional button while the stale card may still be present.
                    retired=page.locator(f'[data-client-id="{deferred["client_id"]}"]')
                    retired.get_by_text("已停用",exact=True).wait_for(timeout=15000)
                    assert retired.get_by_role("button",name="签发密钥",exact=True).count()==0
                    muse=page.locator(f'[data-client-id="{cid}"]')
                    muse.get_by_text("Muse Fixture",exact=True).wait_for(timeout=15000)
                    muse.get_by_role("button",name="签发密钥",exact=True).click()
                    km=page.get_by_role("dialog",name="为「Muse Fixture」签发新密钥",exact=True)
                    km.get_by_label("新密钥标签").fill("Spare Fixture")
                    extra=mutation("identity",lambda:km.get_by_role("button",name="签发密钥",exact=True).click())
                    assert extra["client_id"]==cid and auth(extra["access_key"])==200
                    page.get_by_role("dialog",name=re.compile("已签发新 Access Key")).get_by_role("button",name="我已保存").click()

                    # Rotate with 1h grace period: both old and new keys remain valid during grace!
                    row=page.locator(f'tr[data-key-id="{extra["id"]}"]')
                    row.get_by_role("button",name="轮换",exact=True).click()
                    rm=page.get_by_role("dialog",name=re.compile("轮换密钥"))
                    rm.get_by_role("button",name="保留 1 小时",exact=True).click()
                    grace_rot=mutation("identity",lambda:rm.get_by_role("button",name="确认轮换",exact=True).click())
                    assert auth(extra["access_key"])==200 and auth(grace_rot["access_key"])==200
                    page.get_by_role("dialog",name=re.compile("密钥已轮换")).get_by_role("button",name="我已保存").click()
                    row.get_by_text("宽限中",exact=True).wait_for(timeout=15000)

                    # Rotate immediately (grace = 0): old key invalidated immediately.
                    live=page.locator(f'tr[data-key-id="{grace_rot["id"]}"]')
                    live.get_by_role("button",name="轮换",exact=True).click()
                    rm2=page.get_by_role("dialog",name=re.compile("轮换密钥"))
                    rm2.get_by_role("button",name="立即失效",exact=True).click()
                    page.evaluate("() => window.holdKeyFrames()")
                    rot=mutation("identity",lambda:rm2.get_by_role("button",name="确认轮换",exact=True).click())
                    assert auth(grace_rot["access_key"])==401 and auth(rot["access_key"])==200 and auth(ck)==200
                    page.get_by_role("dialog",name=re.compile("密钥已轮换")).get_by_role("button",name="我已保存").click()
                    page.locator('html[data-cp-held-key-snapshot="true"]').wait_for(state="attached",timeout=15000)
                    # Even if the user dismisses the one-time receipt before the
                    # WS snapshot arrives, no committed-away capability remains actionable.
                    sync=page.get_by_test_id("key-sync")
                    sync.wait_for(state="visible",timeout=15000)
                    assert not live.get_by_role("button",name="废弃",exact=True).is_visible()
                    assert not live.get_by_role("button",name="轮换",exact=True).is_visible()
                    page.evaluate("() => window.releaseKeyFrames()")
                    live.get_by_text("已废弃",exact=True).wait_for(timeout=15000)
                    sync.wait_for(state="hidden",timeout=15000)
                    assert not live.get_by_role("button",name="废弃",exact=True).is_visible()
                    assert not live.get_by_role("button",name="轮换",exact=True).is_visible()

                    # Revoke then delete rotated key.
                    rot_row=page.locator(f'tr[data-key-id="{rot["id"]}"]')
                    rot_row.get_by_text("有效",exact=True).wait_for(timeout=15000)
                    rot_row.get_by_role("button",name="废弃",exact=True).click()
                    mutation("identity",lambda:page.get_by_role("dialog",name=re.compile("废弃密钥")).get_by_role("button",name="立即废弃",exact=True).click())
                    assert auth(rot["access_key"])==401
                    rot_row.get_by_text("已废弃",exact=True).wait_for(timeout=15000)
                    assert not rot_row.get_by_role("button",name="废弃",exact=True).is_visible()
                    rot_row.get_by_role("button",name="删除",exact=True).click()
                    mutation("identity",lambda:page.get_by_role("dialog",name=re.compile("删除密钥记录")).get_by_role("button",name="确认删除",exact=True).click())
                    sync.wait_for(state="hidden",timeout=15000)
                    rot_row.wait_for(state="detached",timeout=15000)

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
                raw_dump="\n".join(con.iterdump());assert all(x not in raw_dump for x in [ck,raw,receipt,extra["access_key"],grace_rot["access_key"],rot["access_key"],fresh.json()["access_key"]])
                assert con.execute("pragma integrity_check").fetchone()==("ok",) and not con.execute("pragma foreign_key_check").fetchall()
                assert con.execute("SELECT COUNT(*) FROM projects").fetchone()[0]==1
            assert page_errors==[],page_errors
            print("PASS Chromium single-admin setup / project / deep-link / agent / requirement / auto-HEAD activate / 3-step onboarding / MCP 42 tools / grace+immediate rotation / revoke / delete / restart / digest-only DB",flush=True)
        finally:stop(server,proxy)
if __name__=="__main__":
    import sys
    main(sys.argv[1])
