"""Actual production Mac program with a private local wire fixture; NOT the production backend."""
import socket
import base64, contextlib, hashlib, http.server, json, os, secrets, ssl, subprocess, sys, tempfile, threading, time, urllib.parse, uuid
from pathlib import Path
from native_contract import cmd
from build import generate, profile
from wire import interactive, run, ROOT

def main():
    if not (sys.platform=="darwin" and os.environ.get("GITHUB_ACTIONS")=="true" and os.environ.get("RUNNER_ENVIRONMENT")=="github-hosted"):
        raise SystemExit("Disposable hosted macOS test runner required; no user trust changes permitted.")
    with tempfile.TemporaryDirectory(prefix="dotnative-") as td,contextlib.ExitStack() as stack:
        root=Path(td).resolve();cid="fixture-"+uuid.uuid4().hex[:8];secret=secrets.token_urlsafe(32);token="cpac_"+secrets.token_urlsafe(32)
        tools=json.loads((ROOT/"docs/feat/sdlc-loop-foundation/20261223/mcp-stdio-tools.snapshot.json").read_text())
        metadata_reads=[];calls=[];project=str(uuid.uuid4());created={};oversize=[None];release=threading.Event();raw_release=threading.Event()
        class Fixture(http.server.BaseHTTPRequestHandler):
            def log_message(self,*a):pass   # never log Authorization or form bodies
            def send(self,data,status=200):
                encoded=b"" if data is None else json.dumps(data).encode()
                self.send_response(status);self.send_header("Content-Type","application/json");self.send_header("Content-Length",str(len(encoded)));self.end_headers();self.wfile.write(encoded)
            def do_GET(self):
                metadata_reads.append(self.path)
                print("fixture GET metadata",flush=True)
                if self.path=="/.well-known/oauth-protected-resource/mcp":return self.send({"resource":origin+"/mcp","authorization_servers":[origin]})
                if self.path=="/.well-known/oauth-authorization-server":return self.send({"issuer":origin,"token_endpoint":origin+"/oauth/token","grant_types_supported":["client_credentials"],"token_endpoint_auth_methods_supported":["client_secret_basic"]})
                return self.send(None,404)
            def do_POST(self):
                data=self.rfile.read(int(self.headers["Content-Length"]))
                if self.path=="/oauth/token":
                    print("fixture token POST",flush=True)
                    if oversize[0]:
                        self.send_response(200);self.send_header("Content-Type","application/json")
                        if oversize[0] in ("declared","declared-delivered"):self.send_header("Content-Length","1000000")
                        self.end_headers();self.wfile.flush()
                        if oversize[0]=="declared-delivered":
                            # Enough for CFNetwork to deliver the headers, not enough to exceed the body bound.
                            self.wfile.write(b" "*4096);self.wfile.flush()
                        if oversize[0]=="lengthless":self.wfile.write(b" "*16385);self.wfile.flush()
                        if self.headers.get("X-Fixture-Raw-Control")=="yes":raw_release.wait(15);return
                        release.wait(15);return
                    if self.headers.get("Authorization")!="Basic "+base64.b64encode((cid+":"+secret).encode()).decode() or urllib.parse.parse_qs(data.decode())!={"grant_type":["client_credentials"],"scope":["co-partner:mcp"],"resource":[origin+"/mcp"]}:return self.send(None,401)
                    return self.send({"access_token":token,"token_type":"Bearer","expires_in":300,"scope":"co-partner:mcp"})
                if self.path!="/mcp" or self.headers.get("Authorization")!="Bearer "+token:return self.send(None,401)
                m=json.loads(data);method=m["method"];p=m.get("params",{});print("fixture RPC "+method,flush=True)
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
        class TLSFixture(http.server.ThreadingHTTPServer):
            # Handshake in the worker, not inside the listening accept(), so an idle
            # speculative connection can never deadlock server.shutdown().
            daemon_threads=True
            def get_request(self):
                sock,addr=super().get_request();sock.settimeout(5)
                return tls.wrap_socket(sock,server_side=True,do_handshake_on_connect=False),addr
        server=TLSFixture(("127.0.0.1",0),Fixture);origin=f"https://127.0.0.1:{server.server_port}"
        ca=root/"ca.pem";cakey=root/"ca-key.pem";cert=root/"server.pem";priv=root/"server-key.pem";csr=root/"server.csr"
        root_cfg=root/"root.cnf";root_cfg.write_text("[req]\nprompt=no\ndistinguished_name=dn\nx509_extensions=ext\n[dn]\nCN=Disposable MCP test root\n[ext]\nbasicConstraints=critical,CA:TRUE,pathlen:0\nkeyUsage=critical,keyCertSign,cRLSign\nsubjectKeyIdentifier=hash\n")
        run("openssl","req","-x509","-newkey","rsa:2048","-nodes","-days","1","-sha256","-config",root_cfg,"-keyout",cakey,"-out",ca)
        run("openssl","req","-new","-newkey","rsa:2048","-nodes","-subj","/CN=127.0.0.1","-keyout",priv,"-out",csr)
        leaf_ext=root/"leaf.cnf";leaf_ext.write_text("basicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature,keyEncipherment\nextendedKeyUsage=serverAuth\nsubjectAltName=IP:127.0.0.1\nsubjectKeyIdentifier=hash\nauthorityKeyIdentifier=keyid,issuer\n")
        run("openssl","x509","-req","-in",csr,"-CA",ca,"-CAkey",cakey,"-CAcreateserial","-days","1","-sha256","-extfile",leaf_ext,"-out",cert)
        run("openssl","verify","-purpose","sslserver","-CAfile",ca,cert)
        tls=ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER);tls.load_cert_chain(cert,priv)
        threading.Thread(target=server.serve_forever,daemon=True).start();stack.callback(server.server_close);stack.callback(server.shutdown)
        # Negative control is conclusive only after a positive, independent
        # ordinary TLS/hostname check to the very same in-process origin.
        import urllib.request
        verifier=urllib.request.build_opener(urllib.request.ProxyHandler({}),urllib.request.HTTPSHandler(context=ssl.create_default_context(cafile=str(ca))))
        with verifier.open(origin+"/.well-known/oauth-authorization-server",timeout=5) as check:
            assert json.load(check)["issuer"]==origin
        metadata_reads.clear()
        print("fixture endpoint ready; production client must reject its private CA",flush=True)
        prod=root/"release-client";run(sys.executable,ROOT/"ops/dot-mcp/build.py","--issuer",origin,"--client-id",cid,"--output",prod)
        cmd(prod,["metadata"],ok=False);assert not metadata_reads and not calls
        print("system trust refusal PASS; compiling isolated test profile",flush=True)
        binding=root/"Profile.swift";generate(binding,profile(origin,cid))
        anchor=base64.b64encode(run("openssl","x509","-in",ca,"-outform","DER")).decode()
        with binding.open("a") as f:f.write('let fixtureCA = "'+anchor+'"\n')
        exe=root/"copartner-dot";swift=ROOT/"ops/dot-mcp"
        run("swiftc","-parse-as-library","-O",binding,*sorted(swift.glob("*.swift")),swift/"tests/FixtureTrust.swift","-o",exe)
        # This isolated test adds exactly one fixture anchor, never a system trust
        # setting. Test credential storage is in a synthetic ephemeral keychain only.
        kc=root/"fixture.keychain-db";password=secrets.token_hex(24)
        run("security","create-keychain","-p",password,kc);stack.callback(lambda:run("security","delete-keychain",kc))
        run("security","default-keychain","-d","user","-s",kc)
        run("security","list-keychains","-d","user","-s",kc)
        run("security","unlock-keychain","-p",password,kc)
        print("private fixture keychain ready; testing visible command entry",flush=True)
        # Different test-only @main for a bounded, credential-free error code if
        # CFNetwork fails before issuing an HTTP request. No payload/URL/debug logs.
        diag=root/"Probe.swift";diag.write_text('''import Foundation
@main struct Probe { static func main() async {
  do { try await metadata(session()); print("PASS metadata transport probe") }
  catch {let e=error as NSError; print("fixture transport errno domain/code", e.domain,e.code); exit(1)}
} }
''')
        probe=root/"probe";run("swiftc","-parse-as-library",binding,swift/"Transport.swift",swift/"tests/FixtureTrust.swift",diag,"-o",probe)
        check=subprocess.run([str(probe)],capture_output=True,text=True,timeout=30)
        print(check.stdout.strip(),check.stderr.strip(),flush=True);assert check.returncode==0
        metadata_reads.clear();cmd(exe,["metadata"]);assert len(metadata_reads)==2
        print("test client normal private CA, leaf and host verification PASS",flush=True)
        interactive(exe,["enroll"],os.environ.copy(),None,secret,"仅存Mac Keychain）：")
        stack.callback(lambda:subprocess.run(["security","delete-generic-password","-a",cid,"-s","CoPartner.Dot."+hashlib.sha256((origin+"\0"+cid).encode()).hexdigest()],capture_output=True))
        print("fixture enroll PASS",flush=True)
        assert json.loads(cmd(exe,["verify"]).stdout)=={"initialize":"PASS","tools":41,"read_only":16,"project_list":"PASS","visible_projects":1,"automatic_execution":False}
        assert len(json.loads(cmd(exe,["tools"]).stdout))==41;assert calls==["co_partner_project_list"]
        print("fixture OAuth verify and tools/list PASS",flush=True)
        path_probe=root/"path-probe"
        run("swiftc","-parse-as-library",binding,swift/"Transport.swift",swift/"CallIntent.swift",swift/"tests/PathProbe.swift","-o",path_probe)
        with tempfile.TemporaryDirectory(dir="/private/var/tmp",prefix="dot-private-fixture-") as physical:
            inspected=subprocess.run([str(path_probe),physical],capture_output=True,text=True,timeout=15)
            print(inspected.stdout.strip(),flush=True);assert inspected.returncode==0,inspected.returncode

        for idx,name in enumerate(["requirement_create","requirement_create","project_set_enabled"]):
            arg={"project_id":project,"idempotency_key":"fixture-idempotent-001"}
            if name=="requirement_create":arg.update(title="Fixture",body_markdown="confidential-fixture",acceptance_criteria=[{"id":"a","text":"x"}])
            else:arg.update(expected_revision="1",enabled=False,reason="fixture")
            inp=json.dumps({"name":"co_partner_"+name,"arguments":arg}).encode();pre=len(calls)
            plan=json.loads(cmd(exe,["plan"],inp).stdout);assert pre==len(calls)
            sink=root/f"result-{idx}"
            applied=cmd(exe,["apply","--intent",plan["intent_sha256"],str(plan["expires_unix"]),"--approval-ref","fixture-explicit-decision","--result",str(sink)],inp,idx!=2)
            assert len(calls)==pre+1
            assert b"fixture-explicit-decision" not in applied.stdout and b"confidential-fixture" not in applied.stdout and secret.encode() not in applied.stdout
            if idx!=2:assert sink.stat().st_mode&0o777==0o600 and json.loads(sink.read_bytes())["ok"] and json.loads(applied.stdout)["result_saved"] and json.loads(applied.stdout)["approval_ref_sha256"]==hashlib.sha256(b"fixture-explicit-decision").hexdigest()
            else:assert b"FORBIDDEN" in applied.stderr and not sink.exists()
        assert (root/"result-0").read_bytes()==(root/"result-1").read_bytes()
        # Preserve the original held-header and lengthless cases and time bounds.
        # Control from an independent TLS reader: the headers really are present on the wire.
        oversize[0]="declared"
        with socket.create_connection(("127.0.0.1",server.server_port),timeout=3) as sock:
            with ssl.create_default_context(cafile=str(ca)).wrap_socket(sock,server_hostname="127.0.0.1") as tls_read:
                tls_read.sendall(b"POST /oauth/token HTTP/1.0\r\nHost: 127.0.0.1\r\nContent-Length: 0\r\nX-Fixture-Raw-Control: yes\r\n\r\n")
                headers=b""
                while b"\r\n\r\n" not in headers:
                    piece=tls_read.recv(4096);assert piece and len(headers)<8192;headers+=piece
                assert b"content-length: 1000000\r\n" in headers.lower()
        raw_release.set()
        for scenario in ("declared-delivered","declared","lengthless"):
            release.clear();oversize[0]=scenario;before=time.monotonic()
            try: observed=cmd(exe,["verify"],ok=False)
            finally:release.set()
            elapsed=time.monotonic()-before
            labels=[c for c in ("declared_response_too_large","delivered_body_too_large","response_start_deadline")
                    if ("Transport stopped: "+c+".").encode() in observed.stderr]
            assert len(labels)==1,(scenario,labels)
            if scenario=="declared-delivered":assert labels==["declared_response_too_large"],labels
            if scenario=="lengthless":assert labels==["delivered_body_too_large"],labels
            if scenario=="declared":
                assert labels[0] in ("declared_response_too_large","response_start_deadline"),labels
                if labels[0]=="response_start_deadline":assert elapsed>=7.5,elapsed
            assert elapsed<12,(scenario,elapsed)
            print("bounded fixture:",scenario,labels[0],round(elapsed,3),"seconds",flush=True)
            time.sleep(.1)
        oversize[0]=None
        print("PASS: actual macOS CLI, synthetic Keychain credential and TLS wire fixture; distinct from Linux server role checks")
if __name__=="__main__":main()
