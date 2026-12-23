"""Actual SQLite/MCP business transaction pre-commit hard-kill, isolated fault-injection fixture."""
import argparse,os,sqlite3,subprocess,tempfile,time,threading
from pathlib import Path
from mcp_stdio_smoke import Client,ADMIN,OWNER,policy,key
def cpu_ticks(pid):
    # Linux /proc process stat; only this newly-created isolated service process.
    tail=Path(f"/proc/{pid}/stat").read_text().rsplit(")",1)[1].split()
    return int(tail[11])+int(tail[12])
def main():
    p=argparse.ArgumentParser();p.add_argument("binary");args=p.parse_args()
    binary=str(Path(args.binary).resolve())
    with tempfile.TemporaryDirectory(prefix="co-partner-precommit-") as tmp:
        db=str(Path(tmp)/"control.sqlite")
        env={**os.environ,"CO_PARTNER_LOCAL_OPERATOR":"1"}
        for ident in (ADMIN,OWNER):
            subprocess.run([binary,"provision-human",db,ident,"precommit-fixture",ident,ident],env=env,check=True,capture_output=True)
        with Client(binary,db,ADMIN,admin=True) as admin:
            project=admin.tool("co_partner_project_register",{"idempotency_key":key(1),"slug":"precommit","name":"precommit","repository_url":"https://example.invalid/precommit","target_ref":"refs/heads/main","owner_principal_id":OWNER,"policy":policy()})["result"]["project"]["id"]
        victim=Client(binary,db,OWNER)
        pid=victim.process.pid
        # Test-only temporary trigger after the business writes at the audit boundary.
        # Install after normal startup fingerprint check; never put this trigger in a
        # shipping schema. The recursive CTE deliberately extends the transaction.
        with sqlite3.connect(db) as setup:
            setup.execute("""CREATE TRIGGER fixture_precommit_delay AFTER INSERT ON audit_events
                WHEN NEW.event_type='REQUIREMENT_CREATED'
                BEGIN SELECT sum(n) FROM (WITH RECURSIVE slow(n) AS
                (SELECT 1 UNION ALL SELECT n+1 FROM slow WHERE n<100000000) SELECT n FROM slow); END""")
        request={"project_id":project,"idempotency_key":key(2),"title":"Uncommitted business writes","body_markdown":"fixture only","acceptance_criteria":[{"id":"c","text":"Atomic rollback"}]}
        initial=cpu_ticks(pid);errors=[]
        def call():
            try:victim.tool("co_partner_requirement_create",request)
            except BaseException as e:errors.append(type(e).__name__)
        worker=threading.Thread(target=call,daemon=True);worker.start()
        caught=False
        deadline=time.monotonic()+10
        with sqlite3.connect(db,timeout=0,isolation_level=None) as observer:
            while time.monotonic()<deadline:
                busy=False
                try:
                    observer.execute("BEGIN IMMEDIATE");observer.execute("ROLLBACK")
                except sqlite3.OperationalError as exc:
                    assert "locked" in str(exc),exc;busy=True
                # The target handler is CPU-active in the deliberate SQL trigger with
                # a live SQLite writer. No other expensive activity is in this server.
                if busy and cpu_ticks(pid)-initial>=10:
                    assert observer.execute("SELECT COUNT(*) FROM requirements").fetchone()==(0,)
                    victim.process.kill();victim.process.wait(timeout=5);caught=True;break
                time.sleep(.005)
        assert caught,"Failed to reach actual SQL audit-boundary writer before killing"
        worker.join(timeout=5)
        assert errors and victim.process.returncode!=0,errors
        # SQLite must roll back every uncommitted application write (not just receipt).
        with sqlite3.connect(db) as check:
            for table in ("requirements","requirement_versions"):
                assert check.execute("SELECT COUNT(*) FROM "+table).fetchone()==(0,),table
            assert check.execute("SELECT COUNT(*) FROM audit_events WHERE event_type='REQUIREMENT_CREATED'").fetchone()==(0,)
            assert check.execute("SELECT COUNT(*) FROM idempotency_receipts WHERE idempotency_key=?",(request["idempotency_key"],)).fetchone()==(0,)
            check.execute("DROP TRIGGER fixture_precommit_delay")
        # Reopen passes full fingerprint; retry same request creates exactly one version,
        # audit and receipt as no original transaction was committed.
        with Client(binary,db,OWNER) as resumed:
            response=resumed.tool("co_partner_requirement_create",request);assert response["ok"],response
            assert resumed.tool("co_partner_requirement_create",request)==response
        with sqlite3.connect(db) as check:
            for table in ("requirements","requirement_versions"):
                assert check.execute("SELECT COUNT(*) FROM "+table).fetchone()==(1,),table
            assert check.execute("SELECT COUNT(*) FROM audit_events WHERE event_type='REQUIREMENT_CREATED'").fetchone()==(1,)
            assert check.execute("SELECT COUNT(*) FROM idempotency_receipts WHERE idempotency_key=?",(request["idempotency_key"],)).fetchone()==(1,)
        print("Actual native business process killed holding SQLite audit-trigger writer; requirement/version/audit/receipt all rollback; remove test trigger, verified reopen and exact same-key retry creates all exactly once.")
if __name__=="__main__":main()
