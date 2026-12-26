"""Build a fixed-origin macOS helper; never reads a credential or installs a service."""
import argparse, base64, hashlib, json, os, re, subprocess, tempfile
from pathlib import Path
from urllib.parse import urlsplit

ROOT=Path(__file__).resolve().parent
SNAP=ROOT.parents[1]/"docs/feat/sdlc-loop-foundation/20261223/mcp-stdio-tools.snapshot.json"

def catalog():
    """Compile the reviewable wire snapshot rather than treating advisory hints as permission."""
    out={}
    for t in json.loads(SNAP.read_text()):
        name=t["name"]; a=t["annotations"]; schema=t["inputSchema"]
        if name in out or type(a["readOnlyHint"]) is not bool: raise ValueError("invalid catalog")
        req=sorted(schema.get("required",[])); props=sorted(schema.get("properties",{}))
        if not a["readOnlyHint"] and ("idempotency_key" not in req or a["idempotentHint"] is not True): raise ValueError("unsupported write contract")
        out[name]={"read":a["readOnlyHint"],"required":req,"properties":props,"destructive":a["destructiveHint"]}
    return out

def profile(issuer,client):
    """New credentials are namespaced by both (fixed) issuer and client."""
    u=urlsplit(issuer)
    if not re.fullmatch(r"https://[a-z0-9.-]+(?::[1-9][0-9]{0,4})?",issuer) or not u.hostname or (u.port and not 0<u.port<=65535) or not re.fullmatch(r"[A-Za-z0-9_-]{1,128}",client): raise ValueError("invalid profile")
    return (issuer,client,"CoPartner.Dot."+hashlib.sha256((issuer+"\0"+client).encode()).hexdigest())

def verified_legacy(path, expected):
    """Hash and parse one immutable read, never a second read of a replaceable path."""
    source=path.read_bytes()
    if not re.fullmatch(r"[0-9a-f]{64}",expected) or hashlib.sha256(source).hexdigest()!=expected:
        raise ValueError("previous source SHA mismatch")
    raw=source.decode("utf-8")
    values=[]
    for name in ["issuer","clientID","keyService"]:
        found=re.findall(r'^let '+name+r' = "([^"\n]+)"$',raw,re.M)
        if len(found)!=1:raise ValueError("unrecognized previous source")
        values.append(found[0])
    profile(*values[:2])
    if values[2]!="CoPartner.native-oauth."+values[1]: raise ValueError("unrecognized previous binding")
    return tuple(values)

def generate(dst,p):
    def swift_json(value):
        data=base64.b64encode(json.dumps(value,sort_keys=True,separators=(",",":")).encode()).decode()
        return 'try! JSONSerialization.jsonObject(with: Data(base64Encoded: "'+data+'")!)'
    out='import Foundation\n'
    for k,v in zip(("issuer","clientID","keyService"),p):
        out+='let '+k+' = '+json.dumps(v)+'\n'
    out+='let approvedCatalog = ('+swift_json(catalog())+') as! [String: [String: Any]]\n'
    dst.write_text(out)

def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--issuer");parser.add_argument("--client-id")
    parser.add_argument("--legacy-source",type=Path);parser.add_argument("--verified-source-sha256")
    parser.add_argument("--output",required=True,type=Path)
    args=parser.parse_args()
    if args.legacy_source:
        if args.issuer or args.client_id or not args.verified_source_sha256:parser.error("trusted previous source SHA required; issuer overrides forbidden")
        try:p=verified_legacy(args.legacy_source,args.verified_source_sha256)
        except ValueError as e:parser.error(str(e))
    elif args.issuer and args.client_id and not args.verified_source_sha256:p=profile(args.issuer,args.client_id)
    else:parser.error("select exactly one pinned profile")
    if args.output.exists():parser.error("build to a new path, not over the installed binary")
    with tempfile.TemporaryDirectory() as tmp:
        binding=Path(tmp)/"Profile.swift";generate(binding,p)
        exe=Path(tmp)/"copartner-dot"
        subprocess.run(["swiftc","-parse-as-library","-O",str(binding),*[str(x) for x in sorted(ROOT.glob("*.swift"))],"-o",str(exe)],check=True)
        # Only create a new output, never replace a prior executable through a symlink.
        import shutil
        with exe.open("rb") as src, args.output.open("xb") as dst:shutil.copyfileobj(src,dst)
        args.output.chmod(0o700)
if __name__=="__main__":main()
