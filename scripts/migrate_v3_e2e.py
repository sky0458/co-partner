#!/usr/bin/env python3
"""Exact V3 → unified candidate → restore V3 before writes; three isolated SQLite files."""
import hashlib, json, os, sqlite3, subprocess, sys, tempfile
from pathlib import Path
from mcp_stdio_smoke import ADMIN, OWNER, Client, key, policy


def preserved(path, columns=None):
    with sqlite3.connect(path) as db:
        assert db.execute("PRAGMA integrity_check").fetchall() == [("ok",)]
        assert not db.execute("PRAGMA foreign_key_check").fetchall()
        if columns is None:
            tables = [
                r[0]
                for r in db.execute("SELECT name FROM sqlite_master WHERE type='table'")
                if not r[0].startswith(("sqlite_", "_sqlx"))
            ]
            columns = {
                t: [r[1] for r in db.execute('PRAGMA table_info("' + t + '")')]
                for t in tables
            }
        dig = hashlib.sha256()
        counts = {}
        for t, names in sorted(columns.items()):
            rows = db.execute(
                "SELECT " + ",".join('"' + c + '"' for c in names) + ' FROM "' + t + '"'
            ).fetchall()
            counts[t] = len(rows)
            dig.update(t.encode())
            dig.update(
                json.dumps(
                    sorted([repr(tuple(x)) for x in rows]), ensure_ascii=False
                ).encode()
            )
        return columns, counts, dig.hexdigest()


def backup(source, dest):
    Path(dest).touch(
        mode=0o600, exist_ok=False
    )  # create privately before opening, never repair a public file afterwards
    with sqlite3.connect(source) as a, sqlite3.connect(dest) as b:
        a.backup(b)


def main():
    v3, new = map(lambda p: str(Path(p).resolve()), sys.argv[1:])
    with tempfile.TemporaryDirectory(prefix="cp-v3-compat-") as tmp:
        root = Path(tmp)
        db = root / "old.sqlite"
        bak = root / "known-good.sqlite"
        stage = root / "stage.sqlite"
        restore = root / "restored.sqlite"
        repo = root / "repo"
        repo.mkdir(mode=0o700)

        def git(*args):
            return subprocess.check_output(
                ["git", "-C", str(repo), *args], text=True, stderr=subprocess.PIPE
            ).strip()

        url = "https://example.invalid/upgrade-compat"
        git("init", "-b", "main")
        git("remote", "add", "origin", url)
        git(
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "--allow-empty",
            "-m",
            "reviewed compatibility base",
        )
        sha = git("rev-parse", "HEAD")
        for p, sub in ((ADMIN, "admin"), (OWNER, "owner")):
            subprocess.run(
                [
                    v3,
                    "provision-human",
                    str(db),
                    p,
                    "https://fixture.invalid",
                    sub,
                    sub,
                ],
                env={**os.environ, "CO_PARTNER_LOCAL_OPERATOR": "1"},
                capture_output=True,
                check=True,
            )
        with Client(v3, str(db), ADMIN, admin=True) as a:
            out = a.tool(
                "co_partner_project_register",
                {
                    "idempotency_key": key(1),
                    "slug": "migration-fixture",
                    "name": "数据保留",
                    "repository_url": url,
                    "target_ref": "refs/heads/main",
                    "owner_principal_id": OWNER,
                    "policy": policy(),
                },
            )
            assert out["ok"]
            project = out["result"]["project"]["id"]
        with Client(v3, str(db), OWNER, git_config=(url, str(repo))) as a:
            out = a.tool(
                "co_partner_requirement_create",
                {
                    "project_id": project,
                    "idempotency_key": key(2),
                    "title": "真实旧库",
                    "body_markdown": "原文",
                    "acceptance_criteria": [{"id": "a", "text": "历史保留"}],
                },
            )
            assert out["ok"]
            req = out["result"]["requirement"]["id"]
            out = a.tool(
                "co_partner_requirement_activate",
                {
                    "project_id": project,
                    "requirement_id": req,
                    "version": "1",
                    "expected_revision": "1",
                    "base_sha": sha,
                    "idempotency_key": key(3),
                },
            )
            assert out["ok"], out.get("error")
            run = out["result"]["run"]["id"]
        cols, counts, digest = preserved(db)
        assert all(
            counts[t] > 0
            for t in (
                "projects",
                "requirements",
                "requirement_versions",
                "requirement_runs",
                "work_items",
                "audit_events",
            )
        )
        backup(db, bak)
        backup(bak, stage)

        def verify(binary, path):
            with Client(binary, str(path), OWNER, git_config=(url, str(repo))) as a:
                out = a.tool(
                    "co_partner_requirement_get",
                    {"project_id": project, "requirement_id": req},
                )
                assert out["ok"]
            _, after, d = preserved(path, cols)
            assert after == counts and d == digest

        verify(new, stage)
        with sqlite3.connect(stage) as c:
            assert c.execute(
                "SELECT repository_base_json FROM requirement_runs WHERE id=?", (run,)
            ).fetchone() == (None,)
            assert c.execute(
                "SELECT max(version) FROM _sqlx_migrations WHERE success=1"
            ).fetchone() == (14,)
        backup(bak, restore)
        verify(v3, restore)
        print(
            f"PASS: real V3 nonempty project, frozen run, work items, history and audit intact across 0008–0014; SQLite integrity/FK and {len(cols)} old tables / {sum(counts.values())} rows preserved byte-for-byte by column value; independently restored V3 reopened and queried same requirement"
        )


if __name__ == "__main__":
    main()
