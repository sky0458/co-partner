"""Actual standard Streamable HTTP + cryptographic access token verification.
Test-only local issuer with generated RSA keys; no production IdP or external TLS access.
"""
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import argparse
import base64
import http.client
import json
import os
import re
import subprocess
import tempfile
import time
import jwt
from cryptography.hazmat.primitives.asymmetric import rsa
from mcp_stdio_smoke import ADMIN, OWNER, STRANGER, key, policy

ISSUER="https://issuer.example.invalid"
RESOURCE="https://co-partner.example.invalid/mcp"


def b64int(n):
    return base64.urlsafe_b64encode(n.to_bytes((n.bit_length()+7)//8,"big")).decode().rstrip("=")


def main():
    parser=argparse.ArgumentParser()
    parser.add_argument("binary")
    args=parser.parse_args()
    binary=str(Path(args.binary).resolve())
    with tempfile.TemporaryDirectory(prefix="co-partner-http-") as tmp:
        db=str(Path(tmp)/"http.db")
        private=rsa.generate_private_key(public_exponent=65537,key_size=2048)
        wrong_key=rsa.generate_private_key(public_exponent=65537,key_size=2048)
        public=private.public_key().public_numbers()
        jwks=Path(tmp)/"public-jwks.json"
        jwks.write_text(json.dumps({"keys":[{"kid":"fixture-key","kty":"RSA","alg":"RS256","use":"sig","n":b64int(public.n),"e":b64int(public.e)}]}))
        jwks.chmod(0o600)
        env={**os.environ,"CO_PARTNER_LOCAL_OPERATOR":"1"}
        for ident,sub in ((ADMIN,"admin"),(OWNER,"owner"),(STRANGER,"stranger")):
            subprocess.run([binary,"provision-human",db,ident,ISSUER,sub,sub],env=env,check=True,capture_output=True)
        server=subprocess.Popen([binary,"serve-http",db],env={**env,"CO_PARTNER_HTTP_ENABLED":"1","CO_PARTNER_HTTP_BIND":"127.0.0.1:0","CO_PARTNER_OAUTH_ISSUER":ISSUER,"CO_PARTNER_OAUTH_RESOURCE":RESOURCE,"CO_PARTNER_OAUTH_JWKS_FILE":str(jwks),"CO_PARTNER_OAUTH_ADMIN_SUBJECTS":"admin"},stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
        try:
            line=server.stderr.readline()
            match=re.search(r"listening at 127\.0\.0\.1:(\d+)",line)
            assert match,line
            port=int(match.group(1))
            now=int(time.time())
            def token(sub="owner",scope="co-partner:mcp",signer=private,typ="at+jwt",kid="fixture-key",**override):
                claims={"iss":ISSUER,"aud":RESOURCE,"sub":sub,"iat":now,"exp":now+300,"scope":scope,**override}
                return jwt.encode(claims,signer,algorithm="RS256",headers={"kid":kid,"typ":typ})
            admin=token("admin","co-partner:mcp co-partner:admin")
            owner=token("owner")
            stranger=token("stranger")
            def request_http(method,path,body=None,bearer=None,extra=None):
                headers={"Accept":"application/json, text/event-stream","MCP-Protocol-Version":"2025-11-25"}
                if body is not None:headers["Content-Type"]="application/json"
                if bearer:headers["Authorization"]="Bearer "+bearer
                headers.update(extra or {})
                con=http.client.HTTPConnection("127.0.0.1",port,timeout=15)
                try:
                    con.request(method,path,body=json.dumps(body).encode() if body is not None else None,headers=headers)
                    r=con.getresponse()
                    data=r.read()
                    return r.status,dict(r.getheaders()),data
                finally: con.close()
            def rpc(method,params=None,bearer=owner,request_id=1):
                msg={"jsonrpc":"2.0","id":request_id,"method":method}
                if params is not None:msg["params"]=params
                for _ in range(5):
                    status,headers,data=request_http("POST","/mcp",msg,bearer)
                    if status!=429:break
                    time.sleep(.1)
                assert status==200,(status,data[:300])
                assert not any(k.lower()=="mcp-session-id" for k in headers),headers
                if "text/event-stream" in headers.get("content-type",headers.get("Content-Type","")):
                    data=next(line[6:] for line in data.decode().splitlines() if line.startswith("data: ")).encode()
                return json.loads(data)
            def tool(name,params,bearer=owner):
                response=rpc("tools/call",{"name":name,"arguments":params},bearer)
                assert "result" in response,response
                result=response["result"]["structuredContent"]
                assert response["result"]["isError"]!=result["ok"]
                return result
            status,_,data=request_http("GET","/.well-known/oauth-protected-resource/mcp")
            assert status==200 and json.loads(data)["resource"]==RESOURCE
            assert json.loads(data)["authorization_servers"]==[ISSUER]
            body={"jsonrpc":"2.0","id":1,"method":"tools/list"}
            status,headers,_=request_http("POST","/mcp",body)
            assert status==401 and "resource_metadata" in headers.get("www-authenticate",headers.get("WWW-Authenticate",""))
            invalid={
                "signature":token(signer=wrong_key),
                "audience":token(aud="https://other.invalid/mcp"),
                "multiple_audiences":token(aud=[RESOURCE,"https://other.invalid"]),
                "issuer":token(iss="https://other.invalid"),
                "expired":token(exp=now-1),
                "future_nbf":token(nbf=now+300),
                "future_iat":token(iat=now+120),
                "wrong_type":token(typ="JWT"),
                "unknown_kid":token(kid="missing"),
                "unknown_subject":token(sub="unknown"),
            }
            for case,bad in invalid.items():
                if case=="future_iat":
                    # Cross a wall-clock second deliberately; now+1 would become
                    # a valid issuance timestamp before the actual HTTP request.
                    time.sleep(1.1)
                status=request_http("POST","/mcp",body,bad)[0]
                assert status==401,(case,status)
            # A token issued at or before the server's current second is valid.
            # Do not extend the future-iat clock skew to satisfy the test fixture.
            assert request_http("POST","/mcp",body,token(iat=int(time.time())))[0]==200
            assert request_http("POST","/mcp",body,token(scope="other"))[0]==403
            assert request_http("POST","/mcp",body,owner,{"Origin":"https://evil.example.invalid"})[0] in (400,403)
            assert request_http("POST","/mcp",body,owner,{"Host":"evil.example.invalid"})[0] in (400,403,421)
            initialize=rpc("initialize",{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"independent-http-client","version":"1"}})
            assert initialize["result"]["serverInfo"]["name"]=="co-partner" and initialize["result"]["protocolVersion"]=="2025-11-25",initialize
            assert len(rpc("tools/list")["result"]["tools"])==41
            registration={"idempotency_key":key(1),"slug":"http-fixture","name":"HTTP fixture","repository_url":"https://example.invalid/repo","target_ref":"refs/heads/main","owner_principal_id":OWNER,"policy":policy()}
            assert tool("co_partner_project_register",registration,token("stranger","co-partner:mcp co-partner:admin"))["error"]["code"]=="FORBIDDEN"
            registered=tool("co_partner_project_register",registration,admin)
            assert registered["ok"],registered
            project=registered["result"]["project"]["id"]
            assert tool("co_partner_project_register",registration,admin)==registered
            assert tool("co_partner_project_get",{"project_id":project},owner)["ok"]
            assert tool("co_partner_project_get",{"project_id":project},stranger)["error"]["code"]=="NOT_FOUND"
            assert tool("co_partner_project_get",{"project_id":project,"actor_id":OWNER},stranger)["error"]["code"]=="INVALID_ARGUMENT"
            assert tool("co_partner_project_get",{"project_id":project},admin)["error"]["code"]=="NOT_FOUND"
            with ThreadPoolExecutor(max_workers=16) as pool:
                results=list(pool.map(lambda i:tool("co_partner_project_get",{"project_id":project},owner if i%2==0 else stranger),range(32)))
            assert all(r["ok"]==(i%2==0) and (r["ok"] or r["error"]["code"]=="NOT_FOUND") for i,r in enumerate(results))
            # Eight partial authenticated requests hold the per-subject permit; the
            # ninth is rejected with 429 while an independent subject still gets service.
            import socket
            slow=[]
            try:
                for _ in range(8):
                    sock=socket.create_connection(("127.0.0.1",port),timeout=3)
                    slow.append(sock)
                    header=f"POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {owner}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nMCP-Protocol-Version: 2025-11-25\r\nContent-Length: 1000\r\n\r\n{{"
                    sock.sendall(header.encode())
                time.sleep(.4)
                assert request_http("POST","/mcp",body,owner)[0]==429
                assert tool("co_partner_project_get",{"project_id":project},stranger)["error"]["code"]=="NOT_FOUND"
            finally:
                for sock in slow:sock.close()
            assert tool("co_partner_project_get",{"project_id":project},owner)["ok"]
            # A JWT valid at header arrival but expired before complete body must not
            # start any mutation; verify content remains absent via a different current token.
            short=token("owner",exp=int(time.time())+2)
            slow_payload=json.dumps({"jsonrpc":"2.0","id":55,"method":"tools/call","params":{"name":"co_partner_requirement_create","arguments":{"project_id":project,"idempotency_key":key(55),"external_ref":"must-not-create","title":"expiry test","body_markdown":"fixture","acceptance_criteria":[]}}}).encode()
            sock=socket.create_connection(("127.0.0.1",port),timeout=5)
            try:
                headers=f"POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {short}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nMCP-Protocol-Version: 2025-11-25\r\nContent-Length: {len(slow_payload)}\r\n\r\n"
                sock.sendall(headers.encode()+slow_payload[:5])
                time.sleep(2.2)
                try: sock.sendall(slow_payload[5:])
                except (BrokenPipeError,ConnectionResetError): pass
                result=sock.recv(4096)
                assert b"408" in result or b"401" in result or not result,result[:100]
            finally:sock.close()
            absent=tool("co_partner_requirement_list",{"project_id":project,"external_ref":"must-not-create"},owner)
            assert absent["ok"] and absent["result"]["items"]==[],absent
            oversized={"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"co_partner_project_get","arguments":{"project_id":"x"*1_100_000}}}
            assert request_http("POST","/mcp",oversized,owner)[0] in (400,413)
            print("Actual loopback Streamable HTTP: RSA access-token signature/type/issuer/audience/expiry/nbf/scope/subject validation; resource discovery; native initialize+41 tools/list; persistent admin and member boundaries; 32 HTTP requests via 16 parallel workers; Origin/Host/body-size rejection.")
        finally:
            server.terminate()
            server.wait(timeout=10)
            diagnostics=server.stderr.read()
            for credential in [locals().get("admin"),locals().get("owner"),locals().get("stranger")]:
                if credential: assert credential not in diagnostics


if __name__=="__main__":
    main()
