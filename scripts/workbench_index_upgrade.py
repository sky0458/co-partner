"""Qualify the additive workbench index from real v17; accepts binaries, never a user's DB."""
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
        source, stage, restore = (root / n for n in ("v17.db", "v18.db", "rollback.db"))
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
        assert log[-1][0] == 17 and rows[1]["identity_accounts"] == 2
        backup(source, stage)
        backup(source, restore)
        health(new, stage, env, root, outer)
        assert preserved(stage) == rows
        upgraded = structure(stage)
        assert set(upgraded) - set(schema) == {INDEX} and all(upgraded[n] == s for n,s in schema.items())
        applied = migrations(stage)
        assert applied[:-1] == log and applied[-1][0] == 18
        with sqlite3.connect(stage) as c:
            query = "SELECT requirement_id,version FROM requirement_versions WHERE project_id=? AND instr(lower(title),lower(?))>0"
            plan = c.execute("EXPLAIN QUERY PLAN " + query, ("a", "IT")).fetchall()
            assert INDEX in str(plan) and c.execute(query, ("a", "IT")).fetchall() == [("req-a",1)]
        rejected = subprocess.run([old, "serve-http", str(stage)], env=env, capture_output=True, timeout=12)
        assert rejected.returncode != 0 and b"SQLite startup/migration/health failed" in rejected.stderr
        assert preserved(stage) == rows and migrations(stage) == applied
        health(old, restore, env, root, outer)
        assert preserved(restore) == rows and structure(restore) == schema and migrations(restore) == log
        print(f"v17 -> v18 health204, v17 rejected v18, v17 restored health204; {len(rows[1])} tables / {sum(rows[1].values())} rows identical; only covering index + v18 ledger added; integrity/FK PASS")


if __name__ == "__main__":
    main(*sys.argv[1:])
