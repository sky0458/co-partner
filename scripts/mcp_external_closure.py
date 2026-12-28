"""Actual MCP fixture: external disposition is an Owner fact, never platform success."""
import argparse
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import os
import sqlite3
import subprocess
import tempfile
from threading import Barrier
from mcp_stdio_smoke import Client, ADMIN, OWNER, STRANGER, EXECUTOR, VALIDATOR, policy, key

def main():
    p=argparse.ArgumentParser()
    p.add_argument("binary")
    binary=str(Path(p.parse_args().binary).resolve())
    with tempfile.TemporaryDirectory(prefix="cp-external-closure-") as tmp:
        root=Path(tmp); db=str(root/"control.db"); repo=root/"repo"; repo.mkdir(mode=0o700)
        url="https://example.invalid/external-closure-fixture"
        def git(*args):
            return subprocess.run(["git","-C",str(repo),*args],check=True,capture_output=True,text=True).stdout.strip()
        git("init","--initial-branch=main")
        git("-c","user.name=Fixture","-c","user.email=fixture@example.invalid","commit","--allow-empty","-m","base")
        base=git("rev-parse","HEAD")
        git("remote","add","origin",url)
        env={**os.environ,"CO_PARTNER_LOCAL_OPERATOR":"1"}
        for actor,kind in [(ADMIN,"human"),(OWNER,"human"),(STRANGER,"human"),(EXECUTOR,"executor"),(VALIDATOR,"human")]:
            subprocess.run([binary,"provision-"+kind,db,actor,"external-closure-fixture",actor,actor],
                           env=env,check=True,capture_output=True)
        counter=0
        def k():
            nonlocal counter
            counter+=1
            return key(counter)
        def client(actor,admin=False):
            return Client(binary,db,actor,admin=admin,git_config=(url,str(repo)))
        def tool(c,name,args,error=None):
            response=c.tool("co_partner_"+name,args)
            if error:
                assert not response["ok"] and response["error"]["code"]==error,response
                return response
            assert response["ok"],response
            return response["result"]
        with client(ADMIN,True) as admin:
            tools=admin.request("tools/list")["result"]["tools"]
            assert len(tools)==42 and sum(t["annotations"]["readOnlyHint"] for t in tools)==16
            close=next(t for t in tools if t["name"]=="co_partner_requirement_close_external")
            assert not close["annotations"]["readOnlyHint"] and close["annotations"]["destructiveHint"]
            project=tool(admin,"project_register",{"idempotency_key":k(),"slug":"external-closure-fixture",
                "name":"Fixture","repository_url":url,"target_ref":"refs/heads/main","owner_principal_id":OWNER,
                "policy":policy()})["project"]["id"]
            tool(admin,"executor_register",{"principal_id":EXECUTOR,"idempotency_key":k(),"engine":"test-engine",
                "capabilities":["develop"],"enabled":True,"reason":"maintenance"})
        with client(OWNER) as owner:
            for actor,roles in [(EXECUTOR,["DEVELOPER"]),(VALIDATOR,["EDITOR"])]:
                rev=tool(owner,"project_get",{"project_id":project})["project"]["revision"]
                tool(owner,"project_member_set",{"project_id":project,"principal_id":actor,"roles":roles,
                    "expected_revision":rev,"idempotency_key":k(),"enabled":True,"reason":"maintenance"})
        def create(c,name):
            return tool(c,"requirement_create",{"project_id":project,"idempotency_key":k(),"title":name,
                "body_markdown":"Original external closure fixture","acceptance_criteria":[{"id":"c1","text":"original"}]})
        def activate(c,r,error=None):
            return tool(c,"requirement_activate",{"project_id":project,"idempotency_key":k(),"requirement_id":r["id"],
                "version":r["head_version"],"expected_revision":r["revision"],"base_sha":base},error)
        def closure_req(r,disposition="EXTERNAL_COMPLETED",run=None):
            q={"project_id":project,"requirement_id":r["id"],"idempotency_key":k(),
               "expected_version":r["head_version"],"expected_revision":r["revision"],"disposition":disposition,
               "reason":"Owner attests external source; not platform execution",
               "evidence_refs":[{"label":"External result","uri":"https://example.invalid/results/fixture","sha256":"a"*64}]}
            if run is not None:q["expected_run_revision"]=run["revision"]
            return q
        def get(c,req,**opts):
            return tool(c,"requirement_get",{"project_id":project,"requirement_id":req,**opts})
        def close(c,q,error=None):
            return tool(c,"requirement_close_external",q,error)
        def zero_engine_facts(req,run=None):
            with sqlite3.connect(db) as conn:
                if run is None:
                    assert conn.execute("SELECT count(*) FROM requirement_runs WHERE project_id=? AND requirement_id=?",(project,req)).fetchone()==(0,)
                else:
                    assert conn.execute("SELECT state FROM requirement_runs WHERE project_id=? AND id=?",(project,run)).fetchone()==("CANCELLED",)
                    items=conn.execute("SELECT state,phase,candidate_epoch,candidate_sha,fence_seq FROM work_items WHERE project_id=? AND run_id=?",(project,run)).fetchall()
                    assert items and all(i==("CANCELLED","DEVELOP",0,None,1) for i in items),items
                    for table in ["executions","candidates","reviews","evidence"]:
                        n=conn.execute(f"SELECT count(*) FROM {table} x JOIN work_items w ON (w.project_id,w.id)=(x.project_id,x.work_item_id) WHERE w.project_id=? AND w.run_id=?",(project,run)).fetchone()[0]
                        assert n==0,(table,n)
                    assert conn.execute("SELECT count(*) FROM deliveries WHERE project_id=? AND run_id=?",(project,run)).fetchone()==(0,)
                    assert conn.execute("SELECT count(*) FROM decisions WHERE project_id=? AND run_id=?",(project,run)).fetchone()==(0,)
        expected={"EXTERNAL_COMPLETED":0,"SUPERSEDED":0}
        with client(OWNER) as owner:
            req=create(owner,"DRAFT external")["requirement"]
            q=closure_req(req)
            for actor,err in [(STRANGER,"NOT_FOUND"),(EXECUTOR,"FORBIDDEN"),(VALIDATOR,"FORBIDDEN")]:
                with client(actor) as c:close(c,q,err)
            with client(ADMIN,True) as admin:close(admin,q,"NOT_FOUND")
            invalid=[
                ({**q,"expected_version":"2"},"REVISION_CONFLICT"),
                ({**q,"expected_revision":"99"},"REVISION_CONFLICT"),
                ({**q,"expected_run_revision":"1"},"INVALID_ARGUMENT"),
                ({**q,"reason":" "},"INVALID_ARGUMENT"),
                ({**q,"evidence_refs":[]},"INVALID_ARGUMENT"),
                ({**q,"occurred_at":"9999-01-01T00:00:00Z"},"INVALID_ARGUMENT"),
                ({**q,"evidence_refs":[{"label":"x","uri":"https://user:pass@example.invalid/path","sha256":None}]},"INVALID_ARGUMENT"),
                ({**q,"evidence_refs":[{"label":"x","uri":"https://example.invalid/path?secret=x","sha256":None}]},"INVALID_ARGUMENT"),
                ({**q,"evidence_refs":[{"label":"x","uri":"https://example.invalid/path#fragment","sha256":None}]},"INVALID_ARGUMENT"),
            ]
            for bad,err in invalid:close(owner,{**bad,"idempotency_key":k()},err)
            q["occurred_at"]="2020-01-01T00:00:00Z"
            first=owner.tool("co_partner_requirement_close_external",q)
            assert first["ok"],first
            value=first["result"]; closed=value["requirement"]; fact=value["external_closure"]
            assert closed["derived_status"]=="EXTERNAL_COMPLETED" and closed["revision"]=="2"
            assert value["run"] is None and fact["cancelled_run_id"] is None and fact["recorded_by"]==OWNER
            assert fact["requirement_version"]=="1" and fact["occurred_at"]=="2020-01-01T00:00:00.000Z"
            assert fact["evidence_refs"]==q["evidence_refs"] and fact["reason"]==q["reason"]
            assert get(owner,req["id"])["external_closure"]==fact
            zero_engine_facts(req["id"])
            with client(OWNER) as resumed:
                assert resumed.tool("co_partner_requirement_close_external",q)==first
                close(resumed,{**q,"reason":"changed intent"},"IDEMPOTENCY_CONFLICT")
                close(resumed,{**q,"idempotency_key":k(),"expected_revision":closed["revision"]},"INVALID_TRANSITION")
                activate(resumed,closed,"INVALID_TRANSITION")
            expected["EXTERNAL_COMPLETED"]+=1

            # Unexecuted actual READY plan: no missing/stale run CAS, no fake DONE.
            ready=create(owner,"READY superseded")["requirement"]
            activation=activate(owner,ready)
            run=activation["run"];ready=activation["requirement"]
            q2=closure_req(ready,"SUPERSEDED",run)
            missing={k:v for k,v in q2.items() if k!="expected_run_revision"}
            close(owner,{**missing,"idempotency_key":k()},"INVALID_ARGUMENT")
            close(owner,{**q2,"idempotency_key":k(),"expected_run_revision":"99"},"REVISION_CONFLICT")
            result=close(owner,q2)
            assert result["requirement"]["derived_status"]=="SUPERSEDED"
            assert result["run"]["state"]=="CANCELLED" and result["external_closure"]["cancelled_run_id"]==run["id"]
            assert get(owner,ready["id"])["external_closure"]==result["external_closure"]
            zero_engine_facts(ready["id"],run["id"])
            activate(owner,result["requirement"],"INVALID_TRANSITION")
            expected["SUPERSEDED"]+=1

            # Original selected version remains closed after editing a new head;
            # the new version can actually start a new run.
            updated=tool(owner,"requirement_update",{"project_id":project,"requirement_id":ready["id"],
                "expected_revision":result["requirement"]["revision"],"idempotency_key":k(),
                "title":"A new version","body_markdown":"new independent work",
                "acceptance_criteria":[{"id":"c1","text":"new"}],"reason":"new version"})
            assert updated["requirement"]["head_version"]=="2" and updated["requirement"]["derived_status"]=="DRAFT"
            assert updated.get("external_closure") is None
            assert get(owner,ready["id"],version="1")["external_closure"]==result["external_closure"]
            assert get(owner,ready["id"],version="2").get("external_closure") is None
            new=activate(owner,updated["requirement"])
            assert new["run"]["requirement_version"]=="2" and new["run"]["id"]!=run["id"]
            expected["SUPERSEDED"]-=1

            # Closure is prohibited even for a real unexecuted paused plan.
            paused=activate(owner,create(owner,"PAUSED cannot close")["requirement"])
            suspended=tool(owner,"requirement_pause",{"project_id":project,"run_id":paused["run"]["id"],
                "expected_revision":paused["run"]["revision"],"idempotency_key":k(),"reason":"maintenance"})
            close(owner,closure_req(paused["requirement"],run=suspended),"INVALID_TRANSITION")
            live=activate(owner,create(owner,"CLAIMED cannot close")["requirement"])
            with client(EXECUTOR) as agent:
                claim=tool(agent,"work_item_claim",{"project_id":project,"idempotency_key":k(),
                    "work_item_id":live["work_items"][0]["id"],"phase":"DEVELOP"})
                assert claim["claimed"]
            close(owner,closure_req(live["requirement"],run=live["run"]),"INVALID_TRANSITION")
            assert get(owner,live["requirement"]["id"]).get("external_closure") is None

            # Concurrent claim vs closure: separate process connections, actual
            # writer serialization. Exactly one durable outcome may win.
            for index in range(3):
                race=activate(owner,create(owner,"RACE "+str(index))["requirement"])
                race_req=closure_req(race["requirement"],"SUPERSEDED",race["run"])
                race_claim={"project_id":project,"idempotency_key":k(),
                            "work_item_id":race["work_items"][0]["id"],"phase":"DEVELOP"}
                barrier=Barrier(2)
                def dispatch():
                    with client(EXECUTOR) as c:
                        barrier.wait(timeout=10)
                        return c.tool("co_partner_work_item_claim",race_claim)
                def settle():
                    with client(OWNER) as c:
                        barrier.wait(timeout=10)
                        return c.tool("co_partner_requirement_close_external",race_req)
                with ThreadPoolExecutor(max_workers=2) as pool:
                    one=pool.submit(dispatch); two=pool.submit(settle)
                    claimed,settled=one.result(),two.result()
                winner_claim=claimed["ok"] and claimed["result"]["claimed"]
                winner_close=settled["ok"]
                assert winner_claim != winner_close,(claimed,settled)
                if winner_close:
                    expected["SUPERSEDED"]+=1
                    zero_engine_facts(race["requirement"]["id"],race["run"]["id"])
                else:
                    assert settled["error"]["code"]=="INVALID_TRANSITION",settled
                    assert get(owner,race["requirement"]["id"]).get("external_closure") is None
            for disposition,count in expected.items():
                page=tool(owner,"requirement_list",{"project_id":project,"status":disposition})
                assert len(page["items"])==count and all(x["derived_status"]==disposition for x in page["items"]),page
            summary=tool(owner,"project_get",{"project_id":project})["status_summary"]["requirements_by_status"]
            assert summary.get("DONE",0)==0,summary
            assert all(summary.get(t,0)==n for t,n in expected.items()),(summary,expected)
            with client(STRANGER) as stranger:tool(stranger,"requirement_list",{"project_id":project},"NOT_FOUND")
        with sqlite3.connect(db) as conn:
            assert conn.execute("PRAGMA integrity_check").fetchall()==[("ok",)]
            assert conn.execute("PRAGMA foreign_key_check").fetchall()==[]
            assert conn.execute("SELECT count(*) FROM requirement_external_closures WHERE recorded_by<>?",(OWNER,)).fetchone()==(0,)
            assert conn.execute("SELECT count(*) FROM requirement_external_closures").fetchone()[0]==sum(expected.values())+1
        print("PASS: actual MCP 42 tools, OWNER-only version-bound external closure, DRAFT+READY atomic cancellation, no fake execution/delivery, CAS/replay, paused/claimed denial, concurrent claim vs closure, old history/new version lifecycle, exact status lists and summary")
if __name__=="__main__":
    main()
