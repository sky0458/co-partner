"""Real multi-process independent native MCP clients and wall-clock lease expiration."""
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime, timezone
from pathlib import Path
import argparse
import os
import shutil
import subprocess
import tempfile
import threading
import time

from mcp_stdio_smoke import Client, ADMIN, OWNER, EXECUTOR, key, policy


def main():
    parser=argparse.ArgumentParser()
    parser.add_argument("binary")
    args=parser.parse_args()
    os.environ["TOKIO_WORKER_THREADS"]="2"
    with tempfile.TemporaryDirectory(prefix="co-partner-real-concurrency-") as temp:
        binary=str(Path(temp)/"co-partner")
        shutil.copy2(Path(args.binary).resolve(),binary)
        db=str(Path(temp)/"concurrent.db")
        env={**os.environ,"CO_PARTNER_LOCAL_OPERATOR":"1"}
        for ident,kind,name in ((ADMIN,"human","admin"),(OWNER,"human","owner"),(EXECUTOR,"executor","executor")):
            subprocess.run([binary,"provision-"+kind,db,ident,"reaper-fixture",name,name],env=env,check=True,capture_output=True)
        repo=Path(temp)/"git"
        repo.mkdir(mode=0o700)
        def git(*commands):
            return subprocess.run(["git","-C",str(repo),*commands],check=True,capture_output=True,text=True).stdout.strip()
        git("init","--initial-branch=main")
        git("-c","user.name=Fixture","-c","user.email=fixture@example.invalid","commit","--allow-empty","-m","base")
        base=git("rev-parse","HEAD")
        url="https://example.invalid/concurrent"
        git("remote","add","origin",url)
        git_config=(url,str(repo))
        p=policy()
        p["lease"]["default_seconds"]=60
        p["resource_policy"]["exclusive_keys"]=["project:fixture-workspace"]
        projects=[]
        with Client(binary,db,ADMIN,admin=True) as admin:
            for i in range(3):
                projects.append(admin.tool("co_partner_project_register",{"idempotency_key":key(1+i),"slug":f"concurrent-{i}","name":"concurrent fixture","repository_url":url,"target_ref":"refs/heads/main","owner_principal_id":OWNER,"policy":p})["result"]["project"]["id"])
            assert admin.tool("co_partner_executor_register",{"idempotency_key":key(3),"principal_id":EXECUTOR,"engine":"test-engine","capabilities":["develop"],"enabled":True,"reason":"maintenance"})["ok"]
        project=projects[0]
        with Client(binary,db,OWNER,git_config=git_config) as owner:
            items=[]
            for i,pid in enumerate(projects):
                assert owner.tool("co_partner_project_member_set",{"project_id":pid,"principal_id":EXECUTOR,"idempotency_key":key(4+i*3),"expected_revision":"1","roles":["DEVELOPER"],"enabled":True,"reason":"maintenance"})["ok"]
                draft=owner.tool("co_partner_requirement_create",{"project_id":pid,"idempotency_key":key(5+i*3),"title":f"fixture {i}","body_markdown":"# fixture","acceptance_criteria":[{"id":"c1","text":"finish"}]})
                assert draft["ok"],draft
                run=owner.tool("co_partner_requirement_activate",{"project_id":pid,"idempotency_key":key(6+i*3),"requirement_id":draft["result"]["requirement"]["id"],"expected_revision":"1","version":"1","base_sha":base})
                assert run["ok"],run
                items.append(run["result"]["work_items"][0]["id"])
        # Fault-injection fixture: independently claimed third project/item with an
        # inconsistent persisted work state. It expires first by real clock, and
        # must not prevent later valid rows expiring; no timestamp is changed.
        with Client(binary,db,EXECUTOR,git_config=git_config) as worker:
            bad=worker.tool("co_partner_work_item_claim",{"project_id":projects[2],"idempotency_key":key(199),"work_item_id":items[2],"phase":"DEVELOP","lease_seconds":60})["result"]["assignment"]
        import sqlite3
        with sqlite3.connect(db) as fixture:
            fixture.execute("UPDATE work_items SET state='QUEUED' WHERE id=?",(items[2],))
        ready=threading.Barrier(32,timeout=60)
        def contender(i):
            c=Client(binary,db,EXECUTOR,git_config=git_config)
            crash=False
            try:
                ready.wait()
                req={"project_id":project,"idempotency_key":key(100+i),"work_item_id":items[0],"phase":"DEVELOP","lease_seconds":60}
                for _ in range(3):
                    result=c.tool("co_partner_work_item_claim",req)
                    if result["ok"]:break
                    assert result["error"]["code"]=="DB_BUSY",result
                    time.sleep(.2)
                assert result["ok"],result
                if result["result"]["claimed"]:
                    crash=True
                    c.process.kill()
                    c.process.wait(timeout=5)
                return result
            finally:
                if not crash:c.close()
        with ThreadPoolExecutor(max_workers=32) as executor:
            choices=list(executor.map(contender,range(32)))
        winners=[r["result"]["assignment"] for r in choices if r["result"]["claimed"]]
        assert len(winners)==1,len(winners)
        first=winners[0]
        with Client(binary,db,EXECUTOR,git_config=git_config) as worker:
            second=worker.tool("co_partner_work_item_claim",{"project_id":projects[1],"idempotency_key":key(200),"work_item_id":items[1],"phase":"DEVELOP","lease_seconds":60})["result"]["assignment"]
            assert second["workspace_spec"]["work_ref"]!=first["workspace_spec"]["work_ref"]
            assert second["execution"]["id"]!=first["execution"]["id"]
        assert first["effective_resource_keys"] and second["effective_resource_keys"] and first["effective_resource_keys"]!=second["effective_resource_keys"]
        import sqlite3
        with sqlite3.connect(db) as fixture:
            assert fixture.execute("SELECT COUNT(*) FROM resource_reservations WHERE released_at_ms IS NULL").fetchone()[0]==3
        # Use two actual independent Git worktrees as an executor would. Neither writes the other.
        one=Path(temp)/"worktree-a"
        two=Path(temp)/"worktree-b"
        git("worktree","add","--detach",str(one),first["workspace_spec"]["checkout_sha"])
        git("worktree","add","--detach",str(two),second["workspace_spec"]["checkout_sha"])
        (one/"only-a.txt").write_text("a")
        (two/"only-b.txt").write_text("b")
        assert not (one/"only-b.txt").exists() and not (two/"only-a.txt").exists()
        # All serving processes have exited. A winning process was forcibly killed.
        # Wait the real lease duration; no database timestamps or clock are edited.
        deadline=max(datetime.fromisoformat(a["execution"]["lease_expires_at"]) for a in (first,second))
        wait=(deadline-datetime.now(timezone.utc)).total_seconds()
        assert 0<wait<=60.1,wait
        time.sleep(wait+.1)
        with Client(binary,db,OWNER) as watcher:
            for attempt in range(8):
                snapshots=[watcher.tool("co_partner_execution_get",{"project_id":a["project"]["id"],"execution_id":a["execution"]["id"]}) for a in (first,second)]
                if all(s["ok"] and s["result"]["execution"]["state"]=="EXPIRED" and s["result"]["reconciliation_state"]=="PENDING" for s in snapshots):
                    break
                time.sleep(.5)
            else:
                raise AssertionError(snapshots)
            for a in (first,second):
                work=watcher.tool("co_partner_work_item_get",{"project_id":a["project"]["id"],"work_item_id":a["work_item"]["id"]})
                assert work["result"]["work_item"]["state"]=="BLOCKED"
                assert work["result"]["work_item"]["blocked_reason"]=="RECONCILIATION_REQUIRED"
                events=watcher.tool("co_partner_audit_list",{"project_id":a["project"]["id"],"aggregate_type":"EXECUTION","aggregate_id":a["execution"]["id"]})
                expired=[e for e in events["result"]["items"] if e["event_type"]=="LEASE_EXPIRED"]
                assert len(expired)==1 and expired[0]["actor_id"]=="00000000-0000-4000-8000-0000000000ff",expired
            anomaly=watcher.tool("co_partner_execution_get",{"project_id":projects[2],"execution_id":bad["execution"]["id"]})
            assert anomaly["result"]["execution"]["state"]=="LEASED",anomaly
            with sqlite3.connect(db) as fixture:
                assert fixture.execute("SELECT COUNT(*) FROM resource_reservations WHERE released_at_ms IS NULL").fetchone()[0]==3
                fixture.execute("UPDATE work_items SET state='RUNNING' WHERE id=?",(items[2],))
            for _ in range(8):
                repaired=watcher.tool("co_partner_execution_get",{"project_id":projects[2],"execution_id":bad["execution"]["id"]})
                if repaired["result"]["execution"]["state"]=="EXPIRED":break
                time.sleep(.5)
            else: raise AssertionError(repaired)
            with Client(binary,db,EXECUTOR,git_config=git_config) as worker:
                for a in (first,second):
                    old={"project_id":a["project"]["id"],"execution_id":a["execution"]["id"],"fence":a["execution"]["fence"]}
                    assert not worker.tool("co_partner_execution_heartbeat",{**old,"idempotency_key":key(301+items.index(a["work_item"]["id"])),"heartbeat_seq":"1"})["ok"]
                    assert not worker.tool("co_partner_execution_report",{**old,"idempotency_key":key(311+items.index(a["work_item"]["id"])),"outcome":"FAILED","summary":"late report","failure_code":"TRANSIENT"})["ok"]
                    assert not worker.tool("co_partner_evidence_add",{**old,"idempotency_key":key(321+items.index(a["work_item"]["id"])),"kind":"LOG","source":"local-log","conclusion":"INFO"})["ok"]
        with sqlite3.connect(db) as fixture:
            assert fixture.execute("SELECT COUNT(*) FROM resource_reservations WHERE released_at_ms IS NULL").fetchone()[0]==3
        print("32 simultaneous independent MCP processes: 1 real lease, 31 no-work; two actual isolated Git worktrees and work_refs distinct; one worker forcibly killed; real 60s expiry after all servers exit; restart scheduler expired both exactly once, held actual project-private resource reservations PENDING; malformed earlier row isolated until corrected; rejected old heartbeat/report/evidence")


if __name__=="__main__":
    main()
