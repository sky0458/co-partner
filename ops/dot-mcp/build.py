"""Build a fixed-origin macOS helper; never reads a credential or installs a service."""
import argparse, base64, copy, hashlib, json, os, re, subprocess, tempfile
from pathlib import Path
from urllib.parse import urlsplit

ROOT=Path(__file__).resolve().parent
SNAP=ROOT.parents[1]/"docs/feat/sdlc-loop-foundation/20261223/mcp-stdio-tools.snapshot.json"

LEGACY_CATALOG=ROOT/"catalog-legacy-41.json"
OWNER_EXTENSION="co_partner_requirement_close_external"

def wire_catalog():
    """Compile the reviewable wire snapshot rather than treating advisory hints as permission."""
    out={}
    for t in json.loads(SNAP.read_text()):
        name=t["name"]; a=t["annotations"]; schema=t["inputSchema"]
        if name in out or type(a["readOnlyHint"]) is not bool or type(a["destructiveHint"]) is not bool or a["idempotentHint"] is not True or schema.get("additionalProperties") is not False: raise ValueError("invalid catalog")
        req=sorted(schema.get("required",[])); props=sorted(schema.get("properties",{}))
        if not a["readOnlyHint"] and ("idempotency_key" not in req or a["idempotentHint"] is not True): raise ValueError("unsupported write contract")
        out[name]={"read":a["readOnlyHint"],"required":req,"properties":props,"destructive":a["destructiveHint"]}
    return out

def catalogs():
    """Pin each reviewed wire shape without granting the Owner extension to Dot.

    Legacy production dac4784 (same shape as deployed helper 925ec817), AI-native
    c355904 (optional migrate_run), and external closure (one Owner-only extension).
    A future catalog change fails the build until explicitly reviewed.
    """
    legacy=json.loads(LEGACY_CATALOG.read_text())
    if len(legacy)!=41 or sum(v["read"] for v in legacy.values())!=16 or OWNER_EXTENSION in legacy:
        raise ValueError("legacy catalog must be the original 41/16")
    approved=copy.deepcopy(legacy)
    policy=approved["co_partner_project_policy_update"]
    if "migrate_run" in policy["properties"] or "migrate_run" in policy["required"]:
        raise ValueError("legacy catalog drift")
    policy["properties"]=sorted(policy["properties"]+["migrate_run"])
    extended=copy.deepcopy(approved)
    required=sorted(["project_id","requirement_id","expected_revision","expected_version","idempotency_key","disposition","reason","evidence_refs"])
    extended[OWNER_EXTENSION]={"read":False,"destructive":True,"required":required,
                              "properties":sorted(required+["expected_run_revision","occurred_at"])}
    if wire_catalog()!=extended:
        raise ValueError("current snapshot differs from the explicitly reviewed 42-tool catalog")
    return legacy,approved,extended

def profile(issuer,client):
    """New credentials are namespaced by both (fixed) issuer and client."""
    u=urlsplit(issuer)
    if not re.fullmatch(r"https://[a-z0-9.-]+(?::[1-9][0-9]{0,4})?",issuer) or not u.hostname or (u.port and not 0<u.port<=65535) or not re.fullmatch(r"[A-Za-z0-9_-]{1,128}",client): raise ValueError("invalid profile")
    return (issuer,client,"CoPartner.Dot.AccessKey."+hashlib.sha256((issuer+"\0"+client).encode()).hexdigest())

def generate(dst,p):
    def swift_json(value):
        data=base64.b64encode(json.dumps(value,sort_keys=True,separators=(",",":")).encode()).decode()
        return 'try! JSONSerialization.jsonObject(with: Data(base64Encoded: "'+data+'")!)'
    out='import Foundation\n'
    for k,v in zip(("issuer","clientID","keyService"),p):
        out+='let '+k+' = '+json.dumps(v)+'\n'
    legacy,approved,extended=catalogs()
    for name,value in (("legacyServerCatalog",legacy),("approvedCatalog",approved),("extendedServerCatalog",extended)):
        out+='let '+name+' = ('+swift_json(value)+') as! [String: [String: Any]]\n'
    out+='let ownerOnlyExtension = '+json.dumps(OWNER_EXTENSION)+'\n'
    dst.write_text(out)

def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--issuer",required=True);parser.add_argument("--client-profile",required=True)
    parser.add_argument("--output",required=True,type=Path)
    args=parser.parse_args()
    p=profile(args.issuer,args.client_profile)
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

