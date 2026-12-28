"""Actual native MCP + SQLite + isolated Git multi-node DAG and cross-project global lock."""
import argparse,json,os,sqlite3,subprocess,tempfile
from pathlib import Path
from mcp_stdio_smoke import Client, ADMIN, OWNER, EXECUTOR, VALIDATOR, VERIFIER, REVIEWER2, policy, key
def main():
    p=argparse.ArgumentParser();p.add_argument("binary");args=p.parse_args()
    binary=str(Path(args.binary).resolve());Client.enable_local_merge=True
    with tempfile.TemporaryDirectory(prefix="co-partner-dag-real-") as tmp:
        root=Path(tmp);db=str(root/"control.db");repo=root/"trusted";repo.mkdir(mode=0o700)
        records=root/"evidence";records.mkdir(mode=0o700);url="https://example.invalid/dag-fixture"
        def git(*argv):
            return subprocess.run(["git","-C",str(repo),*argv],check=True,capture_output=True,text=True).stdout.strip()
        def commit(message):git("-c","user.name=Fixture","-c","user.email=fixture@example.invalid","commit","-m",message);return git("rev-parse","HEAD")
        git("init","--initial-branch=main");(repo/"baseline.txt").write_text("initial");git("add","baseline.txt");base=commit("base");git("remote","add","origin",url)
        env={**os.environ,"CO_PARTNER_LOCAL_OPERATOR":"1"}
        for ident,kind in [(ADMIN,"human"),(OWNER,"human"),(VERIFIER,"human"),(EXECUTOR,"executor"),(VALIDATOR,"executor"),(REVIEWER2,"executor")]:
            subprocess.run([binary,"provision-"+kind,db,ident,"dag-fixture",ident,ident],env=env,check=True,capture_output=True)
        tick=0
        def k():
            nonlocal tick;tick+=1;return key(tick)
        def client(ident,admin=False):return Client(binary,db,ident,admin=admin,git_config=(url,str(repo)),evidence_root=records)
        def tool(c,n,params):
            r=c.tool("co_partner_"+n,params);assert r["ok"],r;return r["result"]
        pol=policy();pol["workflow"]={"independent_test":True};pol["review"]["min_distinct_approvals"]=1;pol["resource_policy"]["exclusive_keys"]=["global:shared-fixture-target"];pol["validation"]["required"][0]["allowed_sources"]=["trusted-validator"]
        projects=[]
        with client(ADMIN,True) as admin:
            for i in range(2):projects.append(tool(admin,"project_register",{"idempotency_key":k(),"slug":f"dag-{i}","name":f"dag-{i}","repository_url":url,"target_ref":"refs/heads/main","owner_principal_id":OWNER,"policy":pol})["project"]["id"])
            for ident,caps in [(EXECUTOR,["develop","review"]),(VALIDATOR,["validate"]),(REVIEWER2,["review"])]:
                tool(admin,"executor_register",{"principal_id":ident,"idempotency_key":k(),"engine":"test-engine","capabilities":caps,"enabled":True,"reason":"maintenance"})
        def plan_node(name,file,criteria,deps):
            return {"key":name,"title":name,"instructions":"Implement exact authorized path and criterion.","criterion_ids":criteria,"depends_on":deps,"required_capabilities":[],"allowed_paths":[file],"resource_keys":["global:shared-fixture-target"]}
        plan={"items":[plan_node("a","a.txt",["a"],[]),plan_node("b","b.txt",["b"],[]),plan_node("anchor","integration.txt",["int"],["a","b"])],"delivery_key":"anchor"}
        with client(OWNER) as owner:
            for project in projects:
                for ident,roles in [(EXECUTOR,["DEVELOPER","REVIEWER"]),(VALIDATOR,["VALIDATOR"]),(VERIFIER,["VERIFIER"]),(REVIEWER2,["REVIEWER"])]:
                    rev=tool(owner,"project_get",{"project_id":project})["project"]["revision"]
                    tool(owner,"project_member_set",{"project_id":project,"idempotency_key":k(),"principal_id":ident,"expected_revision":rev,"roles":roles,"enabled":True,"reason":"maintenance"})
            def activate(project,title,criteria,plan=None):
                created=tool(owner,"requirement_create",{"project_id":project,"idempotency_key":k(),"title":title,"body_markdown":"isolated synthetic DAG","acceptance_criteria":[{"id":s,"text":s} for s in criteria]})
                data={"project_id":project,"idempotency_key":k(),"expected_revision":"1","requirement_id":created["requirement"]["id"],"version":"1","base_sha":base}
                if plan:data["plan"]=plan
                return tool(owner,"requirement_activate",data)
            one=activate(projects[0],"DAG",["a","b","int"],plan)
            other=activate(projects[1],"Competing shared lock",["x"])
        ids={w["plan_key"]:w["id"] for w in one["work_items"]};project=projects[0];competing=other["work_items"][0]["id"]
        def claim(ident,project,item,phase,expect=True):
            with client(ident) as c:
                a=tool(c,"work_item_claim",{"project_id":project,"idempotency_key":k(),"work_item_id":item,"phase":phase})
                if a["claimed"]!=expect:
                    print("claim debug",item,tool(c,"work_item_get",{"project_id":project,"work_item_id":item}),a)
                assert a["claimed"]==expect,a
                return a.get("assignment"),a
        def report(a,project,sha):
            with client(EXECUTOR) as c:
                return tool(c,"execution_report",{"project_id":project,"idempotency_key":k(),"execution_id":a["execution"]["id"],"fence":a["execution"]["fence"],"outcome":"SUCCEEDED","summary":"completed","candidate_sha":sha})
        def develop(a,project,file,base_sha):
            git("checkout","--detach",base_sha);(repo/file).write_text(file);git("add",file);sha=commit(file);git("update-ref",a["workspace_spec"]["work_ref"],sha);result=report(a,project,sha);return sha,result["work_item"]["candidate_epoch"]
        def validate_review(item,sha,epoch,criteria,anchor=False):
            claim(EXECUTOR,project,item,"REVIEW",False)
            r,_=claim(REVIEWER2,project,item,"REVIEW")
            with client(REVIEWER2) as c:
                payload={"project_id":project,"idempotency_key":k(),"execution_id":r["execution"]["id"],"fence":"999","target_sha":sha,"verdict":"APPROVE","summary":"reviewed","findings":[],"resolved_finding_ids":[],"criterion_results":[{"criterion_id":ci,"conclusion":"PASS","evidence_ids":[]} for ci in criteria]}
                stale=c.tool("co_partner_review_submit",payload);assert stale["error"]["code"]=="STALE_FENCE",stale
                payload["fence"]=r["execution"]["fence"];payload["idempotency_key"]=k()
                result=tool(c,"review_submit",payload)
                assert result["work_item"]["phase"]=="VALIDATE" and result["work_item"]["state"]=="QUEUED",result
            a,_=claim(VALIDATOR,project,item,"VALIDATE")
            with client(VALIDATOR) as c:
                e=tool(c,"evidence_add",{"project_id":project,"idempotency_key":k(),"execution_id":a["execution"]["id"],"fence":a["execution"]["fence"],"kind":"TEST","source":"trusted-validator","check_key":"test","candidate_sha":sha,"conclusion":"PASS"})
                record={"repository_url":url,"project_id":project,"work_item_id":item,"candidate_sha":sha,"candidate_epoch":int(epoch),"kind":"TEST","source":"trusted-validator","check_key":"test","conclusion":"PASS","sha256":None,"provider_revision":1}
                path=records/(item+".json");path.write_text(json.dumps(record));path.chmod(0o600)
                with client(VERIFIER) as v:e=tool(v,"evidence_verify",{"project_id":project,"idempotency_key":k(),"evidence_id":e["id"],"verification":"VERIFIED","source_check_ref":item,"reason":"maintenance"})
                result=tool(c,"execution_report",{"project_id":project,"idempotency_key":k(),"execution_id":a["execution"]["id"],"fence":a["execution"]["fence"],"outcome":"SUCCEEDED","summary":"completed","candidate_sha":sha})
                assert result["work_item"]["state"]==("APPROVED" if anchor else "DONE"),result
            return e["id"]
        # No configured global authority, even a valid OWNER policy must not grant the lock.
        claim(EXECUTOR,project,ids["a"],"DEVELOP",False)
        registry=root/"resources.json"
        def configure(gen,projects):
            registry.write_text(json.dumps({"generation":gen,"resources":[{"key":"global:shared-fixture-target","projects":projects}]}));registry.chmod(0o600)
        configure(1,[project])
        os.environ["CO_PARTNER_TRUSTED_RESOURCES_FILE"]=str(registry)
        claim(EXECUTOR,projects[1],competing,"DEVELOP",False)
        old=client(EXECUTOR)
        old_req={"project_id":project,"idempotency_key":k(),"work_item_id":ids["a"],"phase":"DEVELOP"}
        original=old.tool("co_partner_work_item_claim",old_req);assert original["ok"] and original["result"]["claimed"],original
        a=original["result"]["assignment"]
        configure(2,projects)
        with client(EXECUTOR) as current:
            assert current.tool("co_partner_work_item_claim",old_req)==original
        stale=old.tool("co_partner_work_item_claim",old_req)
        assert not stale["ok"] and stale["error"]["code"]=="SERVICE_UNAVAILABLE",stale
        stale=old.tool("co_partner_execution_heartbeat",{"project_id":project,"idempotency_key":k(),"execution_id":a["execution"]["id"],"fence":a["execution"]["fence"],"heartbeat_seq":"1"})
        assert not stale["ok"] and stale["error"]["code"]=="SERVICE_UNAVAILABLE",stale
        old.close()
        with sqlite3.connect(db) as c:assert c.execute("SELECT generation FROM resource_registry").fetchone()==(2,)
        claim(EXECUTOR,projects[1],competing,"DEVELOP",False)
        a_sha,epoch=develop(a,project,"a.txt",base)
        validate_review(ids["a"],a_sha,epoch,["a"])
        claim(EXECUTOR,project,ids["anchor"],"DEVELOP",False)
        from concurrent.futures import ThreadPoolExecutor
        from threading import Barrier
        barrier=Barrier(2);keys=[k(),k()]
        def contend(pair):
            i,proj,wi=pair
            with client(EXECUTOR) as c:
                barrier.wait(timeout=10)
                return tool(c,"work_item_claim",{"project_id":proj,"idempotency_key":keys[i],"work_item_id":wi,"phase":"DEVELOP"})
        with ThreadPoolExecutor(max_workers=2) as pool:
            results=list(pool.map(contend,[(0,project,ids["b"]),(1,projects[1],competing)]))
        assert sum(r["claimed"] for r in results)==1,results
        with sqlite3.connect(db) as c:assert c.execute("SELECT COUNT(*) FROM resource_reservations WHERE resource_key='global:shared-fixture-target' AND released_at_ms IS NULL").fetchone()[0]==1
        if results[0]["claimed"]:
            b=results[0]["assignment"]
            claim(EXECUTOR,projects[1],competing,"DEVELOP",False)
            b_sha,epoch=develop(b,project,"b.txt",base)
            shared,_=claim(EXECUTOR,projects[1],competing,"DEVELOP")
            develop(shared,projects[1],"probe.txt",base)
        else:
            shared=results[1]["assignment"]
            claim(EXECUTOR,project,ids["b"],"DEVELOP",False)
            develop(shared,projects[1],"probe.txt",base)
            b,_=claim(EXECUTOR,project,ids["b"],"DEVELOP")
            b_sha,epoch=develop(b,project,"b.txt",base)
        validate_review(ids["b"],b_sha,epoch,["b"])
        anchor,_=claim(EXECUTOR,project,ids["anchor"],"DEVELOP")
        assert set(d["sha"] for d in anchor["dependency_outputs"])=={a_sha,b_sha},anchor["dependency_outputs"]
        git("checkout","--detach",base)
        for sha in [a_sha,b_sha]:git("-c","user.name=Fixture","-c","user.email=fixture@example.invalid","merge","--no-ff","-m","integrate dependency",sha)
        (repo/"integration.txt").write_text("integrated")
        git("add","integration.txt");anchor_sha=commit("anchor")
        git("update-ref",anchor["workspace_spec"]["work_ref"],anchor_sha)
        outcome=report(anchor,project,anchor_sha)
        evidence=validate_review(ids["anchor"],anchor_sha,outcome["work_item"]["candidate_epoch"],["a","b","int"],True)
        with client(OWNER) as c:
            assert git("rev-parse","refs/heads/main")==base
            d=tool(c,"delivery_prepare",{"project_id":project,"idempotency_key":k(),"run_id":one["run"]["id"],"expected_revision":"1","candidate_sha":anchor_sha,"expected_target_sha":base,"mode":"VERIFIED_MERGE","reason":"maintenance"})
        git("update-ref","refs/heads/main",anchor_sha,base)
        with client(OWNER) as c:
            result=tool(c,"delivery_confirm",{"project_id":project,"idempotency_key":k(),"delivery_id":d["id"],"expected_revision":d["revision"],"outcome":"ACCEPTED","observed_sha":anchor_sha,"evidence_ids":[evidence],"reason":"maintenance"})
            assert result["run"]["state"]=="DONE",result
        with sqlite3.connect(db) as c:
            assert c.execute("SELECT COUNT(*) FROM work_items WHERE project_id=? AND run_id=? AND state='DONE'",(project,one["run"]["id"])).fetchone()[0]==3
            assert c.execute("SELECT COUNT(*) FROM resource_reservations WHERE released_at_ms IS NULL").fetchone()[0]==0
        # An active GLOBAL reservation survives changed authorization and cannot
        # be resurrected by regrant. Only independently attested stop releases it.
        # The competing candidate must genuinely finish REVIEW before its
        # existing validation-reservation revocation regression begins.
        with client(REVIEWER2) as c:
            candidate=tool(c,"work_item_get",{"project_id":projects[1],"work_item_id":competing})["work_item"]
            r=tool(c,"work_item_claim",{"project_id":projects[1],"idempotency_key":k(),"work_item_id":competing,"phase":"REVIEW"})["assignment"]
            checked=tool(c,"review_submit",{"project_id":projects[1],"idempotency_key":k(),"execution_id":r["execution"]["id"],"fence":r["execution"]["fence"],"target_sha":candidate["candidate_sha"],"verdict":"APPROVE","summary":"Reviewed competing exact candidate","findings":[],"resolved_finding_ids":[],"criterion_results":[{"criterion_id":"x","conclusion":"PASS","evidence_ids":[]}]})
            assert checked["work_item"]["phase"]=="VALIDATE"
        old2=client(VALIDATOR)
        held_req={"project_id":projects[1],"idempotency_key":k(),"work_item_id":competing,"phase":"VALIDATE"}
        held=old2.tool("co_partner_work_item_claim",held_req)
        assert held["ok"] and held["result"]["claimed"],held
        x=held["result"]["assignment"]["execution"]
        configure(3,[project])
        with client(VALIDATOR) as denied:
            beat={"project_id":projects[1],"idempotency_key":k(),"execution_id":x["id"],"fence":x["fence"],"heartbeat_seq":"1"}
            result=denied.tool("co_partner_execution_heartbeat",beat)
            assert not result["ok"] and result["error"]["code"]=="EXECUTION_REVOKED",result
        stale=old2.tool("co_partner_execution_heartbeat",beat)
        assert not stale["ok"] and stale["error"]["code"]=="SERVICE_UNAVAILABLE",stale
        old2.close()
        with sqlite3.connect(db) as c:
            assert c.execute("SELECT state,reconciliation_state FROM executions WHERE id=?",(x["id"],)).fetchone()==("REVOKED","PENDING")
            assert c.execute("SELECT COUNT(*) FROM resource_reservations WHERE execution_id=? AND released_at_ms IS NULL",(x["id"],)).fetchone()[0]==1
        configure(4,projects)
        with client(VALIDATOR) as regrant:
            replay=regrant.tool("co_partner_work_item_claim",held_req)
            assert not replay["ok"] and replay["error"]["code"]=="EXECUTION_REVOKED",replay
        claim(VALIDATOR,projects[1],competing,"VALIDATE",False)
        with sqlite3.connect(db) as c:
            assert c.execute("SELECT COUNT(*) FROM resource_reservations WHERE execution_id=? AND released_at_ms IS NULL",(x["id"],)).fetchone()[0]==1
        with client(OWNER) as c:
            stop=tool(c,"evidence_attest",{"project_id":projects[1],"idempotency_key":k(),"run_id":other["run"]["id"],"work_item_id":competing,"execution_id":x["id"],"candidate_epoch":x["candidate_epoch"],"candidate_sha":x["candidate_sha"],"kind":"RECONCILIATION","source":"MANUAL_ATTEST","conclusion":"PASS","source_check_ref":"STOPPED","reason":"maintenance"})
            result=tool(c,"execution_reconcile",{"project_id":projects[1],"idempotency_key":k(),"execution_id":x["id"],"outcome":"STOPPED","evidence_ids":[stop["id"]],"reason":"maintenance"})
            assert result["reconciliation_state"]=="RESOLVED",result
        with sqlite3.connect(db) as c:assert c.execute("SELECT COUNT(*) FROM resource_reservations WHERE execution_id=? AND released_at_ms IS NULL",(x["id"],)).fetchone()[0]==0
        print("Generation allow→deny: live current heartbeat revoked with PENDING held lock; stale process denied; regrant no old lease resurrection or premature release; trusted STOPPED reconciliation released exact reservation.")
        print("Actual 3-node DAG: independent branch A/B each develop-review-validate DONE, exact dependency SHA merge and allowed anchor delta, stale review fence denied, final real local target DONE; two-project global lock excludes simultaneous owners/transfers; live old-generation replay+heartbeat rejected and current generation retained valid lease.")
if __name__=="__main__":main()
