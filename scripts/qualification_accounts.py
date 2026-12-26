"""Enroll ephemeral test-only humans via the real operator entry, never supply a test identity in HTTP."""
import os, re, secrets
import pexpect

def actors(binary,db,origin,names):
    env={**os.environ,"CO_PARTNER_LOCAL_OPERATOR":"1","CO_PARTNER_ORIGIN":origin}
    def invoke(args,prompt,password=None):
        p=pexpect.spawn(binary,[args[0],str(db),*args[1:]],env=env,encoding="utf-8",timeout=40)
        try:
            p.expect_exact("Type exactly "+prompt+" to confirm the inspected local action.");p.sendline(prompt)
            if password:
                p.expect_exact("New account password (minimum 14 characters): ");p.sendline(password)
                p.expect_exact("Repeat new account password: ");p.sendline(password)
            p.expect(pexpect.EOF);out=p.before;p.close()
            assert p.exitstatus==0,"isolated account enrollment failed"
            return out
        finally:
            if p.isalive():p.terminate(force=True)
    invoke(["account-init"],"INITIALIZE LOCAL IDENTITY")
    ret={}
    for name in names:
        pw=secrets.token_urlsafe(28)
        out=invoke(["account-enroll-admin" if name=="admin" else "account-enroll-human",name,name],"ENROLL "+name,pw)
        ret[name]={"id":re.search(r"Principal UUID: ([0-9a-f-]{36})",out)[1],"login":name,"password":pw}
    return ret
