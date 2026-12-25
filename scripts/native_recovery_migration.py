#!/usr/bin/env python3
"""Real 0012 native candidate -> 0013 recovery enrollment. Disposable, no real credentials."""
import json, os, re, secrets, sqlite3, sys, tempfile
from pathlib import Path
import pexpect

def main():
    old, new = [str(Path(x).resolve()) for x in sys.argv[1:]]
    with tempfile.TemporaryDirectory(prefix="cp-recovery-0012-") as temp:
        db=str(Path(temp)/"private.sqlite")
        env={**os.environ,"CO_PARTNER_LOCAL_OPERATOR":"1","CO_PARTNER_NATIVE_OAUTH_ORIGIN":"https://migration-recovery.example.invalid"}
        original="old-"+secrets.token_urlsafe(24);changed="changed-"+secrets.token_urlsafe(24)
        def run(binary,command,args,confirm=None,password=None,proof=None,ok=True):
            p=pexpect.spawn(binary,[command,db,*args],encoding="utf8",env=env,timeout=45)
            try:
                if confirm:
                    p.expect_exact("Type exactly "+confirm+" to confirm the inspected local action.")
                    p.sendline(confirm)
                if proof:
                    p.expect_exact("Current account password: ");p.sendline(proof)
                if password:
                    p.expect_exact("New account password (minimum 14 characters): ");p.sendline(password)
                    p.expect_exact("Repeat new account password: ");p.sendline(password)
                p.expect(pexpect.EOF);out=p.before;p.close()
                assert (p.exitstatus==0)==ok,(command,p.exitstatus)
                return out
            finally:
                if p.isalive():p.terminate(force=True)
        run(old,"oauth-init",[],"INITIALIZE NATIVE OAUTH")
        out=run(old,"oauth-enroll-admin",["oldadmin","Legacy native admin"],"ENROLL oldadmin",original)
        pid=re.search(r"Principal UUID: ([0-9a-f-]{36})",out).group(1)
        with sqlite3.connect(db) as c:
            assert c.execute("SELECT max(version) FROM _sqlx_migrations WHERE success=1").fetchone()==(12,)
            principal=c.execute("SELECT * FROM principals WHERE id=?",(pid,)).fetchone()
            account=c.execute("SELECT password_phc,is_admin,enabled FROM oauth_accounts WHERE principal_id=?",(pid,)).fetchone()
        run(new,"oauth-recover-login",["oldadmin"],ok=False)
        with sqlite3.connect(db) as c:
            assert c.execute("SELECT max(version) FROM _sqlx_migrations WHERE success=1").fetchone()==(13,)
            assert c.execute("SELECT recovery_digest,credential_checkpoint FROM oauth_accounts WHERE principal_id=?",(pid,)).fetchone()==(None,None)
        receipt=run(new,"oauth-change-password",["oldadmin"],"CHANGE PASSWORD oldadmin",changed,proof=original)
        checkpoint=re.search(r"Credential checkpoint \(non-secret, retain in independently current audit\): ([0-9a-f-]{36})",receipt).group(1)
        code=re.search(r"Recovery credential \(shown once on this private terminal; save separately\): ([\w-]{43})",receipt).group(1)
        assert original not in receipt and changed not in receipt
        with sqlite3.connect(db) as c:
            latest=c.execute("SELECT password_phc,is_admin,enabled,recovery_digest,credential_revision,credential_checkpoint FROM oauth_accounts WHERE principal_id=?",(pid,)).fetchone()
            assert latest[0]!=account[0] and latest[1:3]==account[1:3] and len(latest[3])==64 and latest[3]!=code and latest[4:]==(2,checkpoint)
            assert c.execute("SELECT * FROM principals WHERE id=?",(pid,)).fetchone()==principal
            assert c.execute("SELECT count(*) FROM project_members WHERE principal_id=?",(pid,)).fetchone()==(0,)
            assert c.execute("PRAGMA integrity_check").fetchone()==("ok",)
            assert not c.execute("PRAGMA foreign_key_check").fetchall()
        print("PASS: actual prior 0012 native admin -> additive 0013; NULL recovery fails closed, known current credential in actual TTY sets first recovery/checkpoint and rotates PHC; old UUID, issuer, subject, admin and lack of project roles preserved.")
if __name__=="__main__":main()
