"""Single-use loopback instance, independent synthetic credentials. Never target deployed services."""
import argparse, base64, contextlib, json, os, re, secrets, socket, ssl, subprocess, sys, tempfile, urllib.parse, urllib.request, uuid
from pathlib import Path
import pexpect
ROOT=Path(__file__).resolve().parents[3]
sys.path.insert(0,str(ROOT/"scripts"))
from mcp_stdio_smoke import ADMIN, OWNER, Client, key, policy
from loopback_tls_bridge import start


def run(*args,env=None):
    return subprocess.run(list(map(str,args)),env=env,check=True,capture_output=True,timeout=65).stdout

def interactive(program,args,env,confirmation,password=None,hint=None):
    p=pexpect.spawn(str(program),[str(x) for x in args],env=env,encoding="utf-8",timeout=45)
    try:
        if hint:
            p.expect_exact(hint);p.sendline(password)
        else:
            p.expect_exact("Type exactly "+confirmation+" to confirm the inspected local action.");p.sendline(confirmation)
            if password:
                p.expect_exact("New account password (minimum 14 characters): ");p.sendline(password)
                p.expect_exact("Repeat new account password: ");p.sendline(password)
        p.expect(pexpect.EOF);out=p.before;p.close()
        if p.exitstatus!=0:raise AssertionError("fixture command failed")
        return out
    except Exception:
        raise AssertionError("fixture interactive step failed: "+str(args[0])) from None
    finally:
        if p.isalive():p.terminate(force=True)

def main():
    parser=argparse.ArgumentParser();parser.add_argument("binary",type=Path)
    args=parser.parse_args();binary=args.binary.resolve()
    assert not any(k.startswith("CO_PARTNER_") for k in os.environ),"clean environment required"
    with tempfile.TemporaryDirectory(prefix="dot-wire-") as td,contextlib.ExitStack() as stack:
        root=Path(td).resolve();db=root/"isolated.sqlite";ident=str(uuid.uuid4());cid="test-dot-"+ident[:8]
        with socket.socket() as sock:
            sock.bind(("127.0.0.1",0));port=sock.getsockname()[1]
        origin=f"https://127.0.0.1:{port}"
        local={**os.environ,"CO_PARTNER_LOCAL_OPERATOR":"1"}
        native={**local,"CO_PARTNER_NATIVE_OAUTH_ORIGIN":origin}
        for uid,who in ((ADMIN,"bootstrap"),(OWNER,"owner")):
            run(binary,"provision-human",db,uid,"isolated",who,who,env=local)
        run(binary,"provision-executor",db,ident,origin,cid,cid,env=local)
        register={"slug":"test-dot","name":"Fixture","owner_principal_id":OWNER,"repository_url":"https://example.invalid/test-dot","target_ref":"refs/heads/main","policy":policy(),"idempotency_key":key(881)}
        with Client(str(binary),str(db),ADMIN,admin=True) as admin:
            entered=admin.tool("co_partner_project_register",register);assert entered["ok"],entered.get("error")
            project=entered["result"]["project"]["id"]
        with Client(str(binary),str(db),OWNER) as owner:
            edited=owner.tool("co_partner_project_member_set",{"project_id":project,"principal_id":ident,"roles":["EDITOR"],"enabled":True,"expected_revision":"1","reason":"fixture editor","idempotency_key":key(882)})
            assert edited["ok"],edited.get("error")
        interactive(binary,["oauth-init",db],native,"INITIALIZE NATIVE OAUTH")
        interactive(binary,["oauth-enroll-admin",db,"fixtureadmin","Test admin"],native,"ENROLL fixtureadmin",secrets.token_urlsafe(32))
        created=interactive(binary,["oauth-register-service",db,cid,ident],native,"REGISTER "+cid)
        match=re.search(r"shown once on this local terminal; store securely\): ([\w-]{43})",created);assert match,"service registration failed"
        secret=match[1];cert=root/"cert.pem";priv=root/"key.pem"
        conf=root/"openssl.cnf";conf.write_text("[req]\nprompt=no\ndistinguished_name=dn\nx509_extensions=ext\n[dn]\nCN=127.0.0.1\n[ext]\nbasicConstraints=critical,CA:TRUE\nsubjectAltName=IP:127.0.0.1\nextendedKeyUsage=serverAuth\nkeyUsage=critical,digitalSignature,keyEncipherment,keyCertSign\n")
        run("openssl","req","-x509","-newkey","rsa:2048","-nodes","-days","1","-config",conf,"-keyout",priv,"-out",cert)
        proc=subprocess.Popen([str(binary),"serve-http",str(db)],env={**native,"CO_PARTNER_NATIVE_ONLY":"1","CO_PARTNER_HTTP_ENABLED":"1","CO_PARTNER_HTTP_BIND":"127.0.0.1:0","TOKIO_WORKER_THREADS":"2"}, stderr=subprocess.PIPE,stdout=subprocess.DEVNULL,text=True)
        stack.callback(lambda: (proc.terminate(),proc.wait(timeout=10)))
        m=re.search(r"127\.0\.0\.1:(\d+)",proc.stderr.readline());assert m,"isolated service not listening"
        proxy=start(int(m[1]),port,cert,priv);stack.callback(proxy.server_close);stack.callback(proxy.shutdown)
        tls=ssl.create_default_context(cafile=str(cert));opener=urllib.request.build_opener(urllib.request.ProxyHandler({}),urllib.request.HTTPSHandler(context=tls))
        def request(path,data,headers):
            with opener.open(urllib.request.Request(origin+path,data=data,headers=headers),timeout=10) as r:return r.read(),r.headers.get("Content-Type","")
        def as_json(d,t):
            if "event-stream" in t:d=next(i[5:].strip() for i in d.splitlines() if i.startswith(b"data:"))
            return json.loads(d)
        token=as_json(*request("/oauth/token",urllib.parse.urlencode({"grant_type":"client_credentials","scope":"co-partner:mcp","resource":origin+"/mcp"}).encode(),{"Authorization":"Basic "+base64.b64encode((cid+":"+secret).encode()).decode(),"Content-Type":"application/x-www-form-urlencoded"}))["access_token"]
        def rpc(method,params,seq=1):
            msg={"jsonrpc":"2.0","method":method,"params":params}
            if seq:msg["id"]=seq
            d,t=request("/mcp",json.dumps(msg).encode(),{"Authorization":"Bearer "+token,"Content-Type":"application/json","Accept":"application/json, text/event-stream","MCP-Protocol-Version":"2025-11-25"})
            if seq:return as_json(d,t)["result"]
        assert rpc("initialize",{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"dot-interop","version":"1"}})["serverInfo"]["name"]=="co-partner"
        rpc("notifications/initialized",{},None)
        all_tools=rpc("tools/list",{})["tools"];assert len(all_tools)==41 and sum(x["annotations"]["readOnlyHint"] for x in all_tools)==16
        def invoke(name,arg):
            return rpc("tools/call",{"name":"co_partner_"+name,"arguments":arg})["structuredContent"]
        draft={"project_id":project,"title":"fixture","body_markdown":"private-draft-text","acceptance_criteria":[{"id":"c1","text":"fixture"}],"idempotency_key":key(883)}
        first=invoke("requirement_create",draft);assert first["ok"],first.get("error")
        assert first==invoke("requirement_create",draft)
        denied={**register,"slug":"not-created","idempotency_key":key(884)}
        assert invoke("project_register",denied)["error"]["code"]=="FORBIDDEN"
        assert invoke("project_get",{"project_id":project})["result"]["status_summary"]["requirements_by_status"]["DRAFT"]==1
        print("PASS: actual TLS OAuth/MCP discovery 41/16, EDITOR draft+idempotent replay, non-HUMAN project registration denied, one DRAFT")
if __name__=="__main__":main()
