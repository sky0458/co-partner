"""Repeatable isolated SQLite list-query scale check; no production database or network."""
import argparse
from pathlib import Path
import re
import sqlite3
import statistics
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
SOURCE = ROOT / "src/repository/transaction/requirement.rs"
MIGRATIONS = ROOT / "migrations/sqlite"


def actual_requirement_query():
    src = SOURCE.read_text()
    # Extract the static SQL that the Rust repository actually uses; no client SQL.
    constants = {key: re.search(r'const '+key+r'\s*:\s*&str\s*=\s*"([^"]+)"', src).group(1)
                 for key in ("REQUIREMENT_COLUMNS", "REQUIREMENT_UPDATED")}
    query = re.search(r'format!\("(SELECT \{REQUIREMENT_COLUMNS\},\{REQUIREMENT_UPDATED\} AS updated_at_ms FROM requirements r JOIN requirement_versions[^"]+)"\)', src).group(1)
    for name, value in constants.items():
        query = query.replace("{"+name+"}",value)
    return query


def measure(conn, sql, params, rounds):
    plan = [r[3] for r in conn.execute("EXPLAIN QUERY PLAN "+sql, params)]
    for _ in range(3):
        assert len(conn.execute(sql,params).fetchall()) == 50
    times = []
    for _ in range(rounds):
        t = time.perf_counter_ns()
        rows = conn.execute(sql,params).fetchall()
        times.append((time.perf_counter_ns()-t)/1e6)
        assert len(rows)==50
    return {"p50_ms":round(statistics.median(times),3),"p95_ms":round(sorted(times)[int((len(times)-1)*.95)],3),"plan":plan}


def main():
    parser=argparse.ArgumentParser()
    parser.add_argument("--rows",type=int,default=50000)
    parser.add_argument("--rounds",type=int,default=50)
    parser.add_argument("--binary")
    args=parser.parse_args()
    assert 1000<=args.rows<=250000 and 10<=args.rounds<=200
    with tempfile.TemporaryDirectory(prefix="co-partner-keyset-") as temp:
        conn=sqlite3.connect(Path(temp)/"scale.db")
        conn.execute("PRAGMA foreign_keys=ON")
        migrations=sorted(MIGRATIONS.glob("[0-9]*_*.sql"))
        baseline=[p for p in migrations if not p.name.startswith("0005_")]
        conn.executescript("\n".join(p.read_text() for p in baseline))
        conn.execute("BEGIN")
        conn.execute("INSERT INTO principals VALUES('owner','fixture','owner','HUMAN','fixture',1,1)")
        conn.execute("INSERT INTO projects VALUES('project','fixture','fixture','https://example.invalid/repo','refs/heads/main',1,1,1,1,1)")
        conn.execute("INSERT INTO project_policies VALUES('project',1,'{}',?,'owner',1)",("0"*64,))
        conn.executemany("INSERT INTO requirements(id,project_id,external_ref,head_version,revision,created_by,created_at_ms,updated_at_ms) VALUES(?,'project',NULL,1,1,'owner',?,?)",((f"r{i:09d}",i,i) for i in range(args.rows)))
        conn.executemany("INSERT INTO requirement_versions(project_id,requirement_id,version,title,body_markdown,acceptance_json,references_json,priority,content_sha256,created_by,created_at_ms) VALUES('project',?,1,'fixture','x','[]','[]',50,?,'owner',?)",((f"r{i:09d}","0"*64,i) for i in range(args.rows)))
        conn.commit()
        assert not conn.execute("PRAGMA foreign_key_check").fetchall()
        sql=actual_requirement_query()
        midpoint=args.rows//2
        params=("project",None,None,None,None,None,None,None,None,midpoint,f"r{midpoint:09d}",50)
        before=measure(conn,sql,params,args.rounds)
        conn.executescript(next(p for p in migrations if p.name.startswith("0005_")).read_text())
        after=measure(conn,sql,params,args.rounds)
        assert any("ix_requirement_page" in s for s in after["plan"]),after
        assert not any("TEMP B-TREE FOR ORDER BY" in s and "RIGHT PART" not in s for s in after["plan"]),after
        print({"sqlite":sqlite3.sqlite_version,"rows":args.rows,"rounds":args.rounds,"before":before,"after":after})
        conn.close()
        if args.binary:
            import os, subprocess, uuid
            from mcp_stdio_smoke import Client, ADMIN, OWNER, policy, key
            binary=str(Path(args.binary).resolve())
            db=str(Path(temp)/"native.db")
            env={**os.environ,"CO_PARTNER_LOCAL_OPERATOR":"1"}
            for identity, name in ((ADMIN,"admin"),(OWNER,"owner")):
                subprocess.run([binary,"provision-human",db,identity,"scale-issuer",name,name],env=env,check=True,capture_output=True)
            with Client(binary,db,ADMIN,admin=True) as admin:
                project=admin.tool("co_partner_project_register",{"idempotency_key":key(1),"slug":"scale","name":"scale fixture","repository_url":"https://example.invalid/scale","target_ref":"refs/heads/main","owner_principal_id":OWNER,"policy":policy()})["result"]["project"]["id"]
            ids=[str(uuid.uuid5(uuid.NAMESPACE_URL,f"scale-fixture-{i}")) for i in range(args.rows)]
            with sqlite3.connect(db) as native:
                native.execute("PRAGMA foreign_keys=ON")
                native.execute("BEGIN")
                native.executemany("INSERT INTO requirements(id,project_id,external_ref,head_version,revision,created_by,created_at_ms,updated_at_ms) VALUES(?,?,NULL,1,1,?,?,?)",((id,project,OWNER,i,i) for i,id in enumerate(ids)))
                native.executemany("INSERT INTO requirement_versions(project_id,requirement_id,version,title,body_markdown,acceptance_json,references_json,priority,content_sha256,created_by,created_at_ms) VALUES(?,?,1,'fixture','x','[]','[]',50,?,?,?)",((project,id,"0"*64,OWNER,i) for i,id in enumerate(ids)))
                assert not native.execute("PRAGMA foreign_key_check").fetchall()
            with Client(binary,db,OWNER) as client:
                params={"project_id":project,"limit":50,"status":"DRAFT"}
                for _ in range(3):
                    assert len(client.tool("co_partner_requirement_list",params)["result"]["items"])==50
                times=[]
                for _ in range(args.rounds):
                    t=time.perf_counter_ns()
                    response=client.tool("co_partner_requirement_list",params)
                    times.append((time.perf_counter_ns()-t)/1e6)
                    assert response["ok"] and len(response["result"]["items"])==50
                print({"native_RMCP_SQLx_first_page_rows":args.rows,"rounds":len(times),"p50_ms":round(statistics.median(times),3),"p95_ms":round(sorted(times)[int((len(times)-1)*.95)],3)})


if __name__=="__main__":
    main()
