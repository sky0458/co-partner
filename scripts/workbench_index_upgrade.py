"""Qualify the additive v18 index and v19 external closure from real v17/v18; never a user's DB."""
import runpy
import sqlite3
import subprocess
import sys
import tempfile
from pathlib import Path

import httpx
from migrate_v3_e2e import backup, preserved
from native_recovery_migration import env_for, port, temporary_https
from qualification_accounts import actors

ROOT = Path(__file__).resolve().parents[1]
INDEX = "ix_requirement_title_search_cover"


def health(binary, db, env, root, outer):
    with temporary_https(binary, db, env, root, outer) as tls:
        with httpx.Client(verify=tls, trust_env=False) as h:
            assert h.get(env["CO_PARTNER_ORIGIN"] + "/healthz").status_code == 204


def structure(db):
    with sqlite3.connect(db) as conn:
        return dict(conn.execute("SELECT name,sql FROM sqlite_schema"))


def migrations(db):
    with sqlite3.connect(db) as conn:
        return conn.execute("SELECT * FROM _sqlx_migrations ORDER BY version").fetchall()


def main(old, new):
    old, new = map(lambda p: str(Path(p).resolve()), (old, new))
    with tempfile.TemporaryDirectory(prefix="cp-0018-") as t:
        root = Path(t)
        outer = port()
        env = env_for(f"https://127.0.0.1:{outer}")
        source, stage, restore = (root / n for n in ("source.db", "v19.db", "rollback.db"))
        actors(old, source, env["CO_PARTNER_ORIGIN"], ["admin", "reader"])
        fixture = runpy.run_path(str(ROOT / "docs/feat/sdlc-loop-foundation/20261223/verify-schema-design.py"))
        with sqlite3.connect(source, isolation_level=None) as c:
            c.execute("PRAGMA foreign_keys=ON")
            c.execute("INSERT INTO principals VALUES ('human','issuer','h','HUMAN','User',1,0)")
            c.execute("INSERT INTO principals VALUES ('dev','issuer','d','EXECUTOR','Dev',1,0)")
            for key in ("a", "b"):
                fixture["project_fixture"](c, key, "req-" + key, "run-" + key, "item-" + key)
            fixture["insert_execution"](c, "lease", 1, 1)
        health(old, source, env, root, outer)
        rows, schema, log = preserved(source), structure(source), migrations(source)
        prior = log[-1][0]
        assert prior in (17,18) and rows[1]["identity_accounts"] == 2
        assert (INDEX in schema)==(prior==18)
        assert "requirement_external_closures" not in schema
        backup(source, stage)
        backup(source, restore)
        health(new, stage, env, root, outer)
        # Compare exactly the prior tables/columns, and independently prove the
        # additive closure table is empty; no prior records are rewritten.
        assert preserved(stage, rows[0]) == rows
        upgraded = structure(stage)
        additions = {
            "requirement_external_closures",
            "sqlite_autoindex_requirement_external_closures_1",
            "sqlite_autoindex_requirement_external_closures_2",
            "requirement_external_closure_no_update", "requirement_external_closure_no_delete",
        }
        if prior==17:
            additions.add(INDEX)
        assert set(upgraded) - set(schema) == additions and all(upgraded[n] == s for n,s in schema.items())
        applied = migrations(stage)
        new_versions = list(range(prior+1,20))
        assert applied[:-len(new_versions)] == log and [r[0] for r in applied[-len(new_versions):]] == new_versions
        with sqlite3.connect(stage) as c:
            assert c.execute("SELECT count(*) FROM requirement_external_closures").fetchone()==(0,)
            query = "SELECT requirement_id,version FROM requirement_versions WHERE project_id=? AND instr(lower(title),lower(?))>0"
            plan = c.execute("EXPLAIN QUERY PLAN " + query, ("a", "IT")).fetchall()
            assert INDEX in str(plan) and c.execute(query, ("a", "IT")).fetchall() == [("req-a",1)]
        rejected = subprocess.run([old, "serve-http", str(stage)], env=env, capture_output=True, timeout=12)
        assert rejected.returncode != 0 and b"SQLite startup/migration/health failed" in rejected.stderr
        assert preserved(stage, rows[0]) == rows and migrations(stage) == applied
        health(old, restore, env, root, outer)
        assert preserved(restore) == rows and structure(restore) == schema and migrations(restore) == log
        print(f"v{prior} -> v19 health204, v{prior} rejected v19, v{prior} restored health204; {len(rows[1])} tables / {sum(rows[1].values())} rows identical; only expected additive DDL {sorted(additions)} and ledger {new_versions}; integrity/FK PASS")


if __name__ == "__main__":
    main(*sys.argv[1:])
