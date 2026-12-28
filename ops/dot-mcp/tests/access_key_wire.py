"""Local HTTPS wire test: compile-time transient CA and synthetic credential provider only; no user Keychain, trust changes, or production network."""
import pty, select, time, uuid, errno, base64, contextlib, copy, http.server, json, os, secrets, ssl, subprocess, sys, tempfile, threading
from pathlib import Path
sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
from build import generate,profile,SNAP,OWNER_EXTENSION
def run(*args):
    p=subprocess.run([str(a) for a in args],capture_output=True,timeout=90)
    if p.returncode: raise RuntimeError('command failed '+str(args[0])+': '+p.stderr.decode(errors="replace")[:260])
    return p.stdout
def main():
    with tempfile.TemporaryDirectory(prefix='copartner-fixture-') as td,contextlib.ExitStack() as stack:
        root=Path(td).resolve()
        extended_tools=json.loads(SNAP.read_text())
        core_tools=[copy.deepcopy(t) for t in extended_tools if t['name']!=OWNER_EXTENSION]
        legacy_tools=copy.deepcopy(core_tools)
        next(t for t in legacy_tools if t['name']=='co_partner_project_policy_update')['inputSchema']['properties'].pop('migrate_run')
        tools=legacy_tools
        raw='cpk_'+secrets.token_urlsafe(32);calls=[];tickets={};validkeys={};swift=Path(__file__).resolve().parents[1]
        class H(http.server.BaseHTTPRequestHandler):
            def log_message(self,*args):pass
            def send(self,status,data):
                v=json.dumps(data).encode() if data is not None else b''; self.send_response(status); self.send_header('Content-Type','application/json');self.send_header('Content-Length',str(len(v)));self.end_headers();self.wfile.write(v)
            def do_GET(self):calls.append('unexpected GET');self.send(404,None)
            def do_POST(self):
                if self.path=='/api/clients/register':
                    assert not self.headers.get('Authorization') and self.headers.get('Origin')==origin
                    v=json.loads(self.rfile.read(int(self.headers['Content-Length']))); assert set(v)=={'invitation','name','version'}
                    rec=tickets.pop(v['invitation'],None);calls.append('register')
                    if not rec:return self.send(401,{})
                    i,k,mode=rec
                    if mode!='denied':validkeys[k]=True
                    return self.send(201,{'client_id':i,'mcp_url':origin+'/mcp','key':{'id':str(uuid.uuid4()),'client_id':i if mode!='mismatch' else str(uuid.uuid4()),'access_key':k}})
                if self.path!='/mcp' or self.headers.get('Authorization','') not in {'Bearer '+k for k in validkeys}:calls.append('rejected bearer');return self.send(401,None)
                m=json.loads(self.rfile.read(int(self.headers['Content-Length'])));op=m['method'];calls.append(op)
                if op=='notifications/initialized':return self.send(202,None)
                if op=='initialize': result={'protocolVersion':'2025-11-25','serverInfo':{'name':'co-partner','version':'fixture'},'capabilities':{}}
                elif op=='tools/list':result={'tools':tools}
                elif op=='tools/call':
                    tool=m['params']['name'];calls.append(tool)
                    if tool=='co_partner_project_list': value={'items':[{'id':'fixture-project'}]}
                    elif tool=='co_partner_requirement_create':value={'id':'fixture-result'}
                    else:return self.send(403,None)
                    result={'isError':False,'structuredContent':{'ok':True,'result':value},'content':[]}
                else:return self.send(400,None)
                return self.send(200,{'jsonrpc':'2.0','id':m['id'],'result':result})
        class Server(http.server.ThreadingHTTPServer):
            daemon_threads=True
            def get_request(self):
                s,addr=super().get_request();s.settimeout(5);return tls.wrap_socket(s,server_side=True,do_handshake_on_connect=False),addr
        server=Server(('127.0.0.1',0),H);origin='https://127.0.0.1:'+str(server.server_port)
        ca=root/"ca.pem";cakey=root/"ca-key.pem";cert=root/"server.pem";priv=root/"server-key.pem";csr=root/"server.csr"
        root_cfg=root/"root.cnf";root_cfg.write_text("[req]\nprompt=no\ndistinguished_name=dn\nx509_extensions=ext\n[dn]\nCN=Disposable MCP test root\n[ext]\nbasicConstraints=critical,CA:TRUE,pathlen:0\nkeyUsage=critical,keyCertSign,cRLSign\nsubjectKeyIdentifier=hash\n")
        run("openssl","req","-x509","-newkey","rsa:2048","-nodes","-days","1","-sha256","-config",root_cfg,"-keyout",cakey,"-out",ca)
        run("openssl","req","-new","-newkey","rsa:2048","-nodes","-subj","/CN=127.0.0.1","-keyout",priv,"-out",csr)
        leaf_ext=root/"leaf.cnf";leaf_ext.write_text("basicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature,keyEncipherment\nextendedKeyUsage=serverAuth\nsubjectAltName=IP:127.0.0.1\nsubjectKeyIdentifier=hash\nauthorityKeyIdentifier=keyid,issuer\n")
        run("openssl","x509","-req","-in",csr,"-CA",ca,"-CAkey",cakey,"-CAcreateserial","-days","1","-sha256","-extfile",leaf_ext,"-out",cert)
        run("openssl","verify","-purpose","sslserver","-CAfile",ca,cert)
        tls=ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER);tls.load_cert_chain(cert,priv)
        threading.Thread(target=server.serve_forever,daemon=True).start();stack.callback(server.server_close);stack.callback(server.shutdown)

        binding=root/'Profile.swift';generate(binding,profile(origin,'fixture-dot'))
        with binding.open('a') as f:
            f.write('let fixtureCA = "'+base64.b64encode(run('openssl','x509','-in',ca,'-outform','DER')).decode()+'"'+chr(10))
            f.write('let fixtureBox = '+json.dumps(str(root/'isolated-fixture-store.json'))+chr(10))
        exe=root/'fixture';run('swiftc','-parse-as-library',binding,swift/'Transport.swift',swift/'Main.swift',swift/'CallIntent.swift',swift/'tests/FixtureTrust.swift',swift/'tests/FixtureStore.swift','-o',exe)
        def ticket(mode):
            i=str(uuid.uuid4());k='cpk_'+secrets.token_urlsafe(32);t='cpi_'+secrets.token_urlsafe(32);tickets[t]=(i,k,mode)
            return i,origin+'/connect#invite='+t
        def tty(cmd,answers,ok=True):
            master,slave=pty.openpty()
            def leader():
                import fcntl,termios
                os.setsid();fcntl.ioctl(0,termios.TIOCSCTTY,0)
            child=subprocess.Popen([exe,cmd],stdin=slave,stdout=slave,stderr=slave,preexec_fn=leader);os.close(slave)
            buf=b'';pos=0;end=time.monotonic()+18;result=None
            try:
                while time.monotonic()<end:
                    if select.select([master],[],[],.2)[0]:
                        try:chunk=os.read(master,16384)
                        except OSError as e:
                            if e.errno==errno.EIO:break
                            raise
                        if not chunk:break
                        buf+=chunk
                        if pos<len(answers) and answers[pos][0].encode() in buf:
                            os.write(master,answers[pos][1].encode()+bytes([10]));pos+=1
                    elif child.poll() is not None:break
                result=child.wait(timeout=5)
                assert (result==0)==ok,(cmd,result,'prompt-count',pos)
                if cmd=='re-enroll' and not ok and pos==2:assert '邀请可能已消耗'.encode() in buf and '不要自动重试'.encode() in buf and b'Rejected before mutation' not in buf
                if pos:
                    # The public response is actually echoed by the PTY, not just printed in its prompt.
                    if answers[0][1] != '\x03': assert answers[0][1].encode()+b'\r\n' in buf
                assert all(k.encode() not in buf for k in list(validkeys))
                assert raw.encode() not in buf
                if any(a.endswith('#invite=cpi_'+'a'*43) for _,a in answers):
                    assert b'HTTP 401' in buf and b'Rejected before mutation' not in buf
                if cmd=='enroll' and not ok and pos<=1 and answers and answers[0][1]!='\x03':
                    assert '登记请求未发送'.encode() in buf
                assert all(not a.startswith('https:') or a.encode() not in buf for _,a in answers)
            finally:
                if child.poll() is None:child.kill();child.wait()
                os.close(master)
        def en(cmd,confirm,link,ok=True):
            tty(cmd,[('并回车：',confirm),('不回显）：',link)],ok)
        def cli(args,data=b'',ok=True):
            p=subprocess.run([exe]+args,input=data,capture_output=True,timeout=25)
            assert (p.returncode==0)==ok,(args[0],p.stderr.decode()[:250])
            assert raw.encode() not in p.stdout+p.stderr
            return json.loads(p.stdout) if ok else None
        ident,link=ticket('ok')
        tty('enroll',[('并回车：','NOT_REGISTER')],False);assert not calls
        tty('enroll',[('并回车：','')],False);assert not calls
        tty('enroll',[('并回车：','\x03')],False);assert not calls
        en('enroll','REGISTER',raw,False);assert not calls
        en('enroll','REGISTER',origin+'/connect#invite=cpi_'+'a'*43,False)
        assert calls==['register'];calls.clear()
        en('enroll','  register  ',link);assert calls==['register','initialize','notifications/initialized','tools/list'];calls.clear()
        tty('enroll',[],False);assert not calls
        assert cli(['verify'])=={'initialize':'PASS','tools':41,'read_only':16,'project_list':'PASS','visible_projects':1,'registered_client_id':ident,'automatic_execution':False}
        assert calls==['initialize','notifications/initialized','tools/list','tools/call','co_partner_project_list']
        # Exact rolling cutover across all three actual top-level reviewed catalog shapes.
        ordinary={t['name'] for t in legacy_tools}
        for tools,server_count in [(legacy_tools,41),(core_tools,41),(extended_tools,42)]:
            info=cli(['verify'])
            assert info['tools']==41 and info['read_only']==16 and info['registered_client_id']==ident
            assert info.get('server_tools',41)==server_count
            assert info.get('owner_only_tools',[])==([OWNER_EXTENSION] if server_count==42 else [])
            allowed=cli(['tools'])
            assert len(allowed)==41 and {t['name'] for t in allowed}==ordinary
        # Recognized Owner-only extension is not an approved local operation.
        extension=next(t for t in extended_tools if t['name']==OWNER_EXTENSION)
        ext_args={k:'fixture' for k in extension['inputSchema']['required']};ext_args['idempotency_key']='fixture-idempotent-owner-01'
        ext=json.dumps({'name':OWNER_EXTENSION,'arguments':ext_args}).encode()
        before=len(calls);cli(['plan'],ext,False);cli(['read'],ext,False)
        cli(['apply','--intent','0'*64,str(int(time.time())+30),'--approval-ref','fixture-no-owner','--result',str(root/'owner-result')],ext,False)
        assert len(calls)==before and not (root/'owner-result').exists()

        # A catalog with an unknown name, altered risk or unexpected argument is not
        # accepted just because it counts 41 or 42 entries. Discovery precedes every call.
        for corruption in ['unknown','risk','property','missing','owner-risk']:
            tools=copy.deepcopy(extended_tools)
            if corruption=='unknown':tools[-1]['name']='untrusted_extra'
            elif corruption=='risk':next(t for t in tools if t['name']=='co_partner_requirement_create')['annotations']['readOnlyHint']=True
            elif corruption=='property':next(t for t in tools if t['name']=='co_partner_requirement_create')['inputSchema']['properties']['extra']={'type':'string'}
            elif corruption=='owner-risk':next(t for t in tools if t['name']==OWNER_EXTENSION)['annotations']['destructiveHint']=False
            else:tools.pop(next(i for i,t in enumerate(tools) if t['name']=='co_partner_requirement_create'))
            before=len(calls);cli(['verify'],ok=False);assert 'tools/call' not in calls[before:]

        # A current-shape intent with migrate_run cannot accidentally submit to the old
        # server. The exact legacy server is accepted for existing operations, but this
        # new optional field must be advertised before mutation.
        old_policy_tool=next(t for t in core_tools if t['name']=='co_partner_project_policy_update')
        policy_args={k:'fixture' for k in old_policy_tool['inputSchema']['required']}
        policy_args['idempotency_key']='fixture-idempotent-migration-001';policy_args['migrate_run']={'run_id':'fixture','expected_run_revision':'1'}
        new_intent=json.dumps({'name':'co_partner_project_policy_update','arguments':policy_args}).encode()
        tools=legacy_tools;planned=cli(['plan'],new_intent);before=len(calls)
        cli(['apply','--intent',planned['intent_sha256'],str(planned['expires_unix']),'--approval-ref','fixture-old-schema','--result',str(root/'old-schema-result')],new_intent,False)
        assert 'tools/call' not in calls[before:]
        tools=extended_tools
        for mode in ['mismatch','denied']:
            _,wrong=ticket(mode);en('re-enroll','REPLACE '+ident,wrong,False)
            assert cli(['verify'])['registered_client_id']==ident
        cli(['replace-key'],ok=False)
        inp=json.dumps({'name':'co_partner_requirement_create','arguments':{'project_id':'00000000-0000-4000-8000-000000000001','idempotency_key':'fixture-idempotent-001','title':'Fixture','body_markdown':'Fixture','acceptance_criteria':[{'id':'a','text':'fixture'}]}}).encode()
        count=len(calls);cli(['read'],inp,False);plan=cli(['plan'],inp);assert not plan['submitted'] and len(calls)==count
        args=['apply','--intent',plan['intent_sha256'],str(plan['expires_unix']),'--approval-ref','fixture-case','--result',str(root/'result')]
        cli(args,inp+b' ',False);assert len(calls)==count
        result=cli(args,inp);assert result['result_saved'] and calls[-1]=='co_partner_requirement_create'
        assert (root/'result').stat().st_mode & 0o777==0o600
        assert 'unexpected GET' not in calls
        newid,newlink=ticket('ok')
        en('re-enroll','REPLACE '+ident,newlink); assert cli(['verify'])['registered_client_id']==newid
        before=len(calls);cli(args[:-1]+[str(root/'no-old-plan')],inp,False);assert len(calls)==before and not (root/'no-old-plan').exists()
        for tool in tools:
            name=tool['name']; arg={k:'fixture' for k in tool['inputSchema'].get('required',[])}
            if not tool['annotations']['readOnlyHint']:arg['idempotency_key']='fixture-idempotency-001'
            payload=json.dumps({'name':name,'arguments':arg}).encode()
            if name==OWNER_EXTENSION:
                cli(['plan'],payload,False);cli(['read'],payload,False)
            elif tool['annotations']['readOnlyHint']:cli(['plan'],payload,False)
            else:
                cli(['read'],payload,False);pp=cli(['plan'],payload); assert pp['registered_client_id']==newid and not pp['submitted']
        print('PASS: local TLS registration + Bearer MCP; 41 callable tool matrix across exact legacy41/core41/extended42, Owner-only denial, schema tamper and old-shape write rejection, real enroll/re-enroll CLI, no secret output, wrong nested binding/failed discover leave old slot unchanged, old approval fails after new registration. Isolated storage model; no user Keychain touched.')
if __name__=='__main__':main()

