"""Black box of a private, temporary, TLS instance: real account setup, invite, key and official MCP."""
import asyncio, hashlib, json, os, re, secrets, sqlite3,ssl,subprocess,sys,tempfile,time,uuid
from pathlib import Path
from concurrent.futures import ThreadPoolExecutor
from urllib.parse import urlsplit
import httpx,pexpect
from mcp import ClientSession
from mcp.client.streamable_http import streamable_http_client
from web_admin_e2e import port,web_login
from loopback_tls_bridge import start as tls_start
def check(binary):
 with tempfile.TemporaryDirectory(prefix="cp-cutover-") as tmp:
  root=Path(tmp);db=root/"test.sqlite";outer=port();origin=f"https://127.0.0.1:{outer}"
  cert=root/"ca.pem";priv=root/"tls.pem"
  subprocess.run(["openssl","req","-x509","-newkey","rsa:2048","-nodes","-days","1","-subj","/CN=127.0.0.1","-addext","subjectAltName=IP:127.0.0.1","-keyout",str(priv),"-out",str(cert)],check=True,capture_output=True)
  tls=ssl.create_default_context(cafile=str(cert))
  env={**os.environ,"CO_PARTNER_WORKBENCH_ASSETS":str(Path(__file__).resolve().parents[1]/"frontend-svelte/build"),"CO_PARTNER_ORIGIN":origin,"CO_PARTNER_HTTP_ENABLED":"1","CO_PARTNER_HTTP_BIND":"127.0.0.1:0","CO_PARTNER_LOCAL_OPERATOR":"1","TOKIO_WORKER_THREADS":"2"}
  child=pexpect.spawn(binary,["account-setup-issue",str(db)],env=env,encoding="utf8",timeout=30);child.expect_exact("Type exactly ISSUE WEB SETUP to confirm the inspected local action.");child.sendline("ISSUE WEB SETUP");child.expect(pexpect.EOF);code=re.search(r'cpset_[A-Za-z0-9_-]{43}',child.before)[0];child.close();assert child.exitstatus==0
  p=subprocess.Popen([binary,"serve-http",str(db)],env=env,stdout=subprocess.DEVNULL,stderr=subprocess.PIPE,text=True);line=p.stderr.readline();actual=re.search(r'listening at 127\.0\.0\.1:(\d+)',line);assert actual,"candidate did not start";bridge=tls_start(int(actual[1]),outer,cert,priv)
  try:
   with httpx.Client(limits=httpx.Limits(max_keepalive_connections=0),base_url=origin,verify=tls,trust_env=False,timeout=10) as h:
    ownerpass=secrets.token_urlsafe(25);st=h.get("/ui/setup").json()
    setup=h.post("/ui/setup",headers={"Origin":origin},json={"code":code,"csrf":st["csrf"],"login":"fixtureadmin","display":"Fixture","password":ownerpass});assert setup.status_code==200;administrator=setup.json()["principal_id"]
    headers=web_login(h,"fixtureadmin",ownerpass,origin)
    def admin(command,id=None):
     return h.post("/ui/manage/identity",headers=headers,json={"operation_id":id or str(uuid.uuid4()),"command":command})
    actor=admin({"action":"createExecutor","display":"Muse fixture"}).json()["id"]
    def invite():
     result=admin({"action":"inviteClient","actor_id":actor,"read_only":True});assert result.status_code==200,result.status_code;return result.json()["invitation_url"].split("#invite=")[1]
    ticket=invite()
    def register(raw,defer=False,**extra):return h.post("/api/clients/register",json={"invitation":raw,"name":"Muse","version":"test","defer_key":defer,**extra})
    assert register(ticket,grantor_id=actor).status_code==422
    with ThreadPoolExecutor(max_workers=5) as pool:results=list(pool.map(lambda _: register(ticket),range(5)))
    assert sorted([r.status_code for r in results])==[201,401,401,401,401],[r.status_code for r in results]
    client=[r.json() for r in results if r.status_code==201][0];cid=client["client_id"];raw=client["key"]["access_key"];kid=client["key"]["id"]
    async def verify():
     async with httpx.AsyncClient(verify=tls,trust_env=False,headers={"Authorization":"Bearer "+raw}) as http:
      async with streamable_http_client(client["mcp_url"],http_client=http) as (r,w,_):
       async with ClientSession(r,w) as s:
        await s.initialize();assert len((await s.list_tools()).tools)==41
        view=await s.call_tool("co_partner_project_list",{});assert not view.isError,view.content
        mut=await s.call_tool("co_partner_project_register",{});assert mut.isError
    asyncio.run(verify())
    def rpc(cred):
     return h.post("/mcp",headers={"Authorization":cred,"Accept":"application/json, text/event-stream"},json={"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"fixture","version":"1"}}}).status_code
    assert rpc("Basic Zml4dHVyZTo=")==401 and rpc("Bearer "+headers["Cookie"].split("=",1)[1])==401 and h.post("/oauth/token").status_code==404
    d=register(invite(),True).json()
    def first(cid):return h.post("/api/clients/first-key",json={"client_id":cid,"receipt":d["receipt"]})
    assert first(cid).status_code==401
    deferred=first(d["client_id"]);assert deferred.status_code==201 and first(d["client_id"]).status_code==401
    op=str(uuid.uuid4());cmd={"action":"createKey","client_id":cid,"label":"spare","expires_sec":int(time.time())+120}
    spare=admin(cmd,op).json();again=admin(cmd,op).json();assert "access_key" not in again and again["secretAlreadyShown"]
    assert admin({"action":"deleteKey","client_id":d["client_id"],"id":spare["id"]}).status_code not in (200,201)
    assert not admin({"action":"rotateKey","client_id":cid,"id":kid,"label":"invalid","expires_sec":0}).is_success and rpc("Bearer "+raw)==200
    rot=admin({"action":"rotateKey","client_id":cid,"id":kid,"label":"rotation","expires_sec":None}).json()
    assert rpc("Bearer "+raw)==401 and rpc("Bearer "+rot["access_key"])==200 and rpc("Bearer "+spare["access_key"])==200
    assert admin({"action":"deleteKey","client_id":cid,"id":spare["id"]}).is_success and rpc("Bearer "+spare["access_key"])==401
    exp=admin({"action":"createKey","client_id":cid,"label":"short","expires_sec":int(time.time())+3}).json();expired=exp["access_key"]
    time.sleep(3.05);assert rpc("Bearer "+expired)==401
    assert admin({"action":"revokeKey","client_id":cid,"id":rot["id"]}).is_success and rpc("Bearer "+rot["access_key"])==401
    assert admin({"action":"disableClient","id":cid}).is_success and not admin(cmd).is_success
    with sqlite3.connect(db) as c:
     # Audit rows are durable after deletion, reflect the real authorized actor/client,
     # contain public identifiers only, and are not duplicated by retries or failed rotation.
     audit=c.execute("SELECT event_name,principal_id,client_id,key_id,previous_key_id FROM identity_admin_events WHERE event_name LIKE 'MCP_KEY_%'").fetchall()
     expected=[("MCP_KEY_CREATED",actor,cid,kid,None),("MCP_KEY_CREATED",actor,d["client_id"],deferred.json()["id"],None),("MCP_KEY_CREATED",administrator,cid,spare["id"],None),("MCP_KEY_ROTATED",administrator,cid,rot["id"],kid),("MCP_KEY_DELETED",administrator,cid,spare["id"],None),("MCP_KEY_CREATED",administrator,cid,exp["id"],None),("MCP_KEY_REVOKED",administrator,cid,rot["id"],None)]
     assert set(audit)==set(expected) and len(audit)==len(expected), audit
     assert not any(v in "\n".join(c.iterdump()) for v in [raw,ticket,rot["access_key"],code,spare["access_key"],d["receipt"]]);assert c.execute('pragma integrity_check').fetchone()==('ok',)
    print("PASS: real HTTPS + MCP SDK initialize, 41 tools, project_list, denied write; 5-way registration race, grant bounds, one-shot scoped receipt, expiry, rotation/deletion/revocation, no old auth, no stored secret",flush=True)
  finally:bridge.shutdown();bridge.server_close();p.terminate();p.wait(timeout=10)
if __name__=="__main__":check(str(Path(sys.argv[1]).resolve()))
