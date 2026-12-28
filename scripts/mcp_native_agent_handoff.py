"""Isolated, opt-in native-agent interoperability probe; no external provider or user repo."""
from pathlib import Path
import argparse, json, os, subprocess
from mcp_stdio_smoke import Client, ADMIN, OWNER, EXECUTOR, VALIDATOR, VERIFIER, REVIEWER2, key, policy

URL="https://github.com/co-partner-fixture/native-agent-probe"
def run(cmd,**kw): return subprocess.run(cmd,check=True,capture_output=True,text=True,**kw).stdout.strip()
def git(repo,*args): return run(["git","-C",str(repo),*args])
def save(path,obj):
    path.write_text(json.dumps(obj,ensure_ascii=False,indent=2)+"\n")
    path.chmod(0o600)
def load(path): return json.loads(path.read_text())

def main():
    parser=argparse.ArgumentParser()
    parser.add_argument("binary");parser.add_argument("fixture");parser.add_argument("action",choices=["setup","dev-claim","dev-report","validate","review-claim","review-submit","finalize"])
    parser.add_argument("--verdict",choices=["APPROVE","REQUEST_CHANGES"])
    parser.add_argument("--finding");parser.add_argument("--summary",default="completed")
    args=parser.parse_args()
    root=Path(args.fixture)
    if not root.is_absolute() or not root.name.startswith("co-partner-agent-handoff-") or root.is_symlink(): raise ValueError("Dedicated absolute named fixture required")
    binary=str(Path(args.binary).resolve())
    db=str(root/"control.sqlite");repo=root/"trusted-git";dev=root/"developer";review=root/"reviewer";records=root/"trusted-records";meta=root/"metadata.json"
    Client.enable_local_merge=True
    def client(ident,admin=False,trust=True):
        return Client(binary,db,ident,admin=admin,git_config=(URL,str(repo)) if trust else None,evidence_root=records if trust else None)
    def call(c,name,data,require=True):
        result=c.tool("co_partner_"+name,data)
        with (root/"wire.jsonl").open("a") as f: f.write(json.dumps({"name":name,"args":data,"result":result},ensure_ascii=False)+"\n")
        if require: assert result["ok"],result
        return result
    if args.action=="setup":
        root.mkdir(mode=0o700);repo.mkdir(mode=0o700);records.mkdir(mode=0o700)
        git(repo,"init","--initial-branch=main")
        (repo/"src").mkdir()
        (repo/"Cargo.toml").write_text('[package]\nname="native-agent-handoff-probe"\nversion="0.1.0"\nedition="2021"\n')
        (repo/"src/lib.rs").write_text('pub fn parse_port(_input: &str) -> Option<u16> { None }\n')
        git(repo,"add",".");git(repo,"-c","user.name=Fixture","-c","user.email=fixture@example.invalid","commit","-m","baseline")
        base=git(repo,"rev-parse","HEAD")
        git(repo,"remote","add","origin",URL)
        env=os.environ.copy();env["CO_PARTNER_LOCAL_OPERATOR"]="1"
        for ident,name,kind in [(ADMIN,"fixture-admin","human"),(OWNER,"fixture-owner","human"),(VERIFIER,"fixture-verifier","human"),(EXECUTOR,"zilong-developer","executor"),(VALIDATOR,"fixture-native-validator","executor"),(REVIEWER2,"zhangfei-reviewer","executor")]:
            run([binary,"provision-"+kind,db,ident,"native-probe-only",name,name],env=env)
        p=policy();p["workflow"]={"independent_test":True};p["review"]["min_distinct_approvals"]=1;p["validation"]["required"][0]["allowed_sources"]=["trusted-validator"]
        with client(ADMIN,True) as admin:
            registered=call(admin,"project_register",{"idempotency_key":key(1),"slug":"native-probe","name":"Native Dot Interop Fixture","repository_url":URL,"target_ref":"refs/heads/main","owner_principal_id":OWNER,"policy":p})
            project=registered["result"]["project"]["id"]
            for n,ident,caps in [(2,EXECUTOR,["develop","review"]),(3,VALIDATOR,["validate"]),(4,REVIEWER2,["review"])]:
                call(admin,"executor_register",{"principal_id":ident,"idempotency_key":key(n),"engine":"test-engine","capabilities":caps,"enabled":True,"reason":"maintenance"})
        with client(OWNER) as owner:
            for n,ident,roles in [(5,EXECUTOR,["DEVELOPER","REVIEWER"]),(6,VALIDATOR,["VALIDATOR"]),(7,VERIFIER,["VERIFIER"]),(8,REVIEWER2,["REVIEWER"])]:
                current=call(owner,"project_get",{"project_id":project})["result"]["project"]["revision"]
                call(owner,"project_member_set",{"project_id":project,"principal_id":ident,"idempotency_key":key(n),"expected_revision":current,"roles":roles,"enabled":True,"reason":"maintenance"})
            req=call(owner,"requirement_create",{"project_id":project,"idempotency_key":key(9),"title":"Parse canonical TCP port text","body_markdown":"Implement parse_port(input:&str)->Option<u16>. Only canonical ASCII decimal strings 1..65535 are allowed. Reject empty, leading zero, whitespace, signs, Unicode digits, overflowing or out-of-range values. No dependencies. Write tests first, then implement.","acceptance_criteria":[{"id":"c1","text":"Canonical ASCII 1..65535 returns port; all invalid/noncanonical inputs rejected."},{"id":"c2","text":"TDD red/green evidence, no dependencies, independent review."}]})
            r=req["result"]["requirement"]
            activated=call(owner,"requirement_activate",{"project_id":project,"idempotency_key":key(10),"expected_revision":r["revision"],"requirement_id":r["id"],"version":"1","base_sha":base})
        state={"project":project,"run":activated["result"]["run"]["id"],"item":activated["result"]["work_items"][0]["id"],"base":base}
        save(meta,state);print(json.dumps(state));return
    state=load(meta);project=state["project"];item=state["item"]
    if args.action=="dev-claim":
        with client(EXECUTOR,trust=False) as c:
            denied=call(c,"work_item_claim",{"project_id":project,"idempotency_key":key(11),"work_item_id":item,"phase":"DEVELOP"})
            assert not denied["result"]["claimed"]
        claim={"project_id":project,"idempotency_key":key(12),"work_item_id":item,"phase":"DEVELOP","lease_seconds":900}
        with client(EXECUTOR) as c:
            answer=call(c,"work_item_claim",claim);assert answer["result"]["claimed"]
            a=answer["result"]["assignment"]
        with client(EXECUTOR) as c:
            assert call(c,"work_item_claim",claim)==answer
            stale=call(c,"execution_heartbeat",{"project_id":project,"idempotency_key":key(13),"execution_id":a["execution"]["id"],"fence":"999","heartbeat_seq":"1"},False)
            assert stale["error"]["code"]=="STALE_FENCE"
        run(["git","-c","protocol.file.allow=always","clone","--no-local",str(repo),str(dev)])
        git(dev,"checkout","--detach",a["workspace_spec"]["checkout_sha"])
        state["development"]=a;save(meta,state)
        print(json.dumps(a,ensure_ascii=False));return
    if args.action=="dev-report":
        a=state["development"];sha=git(dev,"rev-parse","HEAD");assert sha!=state["base"]
        assert not git(dev,"status","--porcelain")
        workref=a["workspace_spec"]["work_ref"]
        git(repo,"-c","protocol.file.allow=always","fetch","--no-tags",str(dev),sha+":"+workref)
        with client(EXECUTOR) as c:
            report={"project_id":project,"idempotency_key":key(14),"execution_id":a["execution"]["id"],"fence":a["execution"]["fence"],"outcome":"SUCCEEDED","summary":"completed","candidate_sha":sha}
            result=call(c,"execution_report",report);assert result["result"]["work_item"]["phase"]=="REVIEW"
        with client(EXECUTOR) as c: assert call(c,"execution_report",report)==result
        state["sha"]=sha;state["epoch"]=int(result["result"]["work_item"]["candidate_epoch"]);save(meta,state);print(json.dumps(result));return
    if args.action=="validate":
        sha=state["sha"]
        with client(VALIDATOR) as c:
            a=call(c,"work_item_claim",{"project_id":project,"idempotency_key":key(15),"work_item_id":item,"phase":"VALIDATE","lease_seconds":900})["result"]["assignment"]
            independent=root/"validation"
            run(["git","-c","protocol.file.allow=always","clone","--no-local",str(repo),str(independent)])
            git(independent,"checkout","--detach",sha)
            result=subprocess.run(["cargo","test","--offline"],cwd=independent,capture_output=True,text=True)
            (root/"validator.log").write_text(result.stdout+result.stderr);assert result.returncode==0
            ev=call(c,"evidence_add",{"project_id":project,"idempotency_key":key(16),"execution_id":a["execution"]["id"],"fence":a["execution"]["fence"],"kind":"TEST","source":"trusted-validator","check_key":"test","candidate_sha":sha,"conclusion":"PASS"})
            record={"repository_url":URL,"project_id":project,"work_item_id":item,"candidate_sha":sha,"candidate_epoch":state["epoch"],"kind":"TEST","source":"trusted-validator","check_key":"test","conclusion":"PASS","sha256":None,"provider_revision":1}
            save(records/"native-validation.json",record)
            with client(VERIFIER) as v:
                verified=call(v,"evidence_verify",{"project_id":project,"idempotency_key":key(17),"evidence_id":ev["result"]["id"],"verification":"VERIFIED","source_check_ref":"native-validation","reason":"maintenance"})
            call(c,"execution_report",{"project_id":project,"idempotency_key":key(18),"execution_id":a["execution"]["id"],"fence":a["execution"]["fence"],"outcome":"SUCCEEDED","summary":"completed","candidate_sha":sha})
        with client(EXECUTOR) as c:
            deny=call(c,"work_item_claim",{"project_id":project,"idempotency_key":key(19),"work_item_id":item,"phase":"REVIEW"})
            assert not deny["result"]["claimed"]
        state["evidence_id"]=verified["result"]["id"];save(meta,state);print(json.dumps(verified));return
    if args.action=="review-claim":
        with client(REVIEWER2) as c:
            result=call(c,"work_item_claim",{"project_id":project,"idempotency_key":key(20),"work_item_id":item,"phase":"REVIEW","lease_seconds":900})
            assert result["result"]["claimed"];a=result["result"]["assignment"]
        run(["git","-c","protocol.file.allow=always","clone","--no-local",str(repo),str(review)])
        git(review,"checkout","--detach",state["sha"])
        state["review"]=a;save(meta,state);print(json.dumps(a,ensure_ascii=False));return
    if args.action=="review-submit":
        if args.verdict is None:raise ValueError("Independent assessment verdict required")
        a=state["review"];approved=args.verdict=="APPROVE"
        if not approved and not args.finding:raise ValueError("Actual finding required")
        import hashlib
        findings=[] if approved else [{"severity":"HIGH","fingerprint":hashlib.sha256(args.finding.encode()).hexdigest(),"location":"src/lib.rs","description":args.finding}]
        with client(REVIEWER2) as c:
            result=call(c,"review_submit",{"project_id":project,"idempotency_key":key(21),"execution_id":a["execution"]["id"],"fence":a["execution"]["fence"],"target_sha":state["sha"],"verdict":args.verdict,"summary":args.summary,"findings":findings,"resolved_finding_ids":[],"criterion_results":[{"criterion_id":ci,"conclusion":"PASS" if approved else "FAIL","evidence_ids":[]} for ci in ["c1","c2"]]})
        assert result["result"]["work_item"]["phase"]==("VALIDATE" if approved else "DEVELOP"),result
        save(root/"review-receipt.json",result);print(json.dumps(result));return
    if args.action=="finalize":
        request={"project_id":project,"idempotency_key":key(22),"run_id":state["run"],"expected_revision":"1","candidate_sha":state["sha"],"expected_target_sha":state["base"],"mode":"VERIFIED_MERGE","reason":"maintenance"}
        with client(OWNER) as c:
            intent=call(c,"delivery_prepare",request)
        # All server processes are now closed. Only this isolated test repo is changed.
        git(repo,"update-ref","refs/heads/main",state["sha"],state["base"])
        with client(OWNER) as c:
            confirm={"project_id":project,"idempotency_key":key(23),"delivery_id":intent["result"]["id"],"expected_revision":intent["result"]["revision"],"outcome":"ACCEPTED","observed_sha":state["sha"],"evidence_ids":[state["evidence_id"]],"reason":"maintenance"}
            result=call(c,"delivery_confirm",confirm);assert result["result"]["run"]["state"]=="DONE"
            audit=call(c,"audit_list",{"project_id":project,"limit":100})
        with client(OWNER) as c:assert call(c,"delivery_confirm",confirm)==result
        save(root/"final-receipt.json",result);save(root/"audit.json",audit);print(json.dumps(result));return
if __name__=="__main__":main()
