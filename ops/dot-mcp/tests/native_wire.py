"""Actual production Mac program with a private local wire fixture; NOT the production backend."""
import base64, contextlib, hashlib, http.server, json, os, secrets, ssl, subprocess, sys, tempfile, threading, time, urllib.parse, uuid
from pathlib import Path
from native_contract import cmd
from wire import interactive, run, ROOT

def main():
    if not (sys.platform=="darwin" and os.environ.get("GITHUB_ACTIONS")=="true" and os.environ.get("RUNNER_ENVIRONMENT")=="github-hosted"):
        raise SystemExit("Disposable hosted macOS test runner required; no user trust changes permitted.")
    with tempfile.TemporaryDirectory(prefix="dotnative-") as td,contextlib.ExitStack() as stack:
        root=Path(td).resolve();cid="fixture-"+uuid.uuid4().hex[:8];secret=secrets.token_urlsafe(32);token="cpac_"+secrets.token_urlsafe(32)
        tools=json.loads((ROOT/"docs/feat/sdlc-loop-foundation/20261223/mcp-stdio-tools.snapshot.json").read_text())
        calls=[];project=str(uuid.uuid4());created={};oversize=[None];release=threading.Event()
        class Fixture(http.server.BaseHTTPRequestHandler):
            def log_message(self,*a):pass   # never log Authorization or form bodies
            def send(self,data,status=200):
                encoded=b"" if data is None else json.dumps(data).encode()
                self.send_response(status);self.send_header("Content-Type","application/json");self.send_header("Content-Length",str(len(encoded)));self.end_headers();self.wfile.write(encoded)
            def do_GET(self):
                if self.path=="/.well-known/oauth-protected-resource/mcp":return self.send({"resource":origin+"/mcp","authorization_servers":[origin]})
                if self.path=="/.well-known/oauth-authorization-server":return self.send({"issuer":origin,"token_endpoint":origin+"/oauth/token","grant_types_supported":["client_credentials"],"token_endpoint_auth_methods_supported":["client_secret_basic"]})
                return self.send(None,404)
            def do_POST(self):
                data=self.rfile.read(int(self.headers["Content-Length"]))
                if self.path=="/oauth/token":
                    if oversize[0]:
                        self.send_response(200);self.send_header("Content-Type","application/json")
                        if oversize[0]=="declared":self.send_header("Content-Length","1000000")
                        self.end_headers()
                        if oversize[0]=="lengthless":self.wfile.write(b" "*16385);self.wfile.flush()
                        release.wait(15);return
                    if self.headers.get("Authorization")!="Basic "+base64.b64encode((cid+":"+secret).encode()).decode() or urllib.parse.parse_qs(data.decode())!={"grant_type":["client_credentials"],"scope":["co-partner:mcp"],"resource":[origin+"/mcp"]}:return self.send(None,401)
                    return self.send({"access_token":token,"token_type":"Bearer","expires_in":300,"scope":"co-partner:mcp"})
                if self.path!="/mcp" or self.headers.get("Authorization")!="Bearer "+token:return self.send(None,401)
                m=json.loads(data);method=m["method"];p=m.get("params",{})
                if method=="notifications/initialized":return self.send(None,202)
                if method=="initialize":result={"protocolVersion":"2025-11-25","serverInfo":{"name":"co-partner","version":"test"},"capabilities":{}}
                elif method=="tools/list":result={"tools":tools}
                elif method=="tools/call":
                    n=p["name"];a=p["arguments"];calls.append(n)
                    out={"ok":True}
                    if n=="co_partner_project_list":out["result"]={"items":[{"id":project}]}
                    elif n=="co_partner_requirement_create":
                        k=a["idempotency_key"];out["result"]=created.setdefault(k,{"id":str(uuid.uuid4()),"body_markdown":a["body_markdown"]})
                    else:out={"ok":False,"error":{"code":"FORBIDDEN"}}
                    result={"isError":not out["ok"],"structuredContent":out,"content":[{"type":"text","text":json.dumps(out)}]}
                else:return self.send(None,400)
                self.send({"jsonrpc":"2.0","id":m["id"],"result":result})
        server=http.server.ThreadingHTTPServer(("127.0.0.1",0),Fixture);origin=f"https://127.0.0.1:{server.server_port}"
        cert=root/"cert.pem";priv=root/"key.pem";conf=root/"openssl.cnf"
        conf.write_text("[req]\nprompt=no\ndistinguished_name=dn\nx509_extensions=ext\n[dn]\nCN=127.0.0.1\n[ext]\nbasicConstraints=critical,CA:TRUE\nsubjectAltName=IP:127.0.0.1\nextendedKeyUsage=serverAuth\nkeyUsage=critical,digitalSignature,keyEncipherment,keyCertSign\n")
        run("openssl","req","-x509","-newkey","rsa:2048","-nodes","-days","1","-config",conf,"-keyout",priv,"-out",cert)
        tls=ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER);tls.load_cert_chain(cert,priv);server.socket=tls.wrap_socket(server.socket,server_side=True)
        threading.Thread(target=server.serve_forever,daemon=True).start();stack.callback(server.server_close);stack.callback(server.shutdown)
        run("sudo","-n","security","add-trusted-cert","-d","-r","trustRoot","-k","/Library/Keychains/System.keychain",cert)
        stack.callback(lambda:run("sudo","-n","security","remove-trusted-cert","-d",cert))
        exe=root/"copartner-dot";run(sys.executable,ROOT/"ops/dot-mcp/build.py","--issuer",origin,"--client-id",cid,"--output",exe)
        interactive(exe,["enroll"],os.environ.copy(),None,secret,"仅存Mac Keychain）：")
        stack.callback(lambda:subprocess.run(["security","delete-generic-password","-a",cid,"-s","CoPartner.Dot."+hashlib.sha256((origin+"\0"+cid).encode()).hexdigest()],capture_output=True))
        assert json.loads(cmd(exe,["verify"]).stdout)=={"initialize":"PASS","tools":41,"read_only":16,"project_list":"PASS","visible_projects":1,"automatic_execution":False}
        assert len(json.loads(cmd(exe,["tools"]).stdout))==41;assert calls==["co_partner_project_list"]
        for idx,name in enumerate(["requirement_create","requirement_create","project_set_enabled"]):
            arg={"project_id":project,"idempotency_key":"fixture-idempotent-001"}
            if name=="requirement_create":arg.update(title="Fixture",body_markdown="confidential-fixture",acceptance_criteria=[{"id":"a","text":"x"}])
            else:arg.update(expected_revision="1",enabled=False,reason="fixture")
            inp=json.dumps({"name":"co_partner_"+name,"arguments":arg}).encode();pre=len(calls)
            plan=json.loads(cmd(exe,["plan"],inp).stdout);assert pre==len(calls)
            sink=root/f"result-{idx}"
            applied=cmd(exe,["apply","--intent",plan["intent_sha256"],str(plan["expires_unix"]),"--approval-ref","fixture-explicit-decision","--result",str(sink)],inp,idx!=2)
            assert sink.stat().st_mode&0o777==0o600 and len(calls)==pre+1
            assert b"fixture-explicit-decision" not in applied.stdout and b"confidential-fixture" not in applied.stdout and secret.encode() not in applied.stdout
            if idx!=2:assert json.loads(sink.read_bytes())["ok"] and json.loads(applied.stdout)["result_saved"] and json.loads(applied.stdout)["approval_ref_sha256"]==hashlib.sha256(b"fixture-explicit-decision").hexdigest()
            else:assert b"FORBIDDEN" in applied.stderr and sink.stat().st_size==0
        assert (root/"result-0").read_bytes()==(root/"result-1").read_bytes()
        # A too-large declared length must fail on headers; a lengthless body must fail
        # while receiving, not when the peer eventually closes or 20s times out.
        for scenario in ("declared","lengthless"):
            release.clear();oversize[0]=scenario;before=time.monotonic()
            try:cmd(exe,["verify"],ok=False)
            finally:release.set()
            assert time.monotonic()-before<12,scenario
            time.sleep(.1)
        oversize[0]=None
        print("PASS: actual macOS CLI, synthetic Keychain credential and TLS wire fixture; distinct from Linux server role checks")
if __name__=="__main__":main()
