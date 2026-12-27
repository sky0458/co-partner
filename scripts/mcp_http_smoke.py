"""Actual Streamable HTTP protocol, business permissions and slow-request gate.

Disposable fixture created through real administrator/login/invitation APIs, with
a local TLS proxy. No deployed identity, network service or repository is used.
"""
import argparse
import asyncio
from concurrent.futures import ThreadPoolExecutor
import http.client
import json
import os
from pathlib import Path
import re
import secrets
import socket
import ssl
import subprocess
import tempfile
import time
import uuid

import httpx
from mcp import ClientSession
from mcp.client.streamable_http import streamable_http_client
import pexpect

from loopback_tls_bridge import start as tls_start
from mcp_stdio_smoke import key, policy
from web_admin_e2e import port as free_port, web_login


def fixture_account(binary, db, env, login, admin):
    """CLI entry uses the actual operator's enrollment, not direct DB seeding."""
    password = secrets.token_urlsafe(28)
    command = "account-enroll-admin" if admin else "account-enroll-human"
    p = pexpect.spawn(binary, [command, db, login, login], env=env, encoding="utf-8", timeout=45)
    try:
        p.expect_exact("Type exactly ENROLL "+login+" to confirm the inspected local action.")
        p.sendline("ENROLL "+login)
        p.expect_exact("New account password (minimum 14 characters): ")
        p.sendline(password)
        p.expect_exact("Repeat new account password: ")
        p.sendline(password)
        p.expect(pexpect.EOF)
        ident = re.search(r"Principal UUID: ([0-9a-f-]{36})", p.before)[1]
        p.close()
        assert p.exitstatus == 0, "isolated enrollment failed"
        return ident, password
    finally:
        if p.isalive():
            p.terminate(force=True)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    args = parser.parse_args()
    binary = str(Path(args.binary).resolve())
    with tempfile.TemporaryDirectory(prefix="co-partner-http-") as tmp:
        root = Path(tmp)
        db = str(root/"http.db")
        outer = free_port()
        origin = f"https://127.0.0.1:{outer}"
        host = f"127.0.0.1:{outer}"
        repo = root/"repo"
        repo.mkdir(mode=0o700)
        repo_url = "https://example.invalid/co-partner-http-fixture"
        def git(*args):
            return subprocess.check_output(["git", "-C", str(repo), *args], stderr=subprocess.DEVNULL, text=True).strip()
        git("init", "-b", "main")
        git("remote", "add", "origin", repo_url)
        git("-c", "user.name=fixture", "-c", "user.email=fixture@example.invalid", "commit", "--allow-empty", "-m", "base")
        workspaces = root/"workspaces"
        workspaces.mkdir(mode=0o700)
        registry = root/"trusted-git.json"
        registry.write_text(json.dumps([{"repository_url":repo_url,"checkout":str(repo),"workspace_root":str(workspaces),"projects":[str(uuid.uuid4())]}]))
        registry.chmod(0o600)
        # Only API entry points are under test here. Actual UI/browser assets are
        # independently tested by observation, Web admin and history gates.
        assets = root/"assets"
        assets.mkdir()
        (assets/"index.html").write_text("<!doctype html><title>HTTP qualification fixture</title>")
        env = {**os.environ, "CO_PARTNER_LOCAL_OPERATOR":"1",
               "CO_PARTNER_ORIGIN":origin,"CO_PARTNER_HTTP_ENABLED":"1",
               "CO_PARTNER_HTTP_BIND":"127.0.0.1:0",
               "CO_PARTNER_GIT_REGISTRY":str(registry),
               "CO_PARTNER_WORKBENCH_ASSETS":str(assets),
               "TOKIO_WORKER_THREADS":"2"}
        env.pop("CO_PARTNER_TRUSTED_GIT_URL",None)
        env.pop("CO_PARTNER_TRUSTED_GIT_CHECKOUT",None)
        p = pexpect.spawn(binary, ["account-init",db], env=env, encoding="utf-8", timeout=30)
        try:
            p.expect_exact("Type exactly INITIALIZE LOCAL IDENTITY to confirm the inspected local action.")
            p.sendline("INITIALIZE LOCAL IDENTITY")
            p.expect(pexpect.EOF)
            p.close()
            assert p.exitstatus == 0
        finally:
            if p.isalive():
                p.terminate(force=True)
        _admin_id, admin_password = fixture_account(binary,db,env,"smokeadmin",True)
        owner_id, owner_password = fixture_account(binary,db,env,"smokeowner",False)
        cert, priv = root/"ca.pem", root/"tls.pem"
        subprocess.run(["openssl","req","-x509","-newkey","rsa:2048","-nodes","-days","1","-subj","/CN=127.0.0.1","-addext","subjectAltName=IP:127.0.0.1","-keyout",str(priv),"-out",str(cert)],check=True,capture_output=True)
        tls = ssl.create_default_context(cafile=str(cert))
        server = subprocess.Popen([binary,"serve-http",db],env=env,stdout=subprocess.DEVNULL,stderr=subprocess.PIPE,text=True)
        bridge = None
        credentials = [admin_password,owner_password]
        try:
            match = re.search(r"listening at 127\.0\.0\.1:(\d+)",server.stderr.readline())
            assert match, "fixture server failed to start"
            port = int(match.group(1))
            bridge = tls_start(port,outer,cert,priv)
            with httpx.Client(base_url=origin,verify=tls,trust_env=False,timeout=15) as h:
                admin_headers = web_login(h,"smokeadmin",admin_password,origin)
                credentials.append(admin_headers["Cookie"].split("=",1)[1])
                def manage(command):
                    response = h.post("/ui/manage/identity",headers=admin_headers,json={"operation_id":str(uuid.uuid4()),"command":command})
                    assert response.status_code == 200, (command["action"],response.status_code)
                    return response.json()

                editor_id = manage({"action":"createExecutor","display":"HTTP editor"})["id"]
                stranger_id = manage({"action":"createExecutor","display":"HTTP stranger"})["id"]
                def enrol(actor, read_only=False):
                    link = manage({"action":"inviteClient","actor_id":actor,"read_only":read_only})["invitation_url"]
                    ticket = link.split("#invite=",1)[1]
                    credentials.append(ticket)
                    reg = h.post("/api/clients/register",json={"invitation":ticket,"name":"HTTP fixture","version":"1","defer_key":False})
                    assert reg.status_code == 201, reg.status_code
                    result=reg.json()
                    credentials.append(result["key"]["access_key"])
                    assert result["mcp_url"] == origin+"/mcp"
                    return result["client_id"],result["key"]["access_key"]

                editor_client, editor = enrol(editor_id)
                _, reader = enrol(editor_id, True)  # same principal and role; only key grant differs
                _, stranger = enrol(stranger_id)
                def web_business(action, inputs, headers):
                    return h.post("/ui/manage/business",headers=headers,json={"action":action,"input":inputs})
                registration = {"idempotency_key":key(1),"slug":"http-fixture","name":"HTTP fixture",
                    "repository_url":repo_url,"target_ref":"refs/heads/main","owner_principal_id":owner_id,"policy":policy()}
                reg = web_business("projectCreate", registration, admin_headers)
                assert reg.status_code == 200, reg.status_code
                registered = reg.json()
                project = registered["project"]["id"]
                assert web_business("projectCreate",registration,admin_headers).json() == registered
                membership = {"project_id":project,"idempotency_key":key(2),"expected_revision":registered["project"]["revision"],
                    "principal_id":editor_id,"roles":["EDITOR"],"enabled":True,"reason":"HTTP smoke fixture membership"}
                # Global HUMAN administrator does not automatically gain per-project ownership.
                assert web_business("memberSet",membership,admin_headers).status_code == 404
                with httpx.Client(base_url=origin,verify=tls,trust_env=False,timeout=15) as owner_http:
                    owner_headers = web_login(owner_http,"smokeowner",owner_password,origin)
                    credentials.append(owner_headers["Cookie"].split("=",1)[1])
                    denied = owner_http.post("/ui/manage/business",headers=owner_headers,json={"action":"projectCreate","input":registration})
                    assert denied.status_code == 403
                    member = owner_http.post("/ui/manage/business",headers=owner_headers,json={"action":"memberSet","input":membership})
                    assert member.status_code == 200, member.status_code

                def request_http(method,path,body=None,bearer=None,extra=None):
                    headers={"Host":host,"Accept":"application/json, text/event-stream","MCP-Protocol-Version":"2025-11-25"}
                    if body is not None: headers["Content-Type"]="application/json"
                    if bearer: headers["Authorization"]="Bearer "+bearer
                    headers.update(extra or {})
                    # Use the explicitly configured local reverse-proxy authority
                    # over the isolated backend socket. The SDK below uses actual TLS.
                    con=http.client.HTTPConnection("127.0.0.1",port,timeout=15)
                    try:
                        con.request(method,path,body=json.dumps(body).encode() if body is not None else None,headers=headers)
                        r=con.getresponse()
                        return r.status,{k.lower():v for k,v in r.getheaders()},r.read()
                    finally:
                        con.close()
                def rpc(method,params=None,bearer=editor,request_id=1):
                    msg={"jsonrpc":"2.0","id":request_id,"method":method}
                    if params is not None: msg["params"]=params
                    for _ in range(5):
                        status,headers,data=request_http("POST","/mcp",msg,bearer)
                        if status!=429: break
                        time.sleep(.1)
                    assert status==200,(status,data[:300])
                    assert "mcp-session-id" not in headers,headers
                    if "text/event-stream" in headers.get("content-type",""):
                        data=next(line[6:] for line in data.decode().splitlines() if line.startswith("data: ")).encode()
                    return json.loads(data)
                def tool(name,params,bearer=editor):
                    response=rpc("tools/call",{"name":name,"arguments":params},bearer)
                    assert "result" in response,response
                    result=response["result"]["structuredContent"]
                    assert response["result"]["isError"]!=result["ok"]
                    return result

                body={"jsonrpc":"2.0","id":1,"method":"tools/list"}
                assert request_http("GET","/.well-known/oauth-protected-resource/mcp")[0]==404
                assert request_http("GET","/.well-known/oauth-authorization-server")[0]==404
                assert request_http("POST","/oauth/token",{})[0] in (404,405)
                status,headers,_=request_http("POST","/mcp",body)
                assert status==401 and headers.get("www-authenticate")=="Bearer realm=\"Co-Partner\""
                assert "resource_metadata" not in headers.get("www-authenticate","")
                invalid={
                    "unknown_key":"cpk_"+secrets.token_urlsafe(32),
                    "changed_key":editor[:-1]+("A" if editor[-1]!="A" else "B"),
                    "wrong_prefix":"cpi_"+secrets.token_urlsafe(32),
                    "missing_secret":"cpk_",
                    "too_long":editor+"a",
                    "embedded_whitespace":editor[:8]+" "+editor[8:],
                    # A genuine signed Web JWT is audience/identity-bound to Web,
                    # never accepted on the sole machine-authentication lane.
                    "web_jwt":admin_headers["Cookie"].split("=",1)[1],
                    "legacy_jwt_shape":"eyJ0eXAiOiJhdCtqd3QifQ.eyJzdWIiOiJvbGQifQ.fixture",
                }
                for case,bad in invalid.items():
                    assert request_http("POST","/mcp",body,bad)[0]==401,case
                assert request_http("POST","/mcp",body,extra={"Authorization":"Basic Zml4dHVyZTo="})[0]==401
                assert request_http("POST","/mcp",body,editor,{"Origin":"https://evil.example.invalid"})[0] in (400,403)
                assert request_http("POST","/mcp",body,editor,{"Host":"evil.example.invalid"})[0] in (400,403,421)
                assert request_http("POST","/mcp",body,editor,{"Origin":origin})[0]==200

                initialize=rpc("initialize",{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"independent-http-client","version":"1"}})
                assert initialize["result"]["serverInfo"]["name"]=="co-partner" and initialize["result"]["protocolVersion"]=="2025-11-25",initialize
                assert len(rpc("tools/list")["result"]["tools"])==41
                assert tool("co_partner_project_register",registration,stranger)["error"]["code"]=="FORBIDDEN"
                assert tool("co_partner_project_register",registration,editor)["error"]["code"]=="FORBIDDEN"
                assert tool("co_partner_project_get",{"project_id":project},editor)["ok"]
                assert tool("co_partner_project_get",{"project_id":project},reader)["ok"]
                assert tool("co_partner_project_get",{"project_id":project},stranger)["error"]["code"]=="NOT_FOUND"
                assert tool("co_partner_project_get",{"project_id":project,"actor_id":editor_id},stranger)["error"]["code"]=="INVALID_ARGUMENT"

                req={"project_id":project,"idempotency_key":key(3),"external_ref":"actual-write-check","title":"HTTP write fixture",
                     "body_markdown":"Verify real parameters, not an invalid argument rejection.",
                     "acceptance_criteria":[{"id":"c1","text":"Permitted editor creates exactly one draft."}]}
                async def sdk_checks():
                    async def verify(access_key, should_write):
                        async with httpx.AsyncClient(verify=tls,trust_env=False,headers={"Authorization":"Bearer "+access_key}) as http:
                            async with streamable_http_client(origin+"/mcp",http_client=http) as (r,w,_):
                                async with ClientSession(r,w) as s:
                                    await s.initialize()
                                    assert len((await s.list_tools()).tools)==41
                                    view=await s.call_tool("co_partner_project_get",{"project_id":project})
                                    assert not view.isError and view.structuredContent["ok"]
                                    mut=await s.call_tool("co_partner_requirement_create",req)
                                    assert mut.isError != should_write
                                    if should_write:
                                        assert mut.structuredContent["ok"]
                                        again=await s.call_tool("co_partner_requirement_create",req)
                                        assert again.structuredContent == mut.structuredContent
                                    else:
                                        assert mut.structuredContent["error"]["code"] == "FORBIDDEN"
                    await verify(reader,False)
                    absent=tool("co_partner_requirement_list",{"project_id":project,"external_ref":"actual-write-check"},editor)
                    assert absent["ok"] and not absent["result"]["items"]
                    await verify(editor,True)
                asyncio.run(sdk_checks())
                one=tool("co_partner_requirement_list",{"project_id":project,"external_ref":"actual-write-check"},editor)
                assert one["ok"] and len(one["result"]["items"])==1

                with ThreadPoolExecutor(max_workers=16) as pool:
                    results=list(pool.map(lambda i:tool("co_partner_project_get",{"project_id":project},editor if i%2==0 else stranger),range(32)))
                assert all(r["ok"]==(i%2==0) and (r["ok"] or r["error"]["code"]=="NOT_FOUND") for i,r in enumerate(results))
                # Eight authenticated incomplete requests exhaust a principal's
                # permit across its keys, but a different principal still gets service.
                slow=[]
                try:
                    for i in range(8):
                        sock=socket.create_connection(("127.0.0.1",port),timeout=3)
                        slow.append(sock)
                        access=editor if i%2==0 else reader
                        header=f"POST /mcp HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {access}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nMCP-Protocol-Version: 2025-11-25\r\nContent-Length: 1000\r\n\r\n{{"
                        sock.sendall(header.encode())
                    time.sleep(.4)
                    assert request_http("POST","/mcp",body,editor)[0]==429
                    assert request_http("POST","/mcp",body,reader)[0]==429
                    assert tool("co_partner_project_get",{"project_id":project},stranger)["error"]["code"]=="NOT_FOUND"
                finally:
                    for sock in slow: sock.close()
                assert tool("co_partner_project_get",{"project_id":project},editor)["ok"]

                def partial_mutation(access, external_ref, idx, while_waiting):
                    payload=json.dumps({"jsonrpc":"2.0","id":idx,"method":"tools/call","params":{"name":"co_partner_requirement_create","arguments":{**req,"idempotency_key":key(idx),"external_ref":external_ref}}}).encode()
                    sock=socket.create_connection(("127.0.0.1",port),timeout=7)
                    try:
                        headers=f"POST /mcp HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {access}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nMCP-Protocol-Version: 2025-11-25\r\nContent-Length: {len(payload)}\r\n\r\n"
                        sock.sendall(headers.encode()+payload[:5])
                        time.sleep(.25)
                        while_waiting()
                        try: sock.sendall(payload[5:])
                        except (BrokenPipeError,ConnectionResetError): pass
                        # Read HTTP framing, not an arbitrary TCP segment: a 200
                        # JSON-RPC rejection may arrive after the headers.
                        try:
                            response=http.client.HTTPResponse(sock)
                            response.begin()
                            status=response.status
                            data=response.read()
                            assert status in (408,401) or (
                                status==200 and b"authorization is no longer current" in data.lower()
                            ), (status,data[:500])
                        except (http.client.RemoteDisconnected,ConnectionResetError):
                            pass  # Server may already have closed the expired request.
                    finally:
                        sock.close()
                    absent=tool("co_partner_requirement_list",{"project_id":project,"external_ref":external_ref},editor)
                    assert absent["ok"] and absent["result"]["items"]==[],absent

                expires=int(time.time())+4
                short=manage({"action":"createKey","client_id":editor_client,"label":"Expiry smoke","expires_sec":expires})["access_key"]
                credentials.append(short)
                assert request_http("POST","/mcp",body,short)[0]==200
                partial_mutation(short,"must-not-create-expired",55,lambda:time.sleep(max(0,expires-time.time()+.2)))
                assert request_http("POST","/mcp",body,short)[0]==401
                revoked=manage({"action":"createKey","client_id":editor_client,"label":"Revocation smoke","expires_sec":None})
                revoke_access=revoked["access_key"]
                credentials.append(revoke_access)
                assert request_http("POST","/mcp",body,revoke_access)[0]==200
                partial_mutation(revoke_access,"must-not-create-revoked",56,
                    lambda:manage({"action":"revokeKey","client_id":editor_client,"id":revoked["id"]}))
                assert request_http("POST","/mcp",body,revoke_access)[0]==401
                oversized={"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"co_partner_project_get","arguments":{"project_id":"x"*1_100_000}}}
                assert request_http("POST","/mcp",oversized,editor)[0] in (400,413)
            print("PASS actual Streamable HTTP: sole Bearer Key, old credentials/discovery rejected, real Web JWT human admin + owner boundaries, TLS official SDK 41 tools, identical valid read-only/full mutation negative/positive, idempotency, concurrent actor isolation, slow-request expiry/revocation, Host/Origin and size gates.")
        finally:
            if bridge is not None:
                bridge.shutdown()
                bridge.server_close()
            server.terminate()
            server.wait(timeout=10)
            diagnostics=server.stderr.read()
            assert all(credential not in diagnostics for credential in credentials),"credential leaked into server diagnostics"


if __name__=="__main__":
    main()
