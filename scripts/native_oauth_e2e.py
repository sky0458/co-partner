from web_admin_e2e import web_login,browser_login
#!/usr/bin/env python3
"""Full disposable native OAuth qualification through the actual CLI, TLS, MCP & Chromium.
No production credentials, services, direct database privileges, or auto-authenticated people.
"""
import argparse, asyncio, base64, hashlib, json, os, re, secrets, socket, sqlite3, ssl, subprocess, tempfile, time, uuid
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from urllib.parse import parse_qs, urlsplit
import httpx, pexpect, jwt
from cryptography.hazmat.primitives.asymmetric import rsa
from playwright.sync_api import sync_playwright
from mcp_http_smoke import b64int
from mcp_stdio_smoke import ADMIN, OWNER, STRANGER, Client, policy, key
from loopback_tls_bridge import start as tls_start

MCP_SCOPE="co-partner:mcp"
ADMIN_SCOPE=MCP_SCOPE+" co-partner:admin"
LEGACY_ISS="https://legacy-issuer.example.invalid"
LEGACY_RESOURCE="https://legacy-resource.example.invalid/mcp"

def port():
    with socket.socket() as s:
        s.bind(("127.0.0.1",0))
        return s.getsockname()[1]

def main():
    parser=argparse.ArgumentParser();parser.add_argument("binary");parser.add_argument("--credentials",action="store_true");args=parser.parse_args()
    binary=str(Path(args.binary).resolve())
    assets=str(Path(__file__).resolve().parents[1]/"frontend-svelte/build")
    with tempfile.TemporaryDirectory(prefix="cp-native-oauth-") as tmp:
        root=Path(tmp)
        db=str(root/"private.sqlite")
        apiport=port()
        origin=f"https://127.0.0.1:{apiport}"
        resource=origin+"/mcp"
        env={**os.environ,"CO_PARTNER_LOCAL_OPERATOR":"1"}
        native={**env,"CO_PARTNER_NATIVE_OAUTH_ORIGIN":origin}
        old_key=rsa.generate_private_key(public_exponent=65537,key_size=2048)
        pub=old_key.public_key().public_numbers()
        jwks=root/"legacy.jwks"
        jwks.write_text(json.dumps({"keys":[{"kid":"legacy","kty":"RSA","alg":"RS256","use":"sig","n":b64int(pub.n),"e":b64int(pub.e)}]}));jwks.chmod(0o600)
        for ident,name in [(ADMIN,"global-admin"),(OWNER,"legacy-actual-owner"),(STRANGER,"legacy-stranger")]:
            subprocess.run([binary,"provision-human",db,ident,LEGACY_ISS,name,name],env=env,check=True,capture_output=True)
        with Client(binary,db,ADMIN,admin=True) as c:
            result=c.tool("co_partner_project_register",{"idempotency_key":key(6001),"slug":"native-fixture","name":"Real project owner","repository_url":"https://example.invalid/test","target_ref":"refs/heads/main","owner_principal_id":OWNER,"policy":policy()})
            assert result["ok"],result
            project=result["result"]["project"]["id"]
        pw="fixture-"+secrets.token_urlsafe(22)
        pw_admin="admin-"+secrets.token_urlsafe(22)
        def tty(cmd, args, confirmation=None,password=None,expect_success=True,proof=None,checkpoint=None):
            p=pexpect.spawn(binary,[cmd,db,*args],env=native,encoding="utf-8",timeout=45)
            try:
                if confirmation:
                    p.expect_exact("Type exactly "+confirmation+" to confirm the inspected local action.")
                    p.sendline(confirmation)
                if checkpoint:
                    p.expect_exact("Latest independently verified credential checkpoint: ");p.sendline(checkpoint)
                if proof:
                    p.expect_exact(proof[0]);p.sendline(proof[1])
                if password:
                    p.expect_exact("New account password (minimum 14 characters): ")
                    p.sendline(password)
                    p.expect_exact("Repeat new account password: ")
                    p.sendline(password)
                p.expect(pexpect.EOF)
                out=p.before
                p.close()
                assert (p.exitstatus==0)==expect_success,(cmd,p.exitstatus)
                assert password is None or password not in out
                assert proof is None or proof[1] not in out
                return out
            finally:
                if p.isalive():p.terminate(force=True)
        blocked=subprocess.run([binary,"oauth-init",db],env=native,input=b"INITIALIZE NATIVE OAUTH\n",capture_output=True)
        assert blocked.returncode!=0
        tty("oauth-init",[],"INITIALIZE NATIVE OAUTH")
        tty("oauth-init",[],"INITIALIZE NATIVE OAUTH",expect_success=False)
        admin_out=tty("oauth-enroll-admin",["realadmin","Fixture administrator"],"ENROLL realadmin",pw_admin)
        aid=re.search(r"Principal UUID: ([0-9a-f-]{36})",admin_out).group(1)
        tty("oauth-enroll-admin",["notadmin","Duplicate administrator"],"ENROLL notadmin",pw_admin,expect_success=False)
        tty("oauth-recover-owner",[STRANGER,"stranger"],expect_success=False)
        owner_out=tty("oauth-recover-owner",[OWNER,"realowner"],f"BIND OWNER {OWNER} AS realowner",pw)
        tty("oauth-recover-owner",[OWNER,"duplicate"],expect_success=False)
        tty("oauth-register-human-console",["owner-console","http://127.0.0.1:17170/callback",OWNER],"REGISTER HUMAN CONSOLE owner-console")
        tty("oauth-register-human-console",["admin-console","http://127.0.0.1:17171/callback",aid],"REGISTER HUMAN CONSOLE admin-console")
        ids=[str(uuid.uuid4()) for _ in range(3)]
        for i, name in zip(ids,["muse-fixture","dot-fixture","service-fixture"]):
            subprocess.run([binary,"provision-executor",db,i,origin,name,name],env=native,check=True,capture_output=True)
        for i,cid in zip(ids[:2],["synthetic-muse","synthetic-dot"]):
            tty("oauth-register-public",[cid,"http://127.0.0.1:18180/callback",OWNER,i],f"REGISTER {cid}")
        machine=tty("oauth-register-service",["synthetic-service",ids[2]],"REGISTER synthetic-service")
        secret=re.search(r"shown once on this local terminal; store securely\): ([\w-]{43})",machine).group(1)
        cert=root/"ca.pem"; certkey=root/"private.pem"
        subprocess.run(["openssl","req","-x509","-newkey","rsa:2048","-nodes","-days","1","-subj","/CN=127.0.0.1","-addext","subjectAltName=IP:127.0.0.1","-keyout",str(certkey),"-out",str(cert)],check=True,capture_output=True)
        pubkey=subprocess.check_output(["openssl","x509","-in",str(cert),"-pubkey","-noout"])
        spki=subprocess.check_output(["openssl","pkey","-pubin","-outform","DER"],input=pubkey)
        spki_hash=base64.b64encode(hashlib.sha256(spki).digest()).decode()
        tls=ssl.create_default_context(cafile=str(cert))
        server_env={**native,"CO_PARTNER_HTTP_ENABLED":"1","CO_PARTNER_HTTP_BIND":"127.0.0.1:0","CO_PARTNER_OAUTH_ISSUER":LEGACY_ISS,"CO_PARTNER_OAUTH_RESOURCE":LEGACY_RESOURCE,"CO_PARTNER_OAUTH_JWKS_FILE":str(jwks),"CO_PARTNER_OAUTH_ADMIN_SUBJECTS":"global-admin","CO_PARTNER_WORKBENCH_ASSETS":assets}
        def launch():
            start=time.monotonic()
            proc=subprocess.Popen([binary,"serve-http",db],env=server_env,stderr=subprocess.PIPE,stdout=subprocess.DEVNULL,text=True)
            line=proc.stderr.readline()
            m=re.search(r"listening at 127\.0\.0\.1:(\d+)",line)
            assert m,"native server failed"
            proxy=tls_start(int(m.group(1)),apiport,cert,certkey)
            return proc,proxy,round((time.monotonic()-start)*1000,2)
        server,proxy,cold=launch()
        h=httpx.Client(base_url=origin,verify=tls,trust_env=False,timeout=10,limits=httpx.Limits(max_keepalive_connections=0,max_connections=32))
        timings=[];login_timings=[]
        def request(method,path,**kw):
            before=time.monotonic()
            r=h.request(method,path,**kw)
            if path=="/oauth/token" and r.status_code==200: timings.append(round((time.monotonic()-before)*1000,2))
            return r
        def grant(cid,login,password,scope=MCP_SCOPE,redirect="http://127.0.0.1:18181/callback",check_bad=False,code_only=False,deny=False):
            verifier=secrets.token_urlsafe(32);state=secrets.token_urlsafe(32)
            challenge=base64.urlsafe_b64encode(hashlib.sha256(verifier.encode()).digest()).decode().rstrip("=")
            data={"client_id":cid,"redirect_uri":redirect,"response_type":"code","resource":resource,"scope":scope,"state":state,"code_challenge":challenge,"code_challenge_method":"S256"}
            if check_bad:
                assert h.get("/oauth/authorize",params={**data,"redirect_uri":"https://unregistered.example.invalid/callback"}).status_code==400
                assert h.get("/oauth/authorize",params={**data,"resource":origin+"/other"}).status_code==400
                assert h.get("/oauth/authorize",params={**data,"client_id":"unknown"}).status_code==401
                assert h.get("/oauth/authorize",params={**data,"code_challenge_method":"plain"}).status_code==400
            r=h.get("/oauth/authorize",params=data)
            assert r.status_code==200,(cid,r.status_code)
            csrf=re.search(r'name="csrf" value="([^"]+)"',r.text).group(1)
            assert "HttpOnly" in r.headers["set-cookie"] and "Secure" in r.headers["set-cookie"] and "SameSite=Lax" in r.headers["set-cookie"]
            if check_bad:
                wrong=h.post("/oauth/authorize",data={"csrf":csrf,"login":login,"password":password,"decision":"approve"},headers={"Origin":"https://cross-site.invalid"})
                assert wrong.status_code==404
                wrong=h.post("/oauth/authorize",data={"csrf":"wrong","login":login,"password":password,"decision":"approve"},headers={"Origin":origin})
                assert wrong.status_code==400
                fresh=h.get("/oauth/authorize",params=data);assert fresh.status_code==200
                csrf=re.search(r'name="csrf" value="([^"]+)"',fresh.text).group(1)
            started=time.monotonic()
            r=h.post("/oauth/authorize",data={"csrf":csrf,"login":login,"password":password,"decision":"approve"},headers={"Origin":origin})
            login_timings.append(round((time.monotonic()-started)*1000,2))
            if deny:
                assert r.status_code==403,(cid,r.status_code);return None,None
            assert r.status_code==303,(cid,r.status_code)
            params=parse_qs(urlsplit(r.headers["location"]).query)
            assert params["state"]==[state] and params["iss"]==[origin] and len(params["code"])==1
            payload={"grant_type":"authorization_code","client_id":cid,"redirect_uri":redirect,"code":params["code"][0],"code_verifier":verifier,"resource":resource}
            if code_only:return None,payload
            if check_bad:
                assert h.post("/oauth/token",data={**payload,"code_verifier":secrets.token_urlsafe(32)}).status_code==400
                assert h.post("/oauth/token",data={**payload,"resource":origin+"/other"}).status_code==400
                assert h.post("/oauth/token",data={**payload,"client_id":"synthetic-dot"}).status_code==400
            t=request("POST","/oauth/token",data=payload)
            assert t.status_code==200,(cid,t.status_code,t.text if t.status_code!=200 else "")
            body=t.json();assert body["token_type"]=="Bearer" and 0<body["expires_in"]<=300 and "refresh_token" in body and "no-store" in t.headers["cache-control"]
            return body,payload
        def rpc(token,method="tools/list",params=None,host=None):
            headers={"Accept":"application/json, text/event-stream","MCP-Protocol-Version":"2025-11-25"}
            if token:headers["Authorization"]="Bearer "+token
            if host:headers["Host"]=host
            body={"jsonrpc":"2.0","id":1,"method":method}
            if params is not None:body["params"]=params
            return h.post("/mcp",json=body,headers=headers)
        def tool(token,name,args):
            r=rpc(token,"tools/call",{"name":name,"arguments":args})
            assert r.status_code==200,(name,r.status_code)
            return r.json()["result"]["structuredContent"]
        def old_token():
            now=int(time.time())
            return jwt.encode({"iss":LEGACY_ISS,"aud":LEGACY_RESOURCE,"sub":"legacy-actual-owner","iat":now,"exp":now+300,"scope":MCP_SCOPE},old_key,algorithm="RS256",headers={"kid":"legacy","typ":"at+jwt"})
        def rotate(cid,t):
            return request("POST","/oauth/token",data={"grant_type":"refresh_token","client_id":cid,"refresh_token":t["refresh_token"],"resource":resource})
        if args.credentials:
            try:
                def recovery_code(txt):
                    return re.search(r"Recovery credential \(shown once on this private terminal; save separately\): ([\w-]{43})",txt).group(1)
                def current_checkpoint(txt):
                    return re.search(r"Credential checkpoint \(non-secret, retain in independently current audit\): ([0-9a-f-]{36})",txt).group(1)
                owner_code=recovery_code(owner_out);owner_checkpoint=current_checkpoint(owner_out);admin_code=recovery_code(admin_out)
                before=root/"old-account.sqlite";before.touch(mode=0o600)
                with sqlite3.connect(db) as source,sqlite3.connect(before) as destination:source.backup(destination)
                owner,_=grant("owner-console","realowner",pw,redirect="http://127.0.0.1:17172/callback")
                admin,_=grant("admin-console","realadmin",pw_admin,scope=ADMIN_SCOPE,redirect="http://127.0.0.1:17173/callback")
                agent,_=grant("synthetic-muse","realowner",pw)
                _,unconsumed=grant("synthetic-dot","realowner",pw,code_only=True)
                machine=request("POST","/oauth/token",data={"grant_type":"client_credentials","resource":resource},auth=("synthetic-service",secret)).json()
                assert h.post("/ui/account/password",headers={"Authorization":"Bearer "+owner["access_token"],"Origin":origin},json={"current_password":pw,"new_password":"wrong fixture path"}).status_code==403
                with httpx.Client(base_url=origin,verify=tls,trust_env=False,timeout=15) as web:
                    headers=web_login(web,"realowner",pw,origin)
                wrong=h.post("/ui/account/password",headers=headers,json={"current_password":"not-the-real-password","new_password":"fixture-new-password-long"})
                assert wrong.status_code==403
                cross=h.post("/ui/account/password",headers=headers,json={"current_password":pw,"new_password":"fixture-new-password-long","login":"realadmin"})
                assert cross.status_code in (400,422)
                assert rpc(owner["access_token"]).status_code==200
                after_web="browser-"+secrets.token_urlsafe(24)
                with sync_playwright() as play:
                    browser=play.chromium.launch(executable_path=os.environ.get("OBSERVER_CHROME","/usr/bin/chromium"),args=["--no-sandbox",f"--ignore-certificate-errors-spki-list={spki_hash}"],headless=True)
                    page=browser.new_page(viewport={"width":1280,"height":900})
                    page.goto(origin);browser_login(page,"realowner",pw)
                    page.get_by_role("button",name="修改密码",exact=True).wait_for(timeout=15000)
                    other=browser.new_page(viewport={"width":1280,"height":900})
                    closed=[]
                    other.on("websocket",lambda ws:ws.on("close",lambda _:closed.append(True)))
                    other.goto(origin);browser_login(other,"realowner",pw)
                    other.get_by_role("button",name="项目",exact=True).first.click()
                    other.get_by_text("Real project owner",exact=False).first.wait_for(timeout=15000)
                    page.get_by_role("button",name="修改密码",exact=True).click(timeout=15000)
                    page.get_by_label("当前口令",exact=True).fill(pw);page.get_by_label("新口令",exact=True).fill(after_web);page.get_by_label("重复新口令",exact=True).fill(after_web)
                    with page.expect_response(lambda r:urlsplit(r.url).path=="/ui/account/password") as response:
                        page.get_by_role("button",name="确认修改并退出").click()
                    assert response.value.status==204
                    page.get_by_role("button",name="登录",exact=True).wait_for(timeout=10000)
                    other.get_by_role("button",name="登录",exact=True).wait_for(timeout=15000)
                    assert closed, "other active native WSS was not closed after password rotation"
                    browser.close()
                # All sessions tied to this HUMAN, even a different agent client it authorized, are invalid.
                for t in (owner,agent):assert rpc(t["access_token"]).status_code==401
                assert rotate("owner-console",owner).status_code==400
                assert h.post("/oauth/token",data=unconsumed).status_code==400
                assert rpc(admin["access_token"]).status_code==200 and rpc(machine["access_token"]).status_code==200
                assert rpc(old_token(),host="legacy-resource.example.invalid").status_code==200
                changed,_=grant("owner-console","realowner",after_web,redirect="http://127.0.0.1:17172/callback")
                tty_pw="local-"+secrets.token_urlsafe(24)
                changed_tty=tty("oauth-change-password",["realowner"],"CHANGE PASSWORD realowner",tty_pw,proof=("Current account password: ",after_web))
                code2=recovery_code(changed_tty);assert code2!=owner_code
                assert rpc(changed["access_token"]).status_code==401
                rec_pw="recovered-"+secrets.token_urlsafe(24)
                # Old one-time recovery and another person's recovery must both be rejected.
                tty("oauth-recover-login",["realowner"],f"RECOVER LOGIN realowner FOR {OWNER}",rec_pw,expect_success=False,proof=("Current one-time recovery credential: ",owner_code))
                tty("oauth-disable-login",["realowner"],"DISABLE LOGIN realowner")
                tty("oauth-recover-login",["realowner"],f"RECOVER LOGIN realowner FOR {OWNER}",rec_pw,expect_success=False,proof=("Current one-time recovery credential: ",admin_code))
                recovered=tty("oauth-recover-login",["realowner"],f"RECOVER LOGIN realowner FOR {OWNER}",rec_pw,proof=("Current one-time recovery credential: ",code2))
                assert recovery_code(recovered)!=code2
                latest_checkpoint=current_checkpoint(recovered);assert latest_checkpoint!=owner_checkpoint
                tty("oauth-recover-login",["realowner"],f"RECOVER LOGIN realowner FOR {OWNER}",rec_pw,expect_success=False,proof=("Current one-time recovery credential: ",code2))
                final_owner,_=grant("owner-console","realowner",rec_pw,redirect="http://127.0.0.1:17172/callback")
                assert tool(final_owner["access_token"],"co_partner_project_get",{"project_id":project})["ok"]
                # Web login and OAuth now share the actual per-account rate budget.
                # Let the genuine persisted 60-second window elapse; never reset the DB
                # counters or weaken production limits to manufacture a passing test.
                time.sleep(61)
                grant("owner-console","realowner",pw,redirect="http://127.0.0.1:17172/callback",deny=True)
                assert rpc(admin["access_token"]).status_code==200
                tty("oauth-disable-login",["realadmin"],"DISABLE LOGIN realadmin")
                assert rpc(admin["access_token"]).status_code==401
                new_admin="admin-rec-"+secrets.token_urlsafe(24)
                recovered_admin=tty("oauth-recover-login",["realadmin"],f"RECOVER LOGIN realadmin FOR {aid}",new_admin,proof=("Current one-time recovery credential: ",admin_code))
                assert recovery_code(recovered_admin)!=admin_code
                final_admin,_=grant("admin-console","realadmin",new_admin,scope=ADMIN_SCOPE,redirect="http://127.0.0.1:17173/callback")
                assert rpc(final_admin["access_token"]).status_code==200
                assert rpc(final_owner["access_token"]).status_code==200 and rpc(machine["access_token"]).status_code==200
                newcomer=tty("oauth-enroll-human",["nonowner","Non owner"],"ENROLL nonowner","fixture-new-human-password")
                nonid=re.search(r"Principal UUID: ([0-9a-f-]{36})",newcomer).group(1)
                tty("oauth-recover-login",["nonowner"],expect_success=False)
                with sqlite3.connect(db) as c:
                    assert c.execute("SELECT id,issuer,subject FROM principals WHERE id=?",(OWNER,)).fetchone()==(OWNER,LEGACY_ISS,"legacy-actual-owner")
                    assert c.execute("SELECT role FROM project_members WHERE principal_id=? AND project_id=? AND revoked_at_ms IS NULL",(OWNER,project)).fetchone()==("OWNER",)
                    assert c.execute("SELECT enabled,is_admin FROM oauth_accounts WHERE principal_id=?",(OWNER,)).fetchone()==(1,0)
                    assert c.execute("SELECT enabled,is_admin FROM oauth_accounts WHERE principal_id=?",(aid,)).fetchone()==(1,1)
                    assert c.execute("SELECT count(*) FROM oauth_admin_events WHERE event_name='ACCOUNT_RECOVERY'").fetchone()==(2,)
                    assert c.execute("SELECT count(*) FROM oauth_admin_events WHERE event_name='PASSWORD_CHANGE'").fetchone()==(1,)
                    assert c.execute("SELECT count(*) FROM oauth_admin_events WHERE event_name='PASSWORD_AND_RECOVERY_ROTATE'").fetchone()==(1,)
                    assert all(len(x[0])==64 for x in c.execute("SELECT recovery_digest FROM oauth_accounts"))
                # A genuine old consistent backup must not allow its superseded credential to
                # be reactivated against the separately retained latest checkpoint.
                db=str(before)
                tty("oauth-invalidate-grants",[],"INVALIDATE ALL NATIVE GRANTS AND LOGINS")
                tty("oauth-account-checkpoint",["realowner"],expect_success=False)
                tty("oauth-recover-login",["realowner"],f"RECOVER LOGIN realowner FOR {OWNER}","fixture-must-not-write-new-password",expect_success=False,proof=("Current one-time recovery credential: ",owner_code),checkpoint=latest_checkpoint)
                with sqlite3.connect(db) as stale:
                    assert stale.execute("SELECT enabled,restore_locked FROM oauth_accounts WHERE principal_id=?",(OWNER,)).fetchone()==(0,1)
                print("PASS: actual authenticated browser password change, TTY normal rotation, disabled existing owner and admin recovery, wrong/cross-account/reused proofs rejected, non-owner refused, unchanged identity/roles/legacy and independent grants, active access+refresh+unconsumed codes and another live WSS revoked; historical backup locked and latest independent checkpoint rejects superseded recovery proof",flush=True)
                return
            finally:
                h.close();proxy.shutdown();proxy.server_close();server.terminate();server.wait(timeout=10)
        try:
            metadata=h.get("/.well-known/oauth-authorization-server").json()
            assert metadata["issuer"]==origin and metadata["code_challenge_methods_supported"]==["S256"] and "oidc" not in metadata
            assert h.get("/.well-known/oauth-protected-resource/mcp").json()["resource"]==resource
            assert rpc(None).status_code==401
            pre=rpc(old_token(),host="legacy-resource.example.invalid");assert pre.status_code==200 and len(pre.json()["result"]["tools"])==41
            assert rpc(old_token()).status_code==401
            assert h.post("/oauth/token",data={"grant_type":"password","client_id":"co-partner-workbench","resource":resource}).status_code==400
            owner,_=grant("owner-console","realowner",pw,redirect="http://127.0.0.1:17172/callback")
            admin,_=grant("admin-console","realadmin",pw_admin,scope=ADMIN_SCOPE,redirect="http://127.0.0.1:17173/callback")
            a=admin["access_token"];o=owner["access_token"]
            assert tool(o,"co_partner_project_get",{"project_id":project})["ok"]
            assert not tool(a,"co_partner_project_get",{"project_id":project})["ok"]
            fresh_project={"idempotency_key":key(6060),"slug":"separate-project","name":"Separate admin-created project","repository_url":"https://example.invalid/separate","target_ref":"refs/heads/main","owner_principal_id":OWNER,"policy":policy()}
            assert tool(a,"co_partner_project_register",fresh_project)["ok"]
            narrow=request("POST","/oauth/token",data={"grant_type":"refresh_token","client_id":"admin-console","refresh_token":admin["refresh_token"],"resource":resource,"scope":MCP_SCOPE})
            assert narrow.status_code==200 and narrow.json()["scope"]==MCP_SCOPE
            assert not tool(narrow.json()["access_token"],"co_partner_project_register",{**fresh_project,"slug":"denied-admin","idempotency_key":key(6061)})["ok"]
            rev=tool(o,"co_partner_project_get",{"project_id":project})["result"]["project"]["revision"]
            for n,actor in enumerate(ids):
                r=tool(o,"co_partner_project_member_set",{"project_id":project,"principal_id":actor,"roles":["READER"],"enabled":True,"reason":"Explicit fixture owner grants read-only agent role","idempotency_key":key(6010+n),"expected_revision":rev})
                assert r["ok"],r
                rev=str(int(rev)+1)
            m,m_code=grant("synthetic-muse","realowner",pw,check_bad=True)
            d,_=grant("synthetic-dot","realowner",pw)
            assert tool(m["access_token"],"co_partner_project_get",{"project_id":project})["ok"]
            def parallel_read(i):
                start=time.monotonic()
                r=rpc(m["access_token"] if i%2==0 else d["access_token"])
                return r.status_code,round((time.monotonic()-start)*1000,2)
            with ThreadPoolExecutor(max_workers=16) as ex:
                native_reads=list(ex.map(parallel_read,range(16)))
            assert all(status==200 for status,_ in native_reads),native_reads
            print("Native read concurrent 16 (TLS round trip ms):",sorted(t for _,t in native_reads),flush=True)
            # Separate the temporary TLS bridge queue/handshake from the actual local HTTP server.
            with httpx.Client(base_url=f"http://127.0.0.1:{proxy.backend}",trust_env=False,timeout=10,limits=httpx.Limits(max_connections=16,max_keepalive_connections=16)) as local:
                def loop_read(i):
                    start=time.monotonic()
                    actor=m["access_token"] if i%2==0 else d["access_token"]
                    reply=local.post("/mcp",json={"jsonrpc":"2.0","id":10+i,"method":"tools/list"},headers={"Host":f"127.0.0.1:{apiport}","Authorization":"Bearer "+actor,"Accept":"application/json, text/event-stream","MCP-Protocol-Version":"2025-11-25"})
                    return reply.status_code,round((time.monotonic()-start)*1000,2)
                with ThreadPoolExecutor(max_workers=16) as ex:
                    samples=list(ex.map(loop_read,range(16)))
                assert all(status==200 for status,_ in samples),samples
                print("Native local server concurrent 16 (private loopback HTTP ms):",sorted(t for _,t in samples),flush=True)
            assert rpc(m["access_token"],host="legacy-resource.example.invalid").status_code==401
            # Simultaneous refresh reuse must detect replay atomically and revoke the family,
            # without revoking the independent Dot client.
            with ThreadPoolExecutor(max_workers=2) as ex:
                r=list(ex.map(lambda _:rotate("synthetic-muse",m),range(2)))
            assert sorted(x.status_code for x in r)==[200,400]
            winner=next(x.json() for x in r if x.status_code==200)
            assert rpc(winner["access_token"]).status_code==401
            assert rpc(d["access_token"]).status_code==200
            dr=rotate("synthetic-dot",d);assert dr.status_code==200
            d2=dr.json();assert d2["refresh_token"]!=d["refresh_token"] and rpc(d["access_token"]).status_code==401
            assert h.post("/oauth/revoke",data={"client_id":"synthetic-muse","token":d2["refresh_token"]}).status_code==200
            assert rpc(d2["access_token"]).status_code==200
            # Actual consistent backup from before revocation, not fake timestamp edits.
            backup=root/"before-revoke.sqlite";backup.touch(mode=0o600)
            with sqlite3.connect(db) as source,sqlite3.connect(backup) as destination:source.backup(destination)
            # An already-connected slow upload must not start a new private read after revoke.
            with tls.wrap_socket(socket.create_connection(("127.0.0.1",apiport),timeout=5),server_hostname="127.0.0.1") as slow:
                data=json.dumps({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"co_partner_project_get","arguments":{"project_id":project}}}).encode()
                headers=(f"POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{apiport}\r\nAuthorization: Bearer {d2['access_token']}\r\nAccept: application/json, text/event-stream\r\nMCP-Protocol-Version: 2025-11-25\r\nContent-Type: application/json\r\nContent-Length: {len(data)}\r\nConnection: close\r\n\r\n").encode()
                slow.sendall(headers+data[:1]);time.sleep(.25)
                assert h.post("/oauth/revoke",data={"client_id":"synthetic-dot","token":d2["refresh_token"]}).status_code==200
                slow.sendall(data[1:])
                answered=b""
                try:
                    while len(answered)<65536:
                        chunk=slow.recv(8192)
                        if not chunk:break
                        answered+=chunk
                except (ssl.SSLEOFError,ConnectionResetError,TimeoutError):pass
                assert b"no longer current" in answered or b"401" in answered, "late body received unauthorized response"
                assert b"Real project owner" not in answered
            assert rpc(d2["access_token"]).status_code==401
            assert h.post("/oauth/revoke",data={"client_id":"synthetic-dot","token":"unknown"}).status_code==200
            # Actual service credentials remain machine credentials, with no refresh or human privileges.
            srv=request("POST","/oauth/token",data={"grant_type":"client_credentials","resource":resource,"scope":MCP_SCOPE},auth=("synthetic-service",secret))
            assert srv.status_code==200
            svc=srv.json();assert "refresh_token" not in svc
            assert tool(svc["access_token"],"co_partner_project_get",{"project_id":project})["ok"]
            assert h.post("/oauth/token",data={"grant_type":"client_credentials","resource":resource,"scope":ADMIN_SCOPE},auth=("synthetic-service",secret)).status_code==400
            tty("oauth-disable-client",["synthetic-service"],"DISABLE CLIENT synthetic-service")
            assert rpc(svc["access_token"]).status_code==401
            # Authorization-code replay after otherwise valid exchange must also revoke its family.
            m2,code2=grant("synthetic-muse","realowner",pw)
            assert h.post("/oauth/token",data=code2).status_code==400
            assert rpc(m2["access_token"]).status_code==401
            print("PASS: actual TTY bootstrap/recovery, protocol discovery, distinct native actors, original RSA compatibility, PKCE/CSRF/resource negatives, replay race and client-isolated revoke",flush=True)
            with sync_playwright() as play:
                browser=play.chromium.launch(executable_path=os.environ.get("OBSERVER_CHROME","/usr/bin/chromium"),args=["--no-sandbox",f"--ignore-certificate-errors-spki-list={spki_hash}"],headless=True)
                page=browser.new_page(viewport={"width":1280,"height":900})
                visible_responses=[]
                page.on("response",lambda r:visible_responses.append((urlsplit(r.url).path,r.status)) if urlsplit(r.url).path.startswith(("/oauth","/ui/","/.well-known")) else None)
                page.goto(origin)
                # Browser independently uses the Web JWT flow; the real standard OAuth
                # authorization-code + PKCE is independently verified above and by SDK below.
                browser_login(page,"realowner",pw)
                try:
                    page.get_by_role("button",name="退出",exact=True).wait_for(timeout=12000)
                    page.get_by_role("button",name="项目",exact=True).first.click()
                    page.get_by_text("Real project owner",exact=False).first.wait_for(timeout=15000)
                    page.get_by_role("button",name="退出",exact=True).click()
                    page.get_by_role("button",name="登录",exact=True).wait_for(timeout=10000)
                except Exception:
                    print("Browser endpoint status only:",visible_responses,flush=True)
                    print("Browser UI state:",page.locator("body").inner_text()[:1000],flush=True)
                    raise
                print("PASS: real Chromium Web JWT login, native WSS project visibility and logout; actual OAuth PKCE independently verified",flush=True)
                browser.close()
            # Official SDK discovery/authentication with a preregistered fixture client.
            from mcp import ClientSession
            from mcp.client.auth import OAuthClientProvider
            from mcp.client.streamable_http import streamable_http_client
            from mcp.shared.auth import OAuthClientMetadata, OAuthClientInformationFull
            import sys
            sys.path.insert(0,str(Path(__file__).resolve().parents[1]/"ops/oauth"))
            from local_owner_console import MemoryStorage
            async def sdk_probe():
                uri="http://127.0.0.1:18184/callback"
                md=OAuthClientMetadata(redirect_uris=[uri],token_endpoint_auth_method="none",scope=MCP_SCOPE)
                store=MemoryStorage(OAuthClientInformationFull(client_id="synthetic-muse",**md.model_dump()))
                captured=None
                async def open_authorization(url):
                    nonlocal captured
                    assert url.startswith(origin+"/oauth/authorize?")
                    async with httpx.AsyncClient(verify=tls,trust_env=False,timeout=20) as browser:
                        form=await browser.get(url);assert form.status_code==200
                        csrf=re.search(r'name="csrf" value="([^"]+)"',form.text).group(1)
                        answer=await browser.post(origin+"/oauth/authorize",data={"csrf":csrf,"login":"realowner","password":pw,"decision":"approve"},headers={"Origin":origin})
                        assert answer.status_code==303
                        v=parse_qs(urlsplit(answer.headers["location"]).query)
                        assert v["iss"]==[origin]
                        captured=(v["code"][0],v["state"][0])
                async def callback():
                    return captured
                auth=OAuthClientProvider(resource,md,store,open_authorization,callback)
                async with httpx.AsyncClient(auth=auth,verify=tls,trust_env=False,timeout=20,limits=httpx.Limits(max_keepalive_connections=0,max_connections=8)) as transport:
                    async with streamable_http_client(resource,http_client=transport) as (read,write,_):
                        async with ClientSession(read,write) as session:
                            await session.initialize()
                            found=await session.list_tools()
                            assert len(found.tools)==41
                            reply=await session.call_tool("co_partner_project_get",{"project_id":project})
                            assert not reply.isError
                assert store.tokens and store.tokens.refresh_token
                print("PASS: official MCP Python SDK pre-registered OAuth discovery, S256, native initialize/list/authorized tool; no hand copied token",flush=True)
            asyncio.run(sdk_probe())
            # All secrets created by this test must never be stored as raw SQL values.
            with sqlite3.connect(db) as c:
                assert c.execute("PRAGMA integrity_check").fetchone()==("ok",)
                assert not c.execute("PRAGMA foreign_key_check").fetchall()
                assert c.execute("SELECT issuer,subject FROM principals WHERE id=?",(OWNER,)).fetchone()==(LEGACY_ISS,"legacy-actual-owner")
                assert all(x[0].startswith("$argon2id$") for x in c.execute("SELECT password_phc FROM oauth_accounts"))
                for t in [owner,d,d2,m,m2,svc]:
                    assert c.execute("SELECT count(*) FROM oauth_tokens WHERE token_digest=?",(t["access_token"],)).fetchone()==(0,)
            # Measure the actual single process across the full exercise (including password hashing).
            status=(Path("/proc")/str(server.pid)/"status").read_text()
            mem_full=[x.strip() for x in status.splitlines() if x.startswith(("VmRSS:","VmHWM:"))]
            ticks=(Path("/proc")/str(server.pid)/"stat").read_text().rsplit(")",1)[1].split()
            cpu=(int(ticks[11])+int(ticks[12]))/os.sysconf("SC_CLK_TCK")
            print(f"Authorization server full x86 qualification: cold {cold}ms, login ms={login_timings}, token ms={timings}, memory {mem_full}, cumulative CPU {cpu:.2f}s",flush=True)
            # Restart preserves revocation and actor identity.
            h.close();proxy.shutdown();proxy.server_close();server.terminate();server.wait(timeout=10)
            server,proxy,_=launch();h=httpx.Client(base_url=origin,verify=tls,trust_env=False,timeout=10,limits=httpx.Limits(max_keepalive_connections=0,max_connections=32))
            assert rpc(d2["access_token"]).status_code==401
            assert rpc(o).status_code==200
            tty("oauth-invalidate-grants",[],"INVALIDATE ALL NATIVE GRANTS AND LOGINS")
            assert rpc(o).status_code==401
            assert rpc(old_token(),host="legacy-resource.example.invalid").status_code==200
            # Restore an actual older private backup, deliberately BEFORE re-exposing any
            # native endpoint. Invalidate grants & registrations using real local governance.
            h.close();proxy.shutdown();proxy.server_close();server.terminate();server.wait(timeout=10)
            db=str(backup)
            tty("oauth-invalidate-grants",[],"INVALIDATE ALL NATIVE GRANTS AND LOGINS")
            for k in ["CO_PARTNER_OAUTH_ISSUER","CO_PARTNER_OAUTH_RESOURCE","CO_PARTNER_OAUTH_JWKS_FILE","CO_PARTNER_OAUTH_ADMIN_SUBJECTS"]:
                server_env.pop(k,None)
            server_env["CO_PARTNER_NATIVE_ONLY"]="1"
            server,proxy,_=launch()
            h=httpx.Client(base_url=origin,verify=tls,trust_env=False,timeout=10,limits=httpx.Limits(max_keepalive_connections=0,max_connections=32))
            assert rpc(d2["access_token"]).status_code==401
            assert h.post("/oauth/token",data={"grant_type":"client_credentials","resource":resource},auth=("synthetic-service",secret)).status_code==401
            grant("co-partner-workbench","realowner",pw,redirect=origin+"/oauth/callback",deny=True)
            restore_proof=re.search(r"Recovery credential \(shown once on this private terminal; save separately\): ([\w-]{43})",owner_out).group(1)
            restore_pw="restored-"+secrets.token_urlsafe(24)
            restore_checkpoint=re.search(r"Credential checkpoint \(non-secret, retain in independently current audit\): ([0-9a-f-]{36})",owner_out).group(1)
            tty("oauth-account-checkpoint",["realowner"],expect_success=False)
            tty("oauth-recover-login",["realowner"],f"RECOVER LOGIN realowner FOR {OWNER}",restore_pw,proof=("Current one-time recovery credential: ",restore_proof),checkpoint=restore_checkpoint)
            again,_=grant("co-partner-workbench","realowner",restore_pw,redirect=origin+"/oauth/callback")
            assert rpc(again["access_token"]).status_code==200
            assert rpc(old_token(),host="legacy-resource.example.invalid").status_code==403
            status=Path("/proc")/str(server.pid)/"status"
            mem=[x.strip() for x in status.read_text().splitlines() if x.startswith(("VmRSS:","VmHWM:"))]
            print(f"PASS: restart, actual restored backup grant invalidation, disabled machine secret and native-only launch; cold={cold}ms, successful token sample ms={timings}; {mem}")
        finally:
            h.close()
            proxy.shutdown();proxy.server_close()
            server.terminate();server.wait(timeout=10)

if __name__=="__main__":
    main()
