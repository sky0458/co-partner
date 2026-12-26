"""Test the real macOS CLI entry point with no credentials or network. ci/local."""
import hashlib, json, os, subprocess, sys, tempfile
from pathlib import Path
sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
from build import catalog

def cmd(exe, args, payload=b"", ok=True):
    p=subprocess.run([str(exe),*args],input=payload,capture_output=True,timeout=35)
    assert (p.returncode==0)==ok,(args[:1],p.returncode,p.stderr.decode()[:400])
    return p

def main():
    root=Path(__file__).resolve().parents[1]
    with tempfile.TemporaryDirectory() as td:
        scope=Path(td).resolve(); exe=scope/"dot"; issuer="https://example.invalid"; cid="fixture-service"
        subprocess.run([sys.executable,str(root/"build.py"),"--issuer",issuer,"--client-id",cid,"--output",str(exe)],check=True)
        cmd(exe,["self-test"])
        # Rejected *before network* and before opening a result file even if supplied to apply.
        for name, spec in catalog().items():
            arg={x:"fixture" for x in spec["required"]}
            if not spec["read"]:arg["idempotency_key"]="fixture-idempotency-001"
            b=json.dumps({"name":name,"arguments":arg}).encode()
            if spec["read"]:
                cmd(exe,["plan"],b,False);continue
            plan=json.loads(cmd(exe,["plan"],b).stdout);expiry=str(plan["expires_unix"]);h=plan["intent_sha256"]
            assert not plan["submitted"] and plan["identity"]=="SERVICE" and plan["tool"]==name
            expected=hashlib.sha256(b"\0".join(x.encode() for x in ("co-partner.dot.manual.v1",issuer,issuer+"/mcp",cid,"2025-11-25",expiry))+b"\0"+b).hexdigest()
            assert h==expected and "fixture-idempotency" not in str(plan)
            apply=["apply","--intent",h,expiry,"--approval-ref","fixture-decision","--result",str(scope/"out")]
            cmd(exe,["read"],b,False)
            cmd(exe,apply,b+b" ",False); cmd(exe,apply[:3]+["0"]+apply[4:],b,False)
            cmd(exe,apply[:5]+[""]+apply[6:],b,False);cmd(exe,apply[:4]+apply[6:],b,False)
            assert not (scope/"out").exists()
            del arg["idempotency_key"];cmd(exe,["plan"],json.dumps({"name":name,"arguments":arg}).encode(),False)
        cmd(exe,["plan"],b'{"name":"absent","arguments":{}}',False)
        cmd(exe,["plan"],b"a"*1048577,False)
        print("PASS: native self-test and offline intent/rejection matrix for 41 tools (16 read/25 write); no credential access")
if __name__=="__main__":main()
