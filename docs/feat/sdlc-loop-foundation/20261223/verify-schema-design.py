"""Native SQLite smoke/negative tests for the *design* DDL, not application tests."""
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import sqlite3
import tempfile

SCHEMA = Path(__file__).with_name("schema-design.sql").read_text(encoding="utf-8")
DIGEST = "a" * 64
SHA = "b" * 40


def connect(path):
    conn = sqlite3.connect(path, timeout=5, isolation_level=None)
    conn.execute("PRAGMA foreign_keys=ON")
    conn.execute("PRAGMA busy_timeout=5000")
    return conn


def rejected(conn, sql, args=()):
    try:
        conn.execute(sql, args)
    except sqlite3.IntegrityError:
        return
    raise AssertionError(f"Expected constraint failure: {sql}")


def project_fixture(conn, p, req, run, item):
    conn.execute("BEGIN IMMEDIATE")
    conn.execute("INSERT INTO projects VALUES (?,?,?,'https://example.test/repo','refs/heads/main',1,1,1,0,0)", (p,p,p))
    conn.execute("INSERT INTO project_policies VALUES (?,1,'{}',?,'human',0)", (p,DIGEST))
    conn.execute("INSERT INTO requirements(id,project_id,external_ref,head_version,revision,created_by,created_at_ms,updated_at_ms) VALUES (?,?,NULL,1,1,'human',0,0)", (req,p))
    conn.execute("INSERT INTO requirement_versions(project_id,requirement_id,version,title,body_markdown,acceptance_json,references_json,priority,content_sha256,created_by,created_at_ms) VALUES (?,?,1,'title','body','[]','[]',50,?,'human',0)", (p,req,DIGEST))
    conn.execute("""INSERT INTO requirement_runs
        (id,project_id,requirement_id,requirement_version,run_no,policy_version,base_sha,
         delivery_item_id,state,revision,activated_by,created_at_ms,updated_at_ms)
        VALUES (?,?,?,1,1,1,?,?,'ACTIVE',1,'human',0,0)""", (run,p,req,SHA,item))
    conn.execute("""INSERT INTO work_items
        (id,project_id,run_id,plan_key,role,title,instructions,criterion_ids_json,allowed_paths_json,
         required_capabilities_json,resource_keys_json,priority,phase,state,revision,available_at_ms,
         created_at_ms,updated_at_ms)
        VALUES (?,?,?,'anchor','ANCHOR','task','do work','[]','[]','[]','[]',50,'DEVELOP','QUEUED',1,0,0,0)""", (item,p,run))
    conn.execute("COMMIT")


def insert_execution(conn, eid, attempt, fence, item="item-a", project="a"):
    conn.execute("""INSERT INTO executions
        (id,project_id,work_item_id,phase,attempt_no,fence,principal_id,state,
         lease_duration_ms,leased_at_ms,lease_expires_at_ms,hard_deadline_ms,
         candidate_epoch,candidate_sha,work_ref)
        VALUES (?,?,?,'DEVELOP',?,?,'dev','LEASED',300000,0,300000,3600000,0,NULL,?)""",
        (eid,project,item,attempt,fence,f"refs/heads/isolated/{eid}"))


def race(path, i):
    conn = connect(path)
    try:
        conn.execute("BEGIN IMMEDIATE")
        # Demonstrate DB uniqueness under separate native connections, not a real claim implementation.
        try:
            insert_execution(conn,f"attempt-{i}",i+1,i+1)
            conn.execute("COMMIT")
            return True
        except sqlite3.IntegrityError:
            conn.execute("ROLLBACK")
            return False
    finally:
        conn.close()


def main():
    with tempfile.TemporaryDirectory() as tmp:
        path = str(Path(tmp)/"design.db")
        conn = connect(path)
        assert conn.execute("PRAGMA journal_mode=WAL").fetchone()[0] == "wal"
        conn.execute("PRAGMA synchronous=FULL")
        conn.executescript(SCHEMA)
        conn.execute("INSERT INTO principals VALUES ('human','issuer','human','HUMAN','Human',1,0)")
        conn.execute("INSERT INTO principals VALUES ('dev','issuer','dev','EXECUTOR','Dev',1,0)")
        project_fixture(conn, "a", "req-a", "run-a", "item-a")
        project_fixture(conn, "b", "req-b", "run-b", "item-b")
        rejected(conn,"INSERT INTO work_item_dependencies VALUES ('a','run-a','item-a','item-b')")
        rejected(conn,"INSERT INTO work_item_dependencies VALUES ('a','run-a','item-a','item-a')")
        rejected(conn,"UPDATE work_items SET phase='INVALID' WHERE id='item-a'")
        rejected(conn,"UPDATE work_items SET candidate_epoch=1,candidate_sha=? WHERE id='item-a'",(SHA,))
        rejected(conn,"UPDATE requirement_runs SET policy_version=999 WHERE id='run-a'")
        # External dispositions are version-bound immutable facts, not fake
        # executions. These are technical DDL rejection tests, not authorization.
        closure = """INSERT INTO requirement_external_closures
            (id,project_id,requirement_id,requirement_version,disposition,reason,evidence_refs_json,
             occurred_at_ms,recorded_at_ms,recorded_by,cancelled_run_id) VALUES (?,?,?,?,?,?,?,?,?,?,?)"""
        fact = ("closure-a","a","req-a",1,"EXTERNAL_COMPLETED","external result",
                '[{"label":"receipt","uri":"https://example.test/receipt"}]',0,1,"human",None)
        for position,bad in [
            (1,"b"),(2,"req-b"),(3,999),(4,"DONE"),(5,""),(5,"x"*4097),
            (6,"{}"),(6,"[]"),(6,"["+",".join(["{}"]*21)+"]"),
            (6,'[{"label":"'+"x"*65536+'"}]'),(7,-1),(7,2),(8,-1),(9,"absent"),(10,"run-b"),
        ]:
            changed=list(fact);changed[position]=bad
            rejected(conn,closure,changed)
        conn.execute(closure,fact)
        rejected(conn,closure,("duplicate",*fact[1:]))
        rejected(conn,"UPDATE requirement_external_closures SET reason='overwrite' WHERE id='closure-a'")
        rejected(conn,"DELETE FROM requirement_external_closures WHERE id='closure-a'")
        assert conn.execute("SELECT disposition FROM requirement_external_closures WHERE id='closure-a'").fetchone()==("EXTERNAL_COMPLETED",)
        conn.execute("INSERT INTO idempotency_receipts VALUES ('human','a','a','create','test-key',?,'{}',0,NULL)",(DIGEST,))
        rejected(conn,"INSERT INTO idempotency_receipts VALUES ('human','a','a','create','test-key',?,'{}',0,NULL)",(DIGEST,))
        with ThreadPoolExecutor(max_workers=8) as pool:
            successful = sum(pool.map(lambda i: race(path,i),range(32)))
        assert successful == 1, successful
        winner = conn.execute("SELECT id FROM executions WHERE project_id='a' AND state='LEASED'").fetchone()[0]
        conn.execute("INSERT INTO resource_reservations VALUES ('res1','a',?,'deploy-target',0,NULL,NULL)",(winner,))
        rejected(conn,"INSERT INTO resource_reservations VALUES ('res2','a',?,'deploy-target',0,NULL,NULL)",(winner,))
        insert_execution(conn,"shared-other-project",1,1,item="item-b",project="b")
        rejected(conn,"INSERT INTO resource_reservations VALUES ('res-cross','b','shared-other-project','deploy-target',0,NULL,NULL)")
        conn.execute("INSERT INTO resource_reservations VALUES ('res-distinct','b','shared-other-project','project:b:worktree',0,NULL,NULL)")

        conn.execute("UPDATE executions SET state='EXPIRED',ended_at_ms=300000,reconciliation_state='PENDING' WHERE id=?",(winner,))
        # Expiry does not release the reservation: second claim may exist only for the physical
        # attempt index test; the application domain must prevent it until reconciliation.
        insert_execution(conn, "next", 99, 99)
        rejected(conn,"INSERT INTO resource_reservations VALUES ('res3','a','next','deploy-target',300000,NULL,NULL)")
        assert conn.execute("PRAGMA foreign_key_check").fetchall()==[]
        assert conn.execute("PRAGMA integrity_check").fetchone()[0]=="ok"
        table_count=conn.execute("SELECT count(*) FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'").fetchone()[0]
        conn.close()
        reopened=connect(path)
        assert reopened.execute("SELECT count(*) FROM executions WHERE project_id='a'").fetchone()[0]==2
        assert reopened.execute("SELECT count(*) FROM idempotency_receipts").fetchone()[0]==1
        assert reopened.execute("SELECT count(*) FROM requirement_external_closures").fetchone()[0]==1
        reopened.close()
        print(f"SQLite {sqlite3.sqlite_version}: {table_count} tables; DDL/FK/CHECK/unique/reopen checks passed; 32 candidate inserts (8 workers; not real claim) -> {successful} live attempt.")


if __name__ == "__main__":
    main()
