"""Real MCP JSON-RPC subprocess interoperability; only an isolated SQLite file."""
from pathlib import Path
import argparse
import hashlib
import sqlite3
import json
import os
import queue
import subprocess
import tempfile
import threading

ADMIN = "00000000-0000-4000-8000-000000000001"
OWNER = "00000000-0000-4000-8000-000000000002"
STRANGER = "00000000-0000-4000-8000-000000000003"
EXECUTOR = "00000000-0000-4000-8000-000000000005"
VALIDATOR = "00000000-0000-4000-8000-000000000006"
VERIFIER = "00000000-0000-4000-8000-000000000007"
FIXER = "00000000-0000-4000-8000-000000000008"
REVIEWER2 = "00000000-0000-4000-8000-000000000009"
SNAPSHOT = Path(__file__).resolve().parents[1] / "docs/feat/sdlc-loop-foundation/20261223/mcp-stdio-tools.snapshot.json"
TOOLS = {"co_partner_project_register", "co_partner_project_get", "co_partner_requirement_create",
         "co_partner_requirement_update", "co_partner_requirement_get", "co_partner_requirement_close_external",
         "co_partner_project_policy_update", "co_partner_project_set_enabled", "co_partner_requirement_activate", "co_partner_executor_register", "co_partner_project_member_set", "co_partner_work_item_claim", "co_partner_execution_heartbeat", "co_partner_execution_report", "co_partner_evidence_add", "co_partner_evidence_verify", "co_partner_review_submit","co_partner_delivery_prepare","co_partner_delivery_confirm","co_partner_evidence_attest","co_partner_project_list","co_partner_delivery_get","co_partner_evidence_list","co_partner_execution_list","co_partner_requirement_pause","co_partner_requirement_resume","co_partner_requirement_cancel","co_partner_work_item_pause","co_partner_work_item_resume","co_partner_work_item_cancel","co_partner_execution_reconcile","co_partner_decision_resolve","co_partner_decision_list","co_partner_executor_list","co_partner_requirement_list","co_partner_requirement_history","co_partner_work_item_list","co_partner_work_item_get","co_partner_execution_get","co_partner_review_list","co_partner_finding_list","co_partner_audit_list"}

class Client:
    validators = {}
    enable_local_merge = False
    extended_review = False
    def __init__(self, binary, db, identity, admin=False, git_config=None, evidence_root=None):
        env = os.environ.copy()
        env.update(CO_PARTNER_LOCAL_STDIO="1", CO_PARTNER_PRINCIPAL_ID=identity,
                   CO_PARTNER_LOCAL_ADMIN="1" if admin else "0")
        if git_config: env.update(CO_PARTNER_TRUSTED_GIT_URL=git_config[0],CO_PARTNER_TRUSTED_GIT_CHECKOUT=git_config[1])
        else:
            env.pop("CO_PARTNER_TRUSTED_GIT_URL",None)
            env.pop("CO_PARTNER_TRUSTED_GIT_CHECKOUT",None)
        if self.enable_local_merge and git_config: env["CO_PARTNER_LOCAL_VERIFIED_MERGE"]="1"
        else: env.pop("CO_PARTNER_LOCAL_VERIFIED_MERGE",None)
        if evidence_root: env["CO_PARTNER_TRUSTED_EVIDENCE_ROOT"]=str(evidence_root)
        else: env.pop("CO_PARTNER_TRUSTED_EVIDENCE_ROOT",None)
        self.process = subprocess.Popen([binary, "serve-stdio", db], env=env,
                                        stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                        stderr=subprocess.PIPE, text=True, encoding="utf-8")
        self.responses = queue.Queue()
        self.ids = 0
        threading.Thread(target=self._read, daemon=True).start()
        initialized = self.request("initialize", {"protocolVersion": "2025-11-25",
            "capabilities": {}, "clientInfo": {"name":"independent-python-wire-probe","version":"1"}})
        assert initialized["result"]["serverInfo"]["name"] == "co-partner", initialized
        assert initialized["result"]["protocolVersion"] == "2025-11-25", initialized
        self.send({"jsonrpc":"2.0","method":"notifications/initialized"})
    def _read(self):
        for line in self.process.stdout:
            try:
                self.responses.put(json.loads(line))
            except json.JSONDecodeError:
                self.responses.put({"unexpected_stdout":line})
        self.responses.put({"eof":True})
    def send(self, msg):
        self.process.stdin.write(json.dumps(msg, ensure_ascii=False) + "\n")
        self.process.stdin.flush()
    def request(self, method, params=None):
        self.ids += 1
        msg={"jsonrpc":"2.0","id":self.ids,"method":method}
        if params is not None: msg["params"]=params
        self.send(msg)
        while True:
            response=self.responses.get(timeout=15)
            assert not ("unexpected_stdout" in response or "eof" in response), response
            if response.get("id")==self.ids:
                return response
    def tool(self, name, args):
        response=self.request("tools/call",{"name": name, "arguments":args})
        assert "result" in response,response
        result=response["result"]
        envelope=result["structuredContent"]
        assert result["isError"] != envelope["ok"]
        assert json.loads(result["content"][0]["text"])==envelope
        assert envelope["api_version"]=="1" and envelope["request_id"] and envelope["server_time"]
        if name in self.validators: self.validators[name].validate(envelope)
        return envelope
    def close(self):
        self.process.stdin.close()
        try:
            self.process.wait(timeout=10)
        except subprocess.TimeoutExpired:
            self.process.kill()
            self.process.wait()
            raise
        assert self.process.returncode==0,self.process.stderr.read()
    def __enter__(self): return self
    def __exit__(self,*_): self.close()

def key(n): return "wire-test-"+str(n).zfill(20)

def policy():
    return {
        "allowed_engines":["test-engine","human-review"] if getattr(Client,"human_browser",False) or getattr(Client,"delivery_caps",False) else ["test-engine"],"allowed_capabilities":["develop","validate","review"]+(["deliver"] if getattr(Client,"delivery_caps",False) else []),
        "allowed_paths":["**"],"max_parallel_executions":3,"max_attempts_per_phase":12 if Client.enable_local_merge or Client.extended_review else 8,
        "max_failed_attempts_per_item":10,
        "lease":{"default_seconds":60 if getattr(Client,"human_browser",False) else 300,"min_seconds":60,"max_seconds":900,"hard_deadline_seconds":3600},
        "retry":{"base_seconds":1 if getattr(Client,"human_browser",False) else 10,"max_seconds":3 if getattr(Client,"human_browser",False) else 300,"max_reconciliation_seconds":1800},
        "validation":{"required":[{"check_key":"test","kind":"TEST","allowed_sources":["trusted-validator","trusted-secondary"]}]},
        "review":{"min_distinct_approvals":2,"blocking_severities":["BLOCKER","HIGH"],"independent":True},
        "delivery":{"allowed_modes":["MANUAL_ACCEPT","VERIFIED_MERGE"] if Client.enable_local_merge else ["MANUAL_ACCEPT"],"require_owner_authorization":True},
        "resource_policy":{"require_isolated_worktree":True,"exclusive_keys":[]}
    }

def legacy_fixture_policy(db, project, version):
    """Recreate a pre-workflow immutable policy row in an isolated test DB.
    Never used as a production API or on an already-executed workflow.
    Preserve the frozen old order for large legacy regression suites.
    """
    with sqlite3.connect(db) as conn:
        raw,=conn.execute("SELECT policy_json FROM project_policies WHERE project_id=? AND version=?",(project,version)).fetchone()
        old=json.loads(raw)
        assert old.pop("workflow") is not None and old["review"]["independent"]
        assert not conn.execute("SELECT 1 FROM requirement_runs WHERE project_id=? AND policy_version=?",(project,version)).fetchone()
        raw=json.dumps(old,sort_keys=True,separators=(",",":"),ensure_ascii=False)
        conn.execute("UPDATE project_policies SET policy_json=?,digest=? WHERE project_id=? AND version=?",(raw,hashlib.sha256(raw.encode()).hexdigest(),project,version))


def main():
    global ADMIN,OWNER,STRANGER,VERIFIER,REVIEWER2
    parser=argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("--delivery-caps",action="store_true",help="Isolated real DELIVER policy revocation and legal regrant")
    parser.add_argument("--human-browser",action="store_true",help="Run the real browser review on isolated fixture identities only")
    parser.add_argument("--write-snapshot",action="store_true")
    parser.add_argument("--validate-schema",action="store_true")
    parser.add_argument("--verified-local-merge",action="store_true")
    parser.add_argument("--external-gate-failure",action="store_true")
    parser.add_argument("--external-cancel-effect",action="store_true")
    parser.add_argument("--external-cancel-pending",action="store_true")
    parser.add_argument("--external-crash-after-fact",action="store_true")
    parser.add_argument("--external-concurrent-confirm",action="store_true")
    parser.add_argument("--same-sha-epoch",action="store_true")
    parser.add_argument("--expire-review",action="store_true")
    parser.add_argument("--validate-failure",action="store_true")
    args=parser.parse_args()
    Client.delivery_caps=args.delivery_caps
    Client.human_browser=args.human_browser
    Client.extended_review=args.expire_review
    Client.enable_local_merge=args.verified_local_merge or args.external_gate_failure or args.external_cancel_effect or args.external_cancel_pending or args.external_crash_after_fact or args.external_concurrent_confirm
    binary=str(Path(args.binary).resolve())
    with tempfile.TemporaryDirectory() as temp:
        db=str(Path(temp)/"mcp-test.db")
        env=os.environ.copy()
        env["CO_PARTNER_LOCAL_OPERATOR"]="1"
        if args.human_browser:
            from qualification_accounts import actors
            from web_admin_e2e import port
            review_port=port()
            users=actors(binary,db,"https://localhost:"+str(review_port),["admin","owner","stranger","verifier","reviewer2"])
            ADMIN,OWNER,STRANGER,VERIFIER,REVIEWER2=[x["id"] for x in users.values()]
        else:
            for ident,name in [(ADMIN,"admin"),(OWNER,"owner"),(STRANGER,"stranger"),(VERIFIER,"verifier")]:
                subprocess.run([binary,"provision-human",db,ident,"local-test-issuer",name,name],env=env,check=True,capture_output=True)
        subprocess.run([binary,"provision-executor",db,EXECUTOR,"local-test-issuer","worker","worker"],env=env,check=True,capture_output=True)
        subprocess.run([binary,"provision-executor",db,VALIDATOR,"local-test-issuer","validator","validator"],env=env,check=True,capture_output=True)
        subprocess.run([binary,"provision-executor",db,FIXER,"local-test-issuer","fixer","fixer"],env=env,check=True,capture_output=True)
        if not args.human_browser:
            subprocess.run([binary,"provision-executor",db,REVIEWER2,"local-test-issuer","reviewer2","reviewer2"],env=env,check=True,capture_output=True)
        registration={"idempotency_key":key(1),"slug":"wire-probe","name":"协议实测",
            "repository_url":"https://github.com/example/test","target_ref":"refs/heads/main",
            "owner_principal_id":OWNER,"policy":policy()}
        with Client(binary,db,ADMIN,admin=True) as admin:
            tools=admin.request("tools/list")["result"]["tools"]
            assert set(t["name"] for t in tools)==TOOLS
            assert sum(t["annotations"]["readOnlyHint"] for t in tools)==16
            close=next(t for t in tools if t["name"]=="co_partner_requirement_close_external")
            assert close["annotations"]["readOnlyHint"] is False and close["annotations"]["destructiveHint"] is True
            for tool in tools:
                assert tool["inputSchema"]["additionalProperties"] is False
                assert "outputSchema" in tool
                assert tool["annotations"]["readOnlyHint"] is not None
            if args.validate_schema:
                from jsonschema import Draft202012Validator
                for rule in tools:
                    Draft202012Validator.check_schema(rule["inputSchema"])
                    Draft202012Validator.check_schema(rule["outputSchema"])
                    Client.validators[rule["name"]]=Draft202012Validator(rule["outputSchema"])
            create_schema=next(rule["inputSchema"] for rule in tools if rule["name"]=="co_partner_requirement_create")
            assert create_schema["properties"]["priority"]["maximum"]==100
            assert create_schema["properties"]["idempotency_key"]["minLength"]==16
            assert create_schema["properties"]["acceptance_criteria"]["maxItems"]==100
            snapshot=json.dumps(sorted(tools,key=lambda t:t["name"]),ensure_ascii=False,indent=2,sort_keys=True)+"\n"
            if args.write_snapshot: SNAPSHOT.write_text(snapshot)
            else: assert SNAPSHOT.read_text()==snapshot,"tool schema snapshot drift"
            registered=admin.tool("co_partner_project_register",registration)
            assert registered["ok"],registered
            project=registered["result"]["project"]["id"]
            denied=admin.tool("co_partner_project_get",{"project_id":project})
            assert denied["error"]["code"]=="NOT_FOUND"
            unknown=admin.request("tools/call",{"name":"co_partner_unknown","arguments":{}})
            assert unknown["error"]["code"]==-32601
        # A new process repeats the same authorized mutation after a clean disconnect.
        with Client(binary,db,ADMIN,admin=True) as admin:
            assert admin.tool("co_partner_project_register",registration)==registered
        content={"project_id":project,"idempotency_key":key(2),"external_ref":"wire-1",
            "title":"需求","body_markdown":"# 中文\n原文", "acceptance_criteria":[{"id":"c1","text":"不改原文"}]}
        with Client(binary,db,OWNER) as owner:
            assert owner.tool("co_partner_requirement_create",{**content,"priority":101})["error"]["code"]=="INVALID_ARGUMENT"
            assert owner.tool("co_partner_requirement_create",{**content,"idempotency_key":"short"})["error"]["code"]=="INVALID_ARGUMENT"
            created=owner.tool("co_partner_requirement_create",content)
            assert created["ok"],created
            assert created["result"]["version"]["body_markdown"]=="# 中文\n原文"
            req=created["result"]["requirement"]["id"]
            forged=owner.tool("co_partner_requirement_get",{"project_id":project,"requirement_id":req,"actor_id":ADMIN})
            assert forged["error"]["code"]=="INVALID_ARGUMENT"
            summary=owner.tool("co_partner_project_get",{"project_id":project})
            assert summary["result"]["status_summary"]["requirements_by_status"]["DRAFT"]==1
        with Client(binary,db,OWNER) as owner:
            assert owner.tool("co_partner_requirement_create",content)==created
            seen=owner.tool("co_partner_requirement_get",{"project_id":project,"requirement_id":req})
            assert seen["result"]==created["result"]
            conflict=owner.tool("co_partner_requirement_create",{**content,"title":"异参"})
            assert conflict["error"]["code"]=="IDEMPOTENCY_CONFLICT"
            update={**content,"idempotency_key":key(3),"expected_revision":"1","requirement_id":req,
                    "title":"新需求", "reason":"测试更新"}
            del update["external_ref"]
            changed=owner.tool("co_partner_requirement_update",update)
            assert changed["ok"],changed
            assert changed["result"]["version"]["version"]=="2"
            assert owner.tool("co_partner_requirement_update",update)==changed
            stale=owner.tool("co_partner_requirement_update",{**update,"idempotency_key":key(4)})
            assert stale["error"]["code"]=="REVISION_CONFLICT"
        with Client(binary,db,OWNER) as owner:
            edit_policy={"project_id":project,"idempotency_key":key(5),"expected_revision":"1",
                         "reason":"policy test","policy":{**policy(),"max_parallel_executions":2}}
            edited=owner.tool("co_partner_project_policy_update",edit_policy)
            assert edited["ok"] and edited["result"]["policy"]["version"]=="2",edited
            assert owner.tool("co_partner_project_policy_update",edit_policy)==edited
            disable={"project_id":project,"idempotency_key":key(6),"expected_revision":"2",
                     "enabled":False,"reason":"maintenance"}
            disabled=owner.tool("co_partner_project_set_enabled",disable)
            assert disabled["ok"] and disabled["result"]["enabled"] is False,disabled
            assert disabled["result"]["revision"]=="3"
            assert owner.tool("co_partner_project_set_enabled",disable)==disabled
        with Client(binary,db,OWNER) as owner:
            assert owner.tool("co_partner_project_set_enabled",disable)==disabled
            readback=owner.tool("co_partner_project_get",{"project_id":project})
            assert readback["result"]["project"]["enabled"] is False
            assert readback["result"]["policy"]["version"]=="2"
        # Legacy flow regression: policy 2 is an actual pre-workflow snapshot; no run exists yet.
        legacy_fixture_policy(db,project,2)
        activation={"project_id":project,"idempotency_key":key(7),"expected_revision":"2",
                    "requirement_id":req,"version":"2","base_sha":"a"*40}
        with Client(binary,db,OWNER) as owner:
            assert owner.tool("co_partner_requirement_activate",activation)["error"]["code"]=="PROJECT_DISABLED"
            enabled=owner.tool("co_partner_project_set_enabled",{"project_id":project,"idempotency_key":key(8),
                         "expected_revision":"3","enabled":True,"reason":"maintenance complete"})
            assert enabled["ok"],enabled
            activated=owner.tool("co_partner_requirement_activate",activation)
            assert activated["ok"],activated
            assert activated["result"]["requirement"]["derived_status"]=="READY"
            assert activated["result"]["run"]["policy_version"]=="2"
            assert activated["result"]["run"]["base_verification"]=="UNVERIFIED"
            assert len(activated["result"]["work_items"])==1
            assert activated["result"]["work_items"][0]["role"]=="ANCHOR"
        with Client(binary,db,OWNER) as owner:
            assert owner.tool("co_partner_requirement_activate",activation)==activated
            seen=owner.tool("co_partner_requirement_get",{"project_id":project,"requirement_id":req})
            assert seen["result"]["run"]==activated["result"]["run"]
        executor={"principal_id":EXECUTOR,"idempotency_key":key(9),"engine":"test-engine",
                  "capabilities":["develop"],"enabled":True,"reason":"maintenance"}
        with Client(binary,db,OWNER) as owner:
            assert owner.tool("co_partner_executor_register",executor)["error"]["code"]=="FORBIDDEN"
        with Client(binary,db,ADMIN,admin=True) as admin:
            registered_executor=admin.tool("co_partner_executor_register",executor)
            assert registered_executor["ok"],registered_executor
            assert admin.tool("co_partner_executor_register",executor)==registered_executor
        with Client(binary,db,OWNER) as owner:
            member={"project_id":project,"principal_id":EXECUTOR,"idempotency_key":key(10),
                    "expected_revision":"4","roles":["DEVELOPER"],"enabled":True,"reason":"maintenance"}
            membership=owner.tool("co_partner_project_member_set",member)
            assert membership["ok"],membership
            assert owner.tool("co_partner_project_member_set",member)==membership
            remove_last={**member,"idempotency_key":key(11),"expected_revision":"5","principal_id":OWNER,"roles":["OWNER"],"enabled":False}
            assert owner.tool("co_partner_project_member_set",remove_last)["error"]["code"]=="INVALID_TRANSITION"
        with Client(binary,db,EXECUTOR) as worker:
            assert worker.tool("co_partner_project_get",{"project_id":project})["ok"]
        with Client(binary,db,STRANGER) as stranger:
            denied=stranger.tool("co_partner_requirement_get",{"project_id":project,"requirement_id":req})
            assert denied["error"]["code"]=="NOT_FOUND"
        # Actual local Git proof from trusted launch configuration, not a tool argument.
        repo=Path(temp)/"git-proof"
        repo.mkdir(mode=0o700)
        def git(*args):
            return subprocess.run(["git","-C",str(repo),*args],check=True,capture_output=True,text=True).stdout.strip()
        git("init","--initial-branch=main")
        git("-c","user.name=Fixture","-c","user.email=fixture@example.invalid","commit","--allow-empty","-m","proof")
        base=git("rev-parse","HEAD")
        git("remote","add","origin",registration["repository_url"])
        with Client(binary,db,OWNER,git_config=(registration["repository_url"],str(repo))) as owner:
            draft={**content,"idempotency_key":key(12),"external_ref":"wire-proof"}
            new=owner.tool("co_partner_requirement_create",draft)
            req2=new["result"]["requirement"]["id"]
            proof_command={"project_id":project,"idempotency_key":key(13),"expected_revision":"1","requirement_id":req2,"version":"1","base_sha":base}
            wrong=owner.tool("co_partner_requirement_activate",{**proof_command,"base_sha":"f"*40})
            assert wrong["error"]["code"]=="EVIDENCE_UNVERIFIED",wrong
            verified=owner.tool("co_partner_requirement_activate",proof_command)
            assert verified["ok"],verified
            assert verified["result"]["run"]["base_verification"]=="VERIFIED"
        with Client(binary,db,OWNER) as owner:
            # Historical proof survives server restart; new claims must still reverify.
            assert owner.tool("co_partner_requirement_activate",proof_command)==verified
            observed=owner.tool("co_partner_requirement_get",{"project_id":project,"requirement_id":req2})
            assert observed["result"]["run"]["base_verification"]=="VERIFIED"
        claim={"project_id":project,"idempotency_key":key(14),
               "work_item_id":verified["result"]["work_items"][0]["id"],"phase":"DEVELOP","lease_seconds":300}
        with Client(binary,db,EXECUTOR) as worker:
            hint=worker.tool("co_partner_work_item_list",{"project_id":project,"run_id":activated["result"]["run"]["id"],"eligible_only":True})
            assert hint["ok"] and hint["result"]["items"][0]["id"]==activated["result"]["work_items"][0]["id"],hint
            denied=worker.tool("co_partner_work_item_claim",{**claim,"idempotency_key":key(15)})
            assert denied["ok"] and not denied["result"]["claimed"],denied
        with Client(binary,db,EXECUTOR,git_config=(registration["repository_url"],str(repo))) as worker:
            assigned=worker.tool("co_partner_work_item_claim",claim)
            assert assigned["ok"] and assigned["result"]["claimed"],assigned
            assignment=assigned["result"]["assignment"]
            assert assignment["execution"]["fence"]=="1"
            assert assignment["run"]["base_verification"]=="VERIFIED"
            assert assignment["workspace_spec"]["base_sha"]==base
            assert worker.tool("co_partner_work_item_claim",claim)==assigned
        with Client(binary,db,EXECUTOR,git_config=(registration["repository_url"],str(repo))) as worker:
            assert worker.tool("co_partner_work_item_claim",claim)==assigned
            heartbeat={"project_id":project,"idempotency_key":key(18),"execution_id":assignment["execution"]["id"],
                       "fence":"1","heartbeat_seq":"1"}
            renewed=worker.tool("co_partner_execution_heartbeat",heartbeat)
            assert renewed["ok"] and renewed["result"]["state"]=="RUNNING"
            assert worker.tool("co_partner_execution_heartbeat",heartbeat)==renewed
            stale=worker.tool("co_partner_execution_heartbeat",{**heartbeat,"idempotency_key":key(19),"fence":"999","heartbeat_seq":"2"})
            assert stale["error"]["code"]=="STALE_FENCE"
            busy=worker.tool("co_partner_work_item_claim",{**claim,"idempotency_key":key(16)})
            assert busy["ok"] and not busy["result"]["claimed"]
        with Client(binary,db,OWNER) as owner:
            run=assignment["run"]["id"]
            preattest={"project_id":project,"idempotency_key":key(124),"run_id":assignment["run"]["id"],"work_item_id":assignment["work_item"]["id"],"execution_id":assignment["execution"]["id"],"candidate_epoch":"0","kind":"RECONCILIATION","source":"MANUAL_ATTEST","conclusion":"PASS","source_check_ref":"STOPPED","reason":"maintenance"}
            assert not owner.tool("co_partner_evidence_attest",preattest)["ok"] # cannot pre-sign while active
            pc={"project_id":project,"idempotency_key":key(110),"expected_revision":assignment["run"]["revision"],"run_id":run,"reason":"maintenance"}
            from datetime import datetime,timezone
            import time
            time.sleep(0.01)
            since=datetime.now(timezone.utc).isoformat(timespec="milliseconds")
            paused=owner.tool("co_partner_requirement_pause",pc)
            incremental=owner.tool("co_partner_requirement_list",{"project_id":project,"updated_since":since,"status":"PAUSED"})
            assert incremental["ok"] and any(r["id"]==req2 for r in incremental["result"]["items"]),incremental
            assert paused["ok"] and paused["result"]["state"]=="PAUSED",paused
            assert owner.tool("co_partner_requirement_pause",pc)==paused
            with Client(binary,db,EXECUTOR,git_config=(registration["repository_url"],str(repo))) as worker:
                assert worker.tool("co_partner_execution_heartbeat",{**heartbeat,"idempotency_key":key(111),"heartbeat_seq":"2"})["ok"]
                denied=worker.tool("co_partner_work_item_claim",{**claim,"idempotency_key":key(112)})
                assert denied["ok"] and not denied["result"]["claimed"]
            assert not owner.tool("co_partner_work_item_pause",{"project_id":project,"idempotency_key":key(113),"expected_revision":assignment["work_item"]["revision"],"work_item_id":assignment["work_item"]["id"],"reason":"maintenance"})["ok"]
            resumed=owner.tool("co_partner_requirement_resume",{**pc,"expected_revision":paused["result"]["revision"],"idempotency_key":key(114)})
            assert resumed["ok"] and resumed["result"]["state"]=="ACTIVE",resumed
            wi=activated["result"]["work_items"][0]
            wc={"project_id":project,"idempotency_key":key(115),"expected_revision":wi["revision"],"work_item_id":wi["id"],"reason":"maintenance"}
            held=owner.tool("co_partner_work_item_pause",wc)
            assert held["ok"] and held["result"]["state"]=="PAUSED",held
            resumed_item=owner.tool("co_partner_work_item_resume",{**wc,"idempotency_key":key(116),"expected_revision":held["result"]["revision"]})
            assert resumed_item["ok"] and resumed_item["result"]["state"]=="QUEUED",resumed_item
            cancelled_item=owner.tool("co_partner_work_item_cancel",{**wc,"idempotency_key":key(117),"expected_revision":resumed_item["result"]["revision"]})
            assert cancelled_item["ok"] and cancelled_item["result"]["state"]=="CANCELLED",cancelled_item
            cancelled_run=owner.tool("co_partner_requirement_cancel",{"project_id":project,"idempotency_key":key(118),"expected_revision":activated["result"]["run"]["revision"],"run_id":activated["result"]["run"]["id"],"reason":"maintenance"})
            assert cancelled_run["ok"] and cancelled_run["result"]["run"]["state"]=="CANCELLED" and not cancelled_run["result"]["outstanding_reconciliation_ids"],cancelled_run
        # Another independent item proves successful real candidate report without losing
        # the first item's live lease used by the revocation test.
        with Client(binary,db,OWNER,git_config=(registration["repository_url"],str(repo))) as owner:
            third=owner.tool("co_partner_requirement_create",{**content,"idempotency_key":key(21),"external_ref":"wire-report"})
            assert third["ok"]
            override={}
            if args.delivery_caps:
                override={"plan":{"delivery_key":"anchor","items":[{"key":"anchor","title":"anchor","instructions":"implement","criterion_ids":["c1"],"depends_on":[],"required_capabilities":[],"phase_required_capabilities":{"DEVELOP":["develop"],"VALIDATE":["validate"],"REVIEW":["review"],"DELIVER":["deliver"]},"allowed_paths":["**"],"resource_keys":[]}]}}
                with Client(binary,db,ADMIN,admin=True) as admin:
                    grant=admin.tool("co_partner_executor_register",{"principal_id":OWNER,"idempotency_key":key(2100),"engine":"human-review","capabilities":["deliver"],"enabled":True,"reason":"synthetic distinct delivery owner"})
                    assert grant["ok"],grant
            frozen=owner.tool("co_partner_requirement_activate",{**override,"project_id":project,"idempotency_key":key(22),
                "expected_revision":"1","requirement_id":third["result"]["requirement"]["id"],"version":"1","base_sha":base})
            assert frozen["ok"]
        with Client(binary,db,EXECUTOR,git_config=(registration["repository_url"],str(repo))) as worker:
            next_claim=worker.tool("co_partner_work_item_claim",{**claim,"idempotency_key":key(23),"work_item_id":frozen["result"]["work_items"][0]["id"]})
            assert next_claim["ok"] and next_claim["result"]["claimed"],next_claim
            report_assignment=next_claim["result"]["assignment"]
            report={"project_id":project,"idempotency_key":key(24),"execution_id":report_assignment["execution"]["id"],
                    "fence":"1","outcome":"SUCCEEDED","summary":"completed","candidate_sha":"f"*40}
            assert worker.tool("co_partner_execution_report",report)["error"]["code"]=="EVIDENCE_UNVERIFIED"
            git("checkout","--detach",base)
            (repo/"change.txt").write_text("fixture change")
            git("add","change.txt")
            git("-c","user.name=Fixture","-c","user.email=fixture@example.invalid","commit","-m","candidate")
            candidate=git("rev-parse","HEAD")
            git("update-ref",report_assignment["workspace_spec"]["work_ref"],candidate)
            report["candidate_sha"]=candidate
            done=worker.tool("co_partner_execution_report",report)
            assert done["ok"] and done["result"]["work_item"]["phase"]=="VALIDATE",done
            assert done["result"]["work_item"]["candidate_sha"]==candidate
            assert worker.tool("co_partner_execution_report",report)==done
        with Client(binary,db,EXECUTOR,git_config=(registration["repository_url"],str(repo))) as worker:
            assert worker.tool("co_partner_execution_report",report)==done
        # Distinct validator/report owner and independent verifier with operator-owned
        # fixture manifests. The manifest values are test authority, not real CI.
        with Client(binary,db,ADMIN,admin=True) as admin:
            assert admin.tool("co_partner_executor_register",{"principal_id":VALIDATOR,"idempotency_key":key(25),"engine":"test-engine","capabilities":["validate","review"],"enabled":True,"reason":"maintenance"})["ok"]
        with Client(binary,db,OWNER) as owner:
            for rev,k,principal,roles in [("5",26,VALIDATOR,["VALIDATOR","REVIEWER","VERIFIER"]),("6",27,VERIFIER,["VERIFIER"])]:
                added=owner.tool("co_partner_project_member_set",{"project_id":project,"principal_id":principal,"idempotency_key":key(k),"expected_revision":rev,"roles":roles,"enabled":True,"reason":"maintenance"})
                assert added["ok"],added
        trusted_records=Path(temp)/"trusted-records"
        trusted_records.mkdir(mode=0o700)
        with Client(binary,db,VALIDATOR,git_config=(registration["repository_url"],str(repo)),evidence_root=trusted_records) as worker:
            validation=worker.tool("co_partner_work_item_claim",{"project_id":project,"idempotency_key":key(28),"work_item_id":done["result"]["work_item"]["id"],"phase":"VALIDATE"})
            assert validation["ok"] and validation["result"]["claimed"],validation
            val=validation["result"]["assignment"]
            if args.validate_failure:
                from datetime import datetime,timezone
                import time
                dead=val["execution"]
                failed=worker.tool("co_partner_execution_report",{"project_id":project,"idempotency_key":key(981),"execution_id":dead["id"],"fence":dead["fence"],"outcome":"FAILED","summary":"transient validator fixture","failure_code":"TRANSIENT"})
                assert failed["ok"] and failed["result"]["work_item"]["state"]=="BLOCKED",failed
                with Client(binary,db,OWNER,evidence_root=trusted_records) as o:
                    stop=o.tool("co_partner_evidence_attest",{"project_id":project,"idempotency_key":key(982),"run_id":val["run"]["id"],"work_item_id":val["work_item"]["id"],"execution_id":dead["id"],"candidate_epoch":dead["candidate_epoch"],"candidate_sha":candidate,"kind":"RECONCILIATION","source":"MANUAL_ATTEST","conclusion":"PASS","source_check_ref":"STOPPED","reason":"maintenance"})
                    assert stop["ok"],stop
                    rec=o.tool("co_partner_execution_reconcile",{"project_id":project,"idempotency_key":key(983),"execution_id":dead["id"],"outcome":"STOPPED","evidence_ids":[stop["result"]["id"]],"reason":"maintenance"})
                    assert rec["ok"] and rec["result"]["work_item"]["state"]=="RETRY_WAIT",rec
                    delay=(datetime.fromisoformat(rec["result"]["work_item"]["available_at"])-datetime.now(timezone.utc)).total_seconds()
                old=worker.tool("co_partner_execution_report",{"project_id":project,"idempotency_key":key(984),"execution_id":dead["id"],"fence":dead["fence"],"outcome":"SUCCEEDED","summary":"completed","candidate_sha":candidate})
                assert not old["ok"],old
                if delay>0:time.sleep(delay+.1)
                validation=worker.tool("co_partner_work_item_claim",{"project_id":project,"idempotency_key":key(985),"work_item_id":val["work_item"]["id"],"phase":"VALIDATE"})
                assert validation["ok"] and validation["result"]["claimed"],validation
                val=validation["result"]["assignment"]
                assert int(val["execution"]["fence"])>int(dead["fence"])
                print("Actual VALIDATE transient failure pending, STOPPED reconciliation, real retry delay/new fence; old success report denied.")
            assert val["workspace_spec"]["checkout_sha"]==candidate
            validation_report={"project_id":project,"idempotency_key":key(29),"execution_id":val["execution"]["id"],"fence":val["execution"]["fence"],"outcome":"SUCCEEDED","summary":"completed","candidate_sha":candidate}
            assert worker.tool("co_partner_execution_report",validation_report)["error"]["code"]=="EVIDENCE_REQUIRED"
            for i,(revision,conclusion) in enumerate([(2,"FAIL"),(1,"PASS"),(3,"PASS")]):
                evidence=worker.tool("co_partner_evidence_add",{"project_id":project,"idempotency_key":key(30+i),"execution_id":val["execution"]["id"],"fence":val["execution"]["fence"],"kind":"TEST","source":"trusted-validator","check_key":"test","candidate_sha":candidate,"conclusion":conclusion})
                assert evidence["ok"] and evidence["result"]["verification"]=="REPORTED",evidence
                ref=f"provider-{i}"
                record={"repository_url":registration["repository_url"],"project_id":project,"work_item_id":val["work_item"]["id"],"candidate_sha":candidate,"candidate_epoch":1,"kind":"TEST","source":"trusted-validator","check_key":"test","conclusion":conclusion,"sha256":None,"provider_revision":revision}
                f=trusted_records/(ref+".json");f.write_text(json.dumps(record));f.chmod(0o600)
                verify={"project_id":project,"idempotency_key":key(40+i),"evidence_id":evidence["result"]["id"],"verification":"VERIFIED","source_check_ref":ref,"reason":"maintenance"}
                assert worker.tool("co_partner_evidence_verify",verify)["error"]["code"]=="FORBIDDEN"
                with Client(binary,db,VERIFIER,evidence_root=trusted_records) as verifier:
                    checked=verifier.tool("co_partner_evidence_verify",verify)
                    assert checked["ok"] and checked["result"]["provider_revision"]==str(revision)
                if i<2: assert worker.tool("co_partner_execution_report",validation_report)["error"]["code"]=="EVIDENCE_REQUIRED"
            verified_validation=worker.tool("co_partner_execution_report",validation_report)
            assert verified_validation["ok"] and verified_validation["result"]["work_item"]["phase"]=="REVIEW"
            review=worker.tool("co_partner_work_item_claim",{"project_id":project,"idempotency_key":key(45),"work_item_id":val["work_item"]["id"],"phase":"REVIEW","lease_seconds":60 if args.expire_review else 300})
            assert review["ok"] and review["result"]["claimed"],review
            assert review["result"]["assignment"]["execution"]["phase"]=="REVIEW"
            review_assignment=review["result"]["assignment"]
            if args.expire_review:
                from datetime import datetime,timezone
                import time
                dead=review_assignment["execution"]
                remaining=(datetime.fromisoformat(dead["lease_expires_at"])-datetime.now(timezone.utc)).total_seconds()
                assert 0<remaining<=60.1,remaining
                time.sleep(remaining+.1)
                for _ in range(20):
                    status=worker.tool("co_partner_execution_get",{"project_id":project,"execution_id":dead["id"]})
                    if status["ok"] and status["result"]["execution"]["state"]=="EXPIRED":break
                    time.sleep(.1)
                assert status["result"]["execution"]["state"]=="EXPIRED" and status["result"]["reconciliation_state"]=="PENDING",status
                stale_review={"project_id":project,"idempotency_key":key(975),"execution_id":dead["id"],"fence":dead["fence"],"target_sha":candidate,"verdict":"APPROVE","summary":"reviewed","findings":[],"resolved_finding_ids":[],"criterion_results":[{"criterion_id":"c1","conclusion":"PASS","evidence_ids":[checked["result"]["id"]]}]}
                rejection=worker.tool("co_partner_review_submit",stale_review)
                assert not rejection["ok"],rejection
                with Client(binary,db,OWNER,evidence_root=trusted_records) as o:
                    stop=o.tool("co_partner_evidence_attest",{"project_id":project,"idempotency_key":key(976),"run_id":review_assignment["run"]["id"],"work_item_id":val["work_item"]["id"],"execution_id":dead["id"],"candidate_epoch":dead["candidate_epoch"],"candidate_sha":candidate,"kind":"RECONCILIATION","source":"MANUAL_ATTEST","conclusion":"PASS","source_check_ref":"STOPPED","reason":"maintenance"})
                    assert stop["ok"],stop
                    rec=o.tool("co_partner_execution_reconcile",{"project_id":project,"idempotency_key":key(977),"execution_id":dead["id"],"outcome":"STOPPED","evidence_ids":[stop["result"]["id"]],"reason":"maintenance"})
                    assert rec["ok"] and rec["result"]["work_item"]["state"]=="RETRY_WAIT",rec
                    delay=(datetime.fromisoformat(rec["result"]["work_item"]["available_at"])-datetime.now(timezone.utc)).total_seconds()
                if delay>0:time.sleep(delay+.1)
                review=worker.tool("co_partner_work_item_claim",{"project_id":project,"idempotency_key":key(978),"work_item_id":val["work_item"]["id"],"phase":"REVIEW"})
                assert review["ok"] and review["result"]["claimed"],review
                review_assignment=review["result"]["assignment"]
                assert int(review_assignment["execution"]["fence"])>int(dead["fence"])
                print("Actual 60s REVIEW lease expired, complete old review_submit rejected; independent STOPPED reconciliation and legal new-fence retry.")
            review_input={"project_id":project,"idempotency_key":key(46),"execution_id":review_assignment["execution"]["id"],
                          "fence":review_assignment["execution"]["fence"],"target_sha":candidate,"verdict":"APPROVE","summary":"reviewed",
                          "findings":[],"resolved_finding_ids":[],"criterion_results":[]}
            assert not worker.tool("co_partner_review_submit",review_input)["ok"]
            criterion={"criterion_id":"c1","conclusion":"PASS","evidence_ids":[checked["result"]["id"]]}
            changes={**review_input,"verdict":"REQUEST_CHANGES","criterion_results":[criterion],
                     "findings":[{"severity":"HIGH","fingerprint":"a"*64,"location":"change.txt","description":"Improve the fixture change"}]}
            requested=worker.tool("co_partner_review_submit",changes)
            assert requested["ok"] and requested["result"]["work_item"]["phase"]=="DEVELOP",requested
            finding=requested["result"]["findings"][0]["id"]
        with Client(binary,db,ADMIN,admin=True) as admin:
            assert admin.tool("co_partner_executor_register",{"principal_id":FIXER,"idempotency_key":key(47),"engine":"test-engine","capabilities":["develop","review"],"enabled":True,"reason":"maintenance"})["ok"]
        with Client(binary,db,ADMIN,admin=True) as admin:
            assert admin.tool("co_partner_executor_register",{"principal_id":REVIEWER2,"idempotency_key":key(60),"engine":"human-review" if args.human_browser else "test-engine","capabilities":["review"],"enabled":True,"reason":"maintenance"})["ok"]
        with Client(binary,db,OWNER) as owner:
            for rev,k,principal,roles in [("7",48,FIXER,["DEVELOPER","REVIEWER"]),("8",49,EXECUTOR,["DEVELOPER","REVIEWER"]),("9",61,REVIEWER2,["REVIEWER"])]:
                added=owner.tool("co_partner_project_member_set",{"project_id":project,"principal_id":principal,"idempotency_key":key(k),"expected_revision":rev,"roles":roles,"enabled":True,"reason":"maintenance"})
                assert added["ok"],added
        with Client(binary,db,FIXER,git_config=(registration["repository_url"],str(repo))) as fixer:
            fix=fixer.tool("co_partner_work_item_claim",{"project_id":project,"idempotency_key":key(50),"work_item_id":val["work_item"]["id"],"phase":"DEVELOP"})
            assert fix["ok"] and fix["result"]["claimed"],fix
            fixed_assignment=fix["result"]["assignment"]
            assert fixed_assignment["workspace_spec"]["checkout_sha"]==candidate
            assert fixed_assignment["unresolved_findings"][0]["id"]==finding
            git("checkout","--detach",candidate)
            if not args.same_sha_epoch:
                (repo/"change.txt").write_text("fixed fixture change")
                git("add","change.txt");git("-c","user.name=Fixture","-c","user.email=fixture@example.invalid","commit","-m","fix")
            fixed_candidate=git("rev-parse","HEAD")
            git("update-ref",fixed_assignment["workspace_spec"]["work_ref"],fixed_candidate)
            fixed=fixer.tool("co_partner_execution_report",{"project_id":project,"idempotency_key":key(51),"execution_id":fixed_assignment["execution"]["id"],"fence":fixed_assignment["execution"]["fence"],"outcome":"SUCCEEDED","summary":"completed","candidate_sha":fixed_candidate})
            assert fixed["ok"] and fixed["result"]["work_item"]["candidate_epoch"]=="2",fixed
            if args.same_sha_epoch:assert fixed_candidate==candidate
        with Client(binary,db,VALIDATOR,git_config=(registration["repository_url"],str(repo)),evidence_root=trusted_records) as worker:
            validation2=worker.tool("co_partner_work_item_claim",{"project_id":project,"idempotency_key":key(52),"work_item_id":val["work_item"]["id"],"phase":"VALIDATE"})
            assert validation2["ok"] and validation2["result"]["claimed"],validation2
            val2=validation2["result"]["assignment"]
            ev=worker.tool("co_partner_evidence_add",{"project_id":project,"idempotency_key":key(53),"execution_id":val2["execution"]["id"],"fence":val2["execution"]["fence"],"kind":"TEST","source":"trusted-validator","check_key":"test","candidate_sha":fixed_candidate,"conclusion":"PASS"})
            assert ev["ok"],ev
            new_record={"repository_url":registration["repository_url"],"project_id":project,"work_item_id":val2["work_item"]["id"],"candidate_sha":fixed_candidate,"candidate_epoch":2,"kind":"TEST","source":"trusted-validator","check_key":"test","conclusion":"PASS","sha256":None,"provider_revision":8}
            f=trusted_records/"repair-check.json";f.write_text(json.dumps(new_record));f.chmod(0o600)
            with Client(binary,db,VERIFIER,evidence_root=trusted_records) as verifier:
                if args.same_sha_epoch:
                    oldproof=verifier.tool("co_partner_evidence_verify",{"project_id":project,"idempotency_key":key(979),"evidence_id":ev["result"]["id"],"verification":"VERIFIED","source_check_ref":"provider-2","reason":"maintenance"})
                    assert not oldproof["ok"],oldproof
                verified2=verifier.tool("co_partner_evidence_verify",{"project_id":project,"idempotency_key":key(54),"evidence_id":ev["result"]["id"],"verification":"VERIFIED","source_check_ref":"repair-check","reason":"maintenance"})
                assert verified2["ok"],verified2
            val_report=worker.tool("co_partner_execution_report",{"project_id":project,"idempotency_key":key(55),"execution_id":val2["execution"]["id"],"fence":val2["execution"]["fence"],"outcome":"SUCCEEDED","summary":"completed","candidate_sha":fixed_candidate})
            assert val_report["ok"] and val_report["result"]["work_item"]["phase"]=="REVIEW",val_report
            # Both cumulative code contributors, including the original developer,
            # must be unable to serve as the independent reviewer for epoch 2.
            for ident,k in [(EXECUTOR,56),(FIXER,57)]:
                with Client(binary,db,ident,git_config=(registration["repository_url"],str(repo)),evidence_root=trusted_records) as contributor:
                    denied=contributor.tool("co_partner_work_item_claim",{"project_id":project,"idempotency_key":key(k),"work_item_id":val2["work_item"]["id"],"phase":"REVIEW"})
                    assert denied["ok"] and not denied["result"]["claimed"],denied
            review2=worker.tool("co_partner_work_item_claim",{"project_id":project,"idempotency_key":key(58),"work_item_id":val2["work_item"]["id"],"phase":"REVIEW"})
            assert review2["ok"] and review2["result"]["claimed"],review2
            review2_assignment=review2["result"]["assignment"]
            approve={"project_id":project,"idempotency_key":key(59),"execution_id":review2_assignment["execution"]["id"],"fence":review2_assignment["execution"]["fence"],"target_sha":fixed_candidate,"verdict":"APPROVE","summary":"reviewed","findings":[],"resolved_finding_ids":[],"criterion_results":[{"criterion_id":"c1","conclusion":"PASS","evidence_ids":[verified2["result"]["id"]]}]}
            assert worker.tool("co_partner_review_submit",approve)["error"]["code"]=="FINDING_UNRESOLVED"
            approve["resolved_finding_ids"]=[finding]
            if args.same_sha_epoch:
                invalid_prior=worker.tool("co_partner_review_submit",{**approve,"idempotency_key":key(980),"criterion_results":[{"criterion_id":"c1","conclusion":"PASS","evidence_ids":[checked["result"]["id"]]}]})
                assert not invalid_prior["ok"],invalid_prior
                print("Actual identical Git SHA candidate epoch2: prior epoch provider record and evidence-linked review rejected; fresh proof/review required.")
            approved=worker.tool("co_partner_review_submit",approve)
            assert approved["ok"] and approved["result"]["work_item"]["phase"]=="REVIEW" and approved["result"]["work_item"]["state"]=="QUEUED",approved
            assert approved["result"]["findings"][0]["status"]=="RESOLVED"
            assert worker.tool("co_partner_review_submit",approve)==approved
            repeat=worker.tool("co_partner_work_item_claim",{"project_id":project,"idempotency_key":key(62),"work_item_id":val2["work_item"]["id"],"phase":"REVIEW"})
            assert repeat["ok"] and not repeat["result"]["claimed"]
        if args.human_browser:
            from human_review_browser import exercise
            receipt=exercise(binary,db,registration["repository_url"],repo,trusted_records,project,third["result"]["requirement"]["id"],fixed_candidate,temp,users,review_port)
            with Client(binary,db,OWNER,evidence_root=trusted_records) as owner:
                facts=owner.tool("co_partner_review_list",{"project_id":project,"work_item_id":receipt["work_item_id"],"target_sha":fixed_candidate})
                assert facts["ok"],facts.get("error")
                assert receipt["work_item_id"]==val2["work_item"]["id"] and receipt["reviewer_id"]==REVIEWER2
                assert any(r["id"]==receipt["id"] and r["target_sha"]==fixed_candidate and r["verdict"]=="APPROVE" for r in facts["result"]["items"]),(receipt["id"],[(r["id"],r["verdict"]) for r in facts["result"]["items"]])
                print("PASS: real Chromium TLS/WSS selected exact candidate, inspected native evidence, recorded explicit independent synthetic reviewer decision. Separate owner process re-read the SAME persisted review ID and SHA.")
            return
        with Client(binary,db,REVIEWER2,git_config=(registration["repository_url"],str(repo)),evidence_root=trusted_records) as reviewer2:
            second_review=reviewer2.tool("co_partner_work_item_claim",{"project_id":project,"idempotency_key":key(63),"work_item_id":val2["work_item"]["id"],"phase":"REVIEW"})
            assert second_review["ok"] and second_review["result"]["claimed"],second_review
            second_assignment=second_review["result"]["assignment"]
            second_approve={**approve,"idempotency_key":key(64),"execution_id":second_assignment["execution"]["id"],"fence":second_assignment["execution"]["fence"],"resolved_finding_ids":[]}
            # A later independent provider FAIL after a real REVIEW lease must
            # block approval immediately, even without a client-reported evidence row.
            late=trusted_records/"late-review-fail.json"
            late.write_text(json.dumps({**new_record,"provider_revision":9,"conclusion":"FAIL"}));late.chmod(0o600)
            assert reviewer2.tool("co_partner_review_submit",second_approve)["error"]["code"]=="EVIDENCE_REQUIRED"
            late.unlink()
            assert reviewer2.tool("co_partner_review_submit",second_approve)["error"]["code"]=="EVIDENCE_REQUIRED"
            healed=reviewer2.tool("co_partner_evidence_add",{"project_id":project,"idempotency_key":key(65),"execution_id":second_assignment["execution"]["id"],"fence":second_assignment["execution"]["fence"],"kind":"TEST","source":"trusted-validator","check_key":"test","candidate_sha":fixed_candidate,"conclusion":"PASS"})
            assert healed["ok"],healed
            record=trusted_records/"latest-pass.json";record.write_text(json.dumps({**new_record,"provider_revision":10}));record.chmod(0o600)
            with Client(binary,db,VERIFIER,evidence_root=trusted_records) as verifier:
                healed_verify=verifier.tool("co_partner_evidence_verify",{"project_id":project,"idempotency_key":key(66),"evidence_id":healed["result"]["id"],"verification":"VERIFIED","source_check_ref":"latest-pass","reason":"maintenance"})
                assert healed_verify["ok"],healed_verify
            second_approve["criterion_results"]=[{"criterion_id":"c1","conclusion":"PASS","evidence_ids":[healed_verify["result"]["id"]]}]
            approved2=reviewer2.tool("co_partner_review_submit",second_approve)
            assert approved2["ok"] and approved2["result"]["work_item"]["phase"]=="REVIEW" and approved2["result"]["work_item"]["state"]=="QUEUED",approved2
        with Client(binary,db,VALIDATOR,git_config=(registration["repository_url"],str(repo)),evidence_root=trusted_records) as worker:
            refreshed=worker.tool("co_partner_work_item_claim",{"project_id":project,"idempotency_key":key(67),"work_item_id":val2["work_item"]["id"],"phase":"REVIEW"})
            assert refreshed["ok"] and refreshed["result"]["claimed"],refreshed
            ex=refreshed["result"]["assignment"]["execution"]
            updated=worker.tool("co_partner_review_submit",{**second_approve,"idempotency_key":key(68),"execution_id":ex["id"],"fence":ex["fence"]})
            assert updated["ok"] and updated["result"]["work_item"]["phase"]=="DELIVER" and updated["result"]["work_item"]["state"]=="APPROVED",updated
        # Real current anchor and independent confirmed manual acceptance. Neither call mutates Git.
        with Client(binary,db,OWNER,git_config=(registration["repository_url"],str(repo)),evidence_root=trusted_records) as owner:
            run_id=val2["work_item"]["run_id"]
            prepare={"project_id":project,"idempotency_key":key(70),"run_id":run_id,"expected_revision":"1","candidate_sha":fixed_candidate,"expected_target_sha":base,"mode":"MANUAL_ACCEPT","reason":"maintenance"}
            target_before=git("rev-parse","refs/heads/main")
            assert target_before==base
            bad={**prepare,"expected_target_sha":fixed_candidate}
            assert not owner.tool("co_partner_delivery_prepare",bad)["ok"]
            authorized=owner.tool("co_partner_delivery_prepare",prepare)
            assert authorized["ok"] and authorized["result"]["state"]=="AUTHORIZED",authorized
            if args.delivery_caps:
                def change(allow,k):
                    cur=owner.tool("co_partner_project_get",{"project_id":project})["result"]
                    pol=cur["policy"]["policy"]; pol["allowed_capabilities"]=[c for c in pol["allowed_capabilities"] if c!="deliver"]
                    if allow:pol["allowed_capabilities"].append("deliver")
                    result=owner.tool("co_partner_project_policy_update",{"project_id":project,"expected_revision":cur["project"]["revision"],"policy":pol,"idempotency_key":key(k),"reason":"synthetic delivery policy scope change"})
                    assert result["ok"],result
                change(False,2101)
                replay=owner.tool("co_partner_delivery_prepare",prepare)
                denied=owner.tool("co_partner_delivery_prepare",{**prepare,"idempotency_key":key(2102)})
                assert all(not r["ok"] and r["error"]["code"]=="FORBIDDEN" for r in [replay,denied]),(replay,denied)
                change(True,2103)
                restored=owner.tool("co_partner_delivery_prepare",prepare)
                assert restored==authorized,restored
                cur=owner.tool("co_partner_project_get",{"project_id":project})["result"]; narrowed=cur["policy"]["policy"];narrowed["allowed_engines"]=["test-engine"]
                assert owner.tool("co_partner_project_policy_update",{"project_id":project,"expected_revision":cur["project"]["revision"],"policy":narrowed,"idempotency_key":key(2104),"reason":"fixture disables delivery profile engine"})["ok"]
                eg=owner.tool("co_partner_delivery_prepare",prepare)
                assert not eg["ok"] and eg["error"]["code"]=="FORBIDDEN",eg
                cur=owner.tool("co_partner_project_get",{"project_id":project})["result"]; renewed=cur["policy"]["policy"];renewed["allowed_engines"].append("human-review")
                assert owner.tool("co_partner_project_policy_update",{"project_id":project,"expected_revision":cur["project"]["revision"],"policy":renewed,"idempotency_key":key(2105),"reason":"fixture reauthorizes exact engine"})["ok"]
                assert owner.tool("co_partner_delivery_prepare",prepare)==authorized
                print("PASS: actual delivery preparation; revoking current-project capability rejects original receipt and new attempt; legal regrant restores the same immutable receipt")
                return
            assert owner.tool("co_partner_delivery_prepare",prepare)==authorized
            assert not owner.tool("co_partner_delivery_prepare",{**prepare,"idempotency_key":key(72)})["ok"]
            confirm={"project_id":project,"idempotency_key":key(71),"delivery_id":authorized["result"]["id"],"expected_revision":"1","outcome":"ACCEPTED","observed_sha":fixed_candidate,"evidence_ids":[healed_verify["result"]["id"]],"reason":"maintenance"}
            assert not owner.tool("co_partner_delivery_confirm",{**confirm,"observed_sha":base})["ok"]
            with Client(binary,db,VERIFIER,git_config=(registration["repository_url"],str(repo)),evidence_root=trusted_records) as unauthorized:
                assert not unauthorized.tool("co_partner_delivery_confirm",confirm)["ok"]
            assert not owner.tool("co_partner_delivery_confirm",{**confirm,"expected_revision":"2"})["ok"]
            git("update-ref","refs/heads/main",fixed_candidate)
            assert not owner.tool("co_partner_delivery_confirm",confirm)["ok"]
            git("update-ref","refs/heads/main",base)
            # OWNER revocation is permanent for the old authorization, even after regrant.
            assert not owner.tool("co_partner_delivery_confirm",{**confirm,"outcome":"UNKNOWN","observed_sha":None,"evidence_ids":[]})["ok"]
            assert owner.tool("co_partner_project_member_set",{"project_id":project,"principal_id":STRANGER,"idempotency_key":key(73),"expected_revision":"10","roles":["OWNER"],"enabled":True,"reason":"maintenance"})["ok"]
            with Client(binary,db,STRANGER) as replacement:
                assert replacement.tool("co_partner_project_member_set",{"project_id":project,"principal_id":OWNER,"idempotency_key":key(74),"expected_revision":"11","roles":[],"enabled":False,"reason":"security incident"})["ok"]
                assert replacement.tool("co_partner_project_member_set",{"project_id":project,"principal_id":OWNER,"idempotency_key":key(75),"expected_revision":"12","roles":["OWNER"],"enabled":True,"reason":"maintenance"})["ok"]
            assert not owner.tool("co_partner_delivery_confirm",confirm)["ok"]
            authorized=owner.tool("co_partner_delivery_prepare",{**prepare,"idempotency_key":key(76)})
            assert authorized["ok"],authorized
            confirm={**confirm,"delivery_id":authorized["result"]["id"],"idempotency_key":key(77)}
            # A newly introduced independent allowed source invalidates prior approvals,
            # even though the first source's result/revision is unchanged.
            secondary=trusted_records/"secondary.json"
            secondary_record={**new_record,"source":"trusted-secondary","provider_revision":1,"conclusion":"FAIL"}
            secondary.write_text(json.dumps(secondary_record));secondary.chmod(0o600)
            assert not owner.tool("co_partner_delivery_confirm",confirm)["ok"]
            secondary.unlink()
            assert not owner.tool("co_partner_delivery_confirm",confirm)["ok"]
            secondary.write_text(json.dumps({**secondary_record,"provider_revision":2,"conclusion":"PASS"}));secondary.chmod(0o600)
            attest={"project_id":project,"idempotency_key":key(78),"run_id":run_id,"work_item_id":val2["work_item"]["id"],"candidate_epoch":"2","candidate_sha":fixed_candidate,"kind":"TEST","source":"trusted-secondary","check_key":"test","conclusion":"PASS","source_check_ref":"secondary","reason":"maintenance"}
            assert not owner.tool("co_partner_evidence_attest",attest)["ok"]
            with Client(binary,db,VERIFIER,evidence_root=trusted_records) as verifier:
                attested=verifier.tool("co_partner_evidence_attest",attest)
                assert attested["ok"] and attested["result"]["verification"]=="VERIFIED",attested
                assert verifier.tool("co_partner_evidence_attest",attest)==attested
            assert not owner.tool("co_partner_delivery_confirm",confirm)["ok"]
            assert not owner.tool("co_partner_delivery_prepare",{**prepare,"idempotency_key":key(79)})["ok"]
            for n,ident in enumerate((VALIDATOR,REVIEWER2)):
                with Client(binary,db,ident,git_config=(registration["repository_url"],str(repo)),evidence_root=trusted_records) as reviewer:
                    refreshed=reviewer.tool("co_partner_work_item_claim",{"project_id":project,"idempotency_key":key(80+n*2),"work_item_id":val2["work_item"]["id"],"phase":"REVIEW"})
                    assert refreshed["ok"] and refreshed["result"]["claimed"],refreshed
                    ex=refreshed["result"]["assignment"]["execution"]
                    settled=reviewer.tool("co_partner_review_submit",{**second_approve,"idempotency_key":key(81+n*2),"execution_id":ex["id"],"fence":ex["fence"]})
                    assert settled["ok"] and settled["result"]["work_item"]["state"]==("QUEUED" if n==0 else "APPROVED"),settled
            final_authorized=owner.tool("co_partner_delivery_prepare",{**prepare,"idempotency_key":key(84)})
            assert final_authorized["ok"],final_authorized
            confirm={**confirm,"delivery_id":final_authorized["result"]["id"],"idempotency_key":key(85)}
            manual=owner.tool("co_partner_evidence_attest",{**attest,"idempotency_key":key(86),"kind":"DELIVERY","source":"MANUAL_ATTEST","check_key":None})
            assert manual["ok"] and manual["result"]["verification"]=="REPORTED" and manual["result"]["provider_revision"] is None,manual
            with Client(binary,db,ADMIN,admin=True) as admin:
                change={"principal_id":REVIEWER2,"idempotency_key":key(87),"expected_revision":"1","engine":"other-engine","capabilities":["review"],"enabled":True,"reason":"maintenance"}
                assert admin.tool("co_partner_executor_register",change)["ok"]
                assert not owner.tool("co_partner_delivery_prepare",{**prepare,"idempotency_key":key(88)})["ok"]
                assert not owner.tool("co_partner_delivery_confirm",confirm)["ok"]
                assert admin.tool("co_partner_executor_register",{**change,"expected_revision":"2","idempotency_key":key(89),"engine":"test-engine"})["ok"]
            assert not owner.tool("co_partner_delivery_confirm",confirm)["ok"]
            final_authorized=owner.tool("co_partner_delivery_prepare",{**prepare,"idempotency_key":key(90)})
            assert final_authorized["ok"],final_authorized
            confirm={**confirm,"delivery_id":final_authorized["result"]["id"],"idempotency_key":key(91)}
            # A second independent verifier can attest the very same authoritative head.
            assert owner.tool("co_partner_project_member_set",{"project_id":project,"principal_id":STRANGER,"idempotency_key":key(97),"expected_revision":"13","roles":["OWNER","VERIFIER"],"enabled":True,"reason":"maintenance"})["ok"]
            with Client(binary,db,STRANGER,evidence_root=trusted_records) as backup:
                primary_attest={**attest,"idempotency_key":key(98),"source":"trusted-validator","source_check_ref":"latest-pass"}
                primary=backup.tool("co_partner_evidence_attest",primary_attest)
                assert primary["ok"],primary
                secondary_attest={**attest,"idempotency_key":key(99)}
                secondary_ok=backup.tool("co_partner_evidence_attest",secondary_attest)
                assert secondary_ok["ok"],secondary_ok
            assert owner.tool("co_partner_project_member_set",{"project_id":project,"principal_id":VERIFIER,"idempotency_key":key(92),"expected_revision":"14","roles":[],"enabled":False,"reason":"security incident"})["ok"]
            assert not owner.tool("co_partner_delivery_confirm",confirm)["ok"]
            # New verifier still proves every head; old reviews cite withdrawn verifier.
            assert not owner.tool("co_partner_delivery_prepare",{**prepare,"idempotency_key":key(93)})["ok"]
            with Client(binary,db,STRANGER,evidence_root=trusted_records) as backup:
                reopen=backup.tool("co_partner_evidence_attest",{**primary_attest,"idempotency_key":key(100)})
                assert reopen["ok"],reopen
            for n,ident in enumerate((VALIDATOR,REVIEWER2)):
                with Client(binary,db,ident,git_config=(registration["repository_url"],str(repo)),evidence_root=trusted_records) as reviewer:
                    refreshed=reviewer.tool("co_partner_work_item_claim",{"project_id":project,"idempotency_key":key(101+n*2),"work_item_id":val2["work_item"]["id"],"phase":"REVIEW"})
                    assert refreshed["ok"] and refreshed["result"]["claimed"],refreshed
                    ex=refreshed["result"]["assignment"]["execution"]
                    proof={**second_approve,"idempotency_key":key(102+n*2),"execution_id":ex["id"],"fence":ex["fence"],"criterion_results":[{"criterion_id":"c1","conclusion":"PASS","evidence_ids":[primary["result"]["id"]]}]}
                    settled=reviewer.tool("co_partner_review_submit",proof)
                    assert settled["ok"] and settled["result"]["work_item"]["state"]==("QUEUED" if n==0 else "APPROVED"),settled
            final_authorized=owner.tool("co_partner_delivery_prepare",{**prepare,"idempotency_key":key(95)})
            assert final_authorized["ok"],final_authorized
            old_confirm={**confirm,"delivery_id":final_authorized["result"]["id"],"idempotency_key":key(96)}
            assert not owner.tool("co_partner_delivery_confirm",old_confirm)["ok"] # cites revoked evidence
            confirm={**old_confirm,"evidence_ids":[primary["result"]["id"],secondary_ok["result"]["id"]]}
            if Client.enable_local_merge:
                closed=owner.tool("co_partner_delivery_confirm",{**confirm,"idempotency_key":key(900),"outcome":"FAILED","observed_sha":None,"evidence_ids":[]})
                assert closed["ok"],closed
                external=owner.tool("co_partner_delivery_prepare",{**prepare,"idempotency_key":key(901),"mode":"VERIFIED_MERGE"})
                assert external["ok"] and external["result"]["state"]=="AUTHORIZED",external
                assert git("rev-parse","refs/heads/main")==base
                unknown=owner.tool("co_partner_delivery_confirm",{**confirm,"delivery_id":external["result"]["id"],"idempotency_key":key(920),"outcome":"UNKNOWN","observed_sha":None,"evidence_ids":[]})
                assert unknown["ok"] and unknown["result"]["delivery"]["state"]=="UNKNOWN",unknown
                failed=owner.tool("co_partner_delivery_confirm",{**confirm,"delivery_id":external["result"]["id"],"idempotency_key":key(921),"expected_revision":unknown["result"]["delivery"]["revision"],"outcome":"FAILED","observed_sha":None,"evidence_ids":[]})
                assert failed["ok"] and failed["result"]["delivery"]["state"]=="FAILED",failed
                external=owner.tool("co_partner_delivery_prepare",{**prepare,"idempotency_key":key(922),"mode":"VERIFIED_MERGE"})
                assert external["ok"] and external["result"]["id"]!=unknown["result"]["delivery"]["id"],external
                confirm={**confirm,"delivery_id":external["result"]["id"],"idempotency_key":key(902)}
                assert not owner.tool("co_partner_delivery_confirm",confirm)["ok"] # no external effect yet
                git("update-ref","refs/heads/main",fixed_candidate,base)
                git("update-ref","refs/heads/main",base,fixed_candidate)
                assert not owner.tool("co_partner_delivery_confirm",{**confirm,"idempotency_key":key(923),"outcome":"FAILED","observed_sha":None,"evidence_ids":[]})["ok"]
                git("update-ref","refs/heads/main",fixed_candidate,base)
                if args.external_crash_after_fact:
                    # Actual process kill during immutable fact -> current gate -> settlement.
                    # Many unrelated valid provider records make the current independent scan
                    # long enough for a separate SQLite observer to deterministically see the committed fact.
                    import sqlite3,time
                    for i in range(2500):
                        unrelated=json.loads((trusted_records/"latest-pass.json").read_text())
                        unrelated["project_id"]="unrelated-"+str(i)
                        f=trusted_records/f"crash-window-{i}.json";f.write_text(json.dumps(unrelated));f.chmod(0o600)
                    victim=Client(binary,db,OWNER,git_config=(registration["repository_url"],str(repo)),evidence_root=trusted_records)
                    failure=[]
                    def send_confirm():
                        try: victim.tool("co_partner_delivery_confirm",confirm)
                        except BaseException as exc: failure.append(type(exc).__name__)
                    waiter=threading.Thread(target=send_confirm,daemon=True);waiter.start()
                    observed_window=False
                    with sqlite3.connect(db,timeout=5,isolation_level=None) as observer:
                        deadline=time.monotonic()+15
                        while time.monotonic()<deadline:
                            fact=observer.execute("SELECT state FROM external_operations WHERE delivery_id=?",(confirm["delivery_id"],)).fetchone()
                            delivery=observer.execute("SELECT state FROM deliveries WHERE id=?",(confirm["delivery_id"],)).fetchone()
                            if fact==("SUCCEEDED",) and delivery==("AUTHORIZED",):
                                victim.process.kill();victim.process.wait(timeout=5);observed_window=True;break
                            if delivery==("ACCEPTED",): break
                            time.sleep(.001)
                        assert observed_window,"Did not catch actual post-fact pre-settlement window"
                        assert observer.execute("SELECT state FROM deliveries WHERE id=?",(confirm["delivery_id"],)).fetchone()==("AUTHORIZED",)
                        assert observer.execute("SELECT state FROM external_operations WHERE delivery_id=?",(confirm["delivery_id"],)).fetchone()==("SUCCEEDED",)
                    waiter.join(timeout=5)
                    assert failure and victim.process.returncode!=0
                    for f in trusted_records.glob("crash-window-*.json"):f.unlink()
                    with Client(binary,db,OWNER,git_config=(registration["repository_url"],str(repo)),evidence_root=trusted_records) as restarted:
                        accepted=restarted.tool("co_partner_delivery_confirm",confirm)
                        assert accepted["ok"] and accepted["result"]["run"]["state"]=="DONE",accepted
                    with sqlite3.connect(db) as observer:
                        assert observer.execute("SELECT COUNT(*) FROM audit_events WHERE aggregate_id=? AND event_type='EXTERNAL_FACT_RECORDED'",(confirm["delivery_id"],)).fetchone()[0]==1
                        assert observer.execute("SELECT COUNT(*) FROM audit_events WHERE aggregate_id=? AND event_type='EXTERNAL_DELIVERY_OBSERVED'",(confirm["delivery_id"],)).fetchone()[0]==1
                        assert observer.execute("SELECT COUNT(*) FROM idempotency_receipts WHERE project_id=? AND tool_name='co_partner_delivery_confirm' AND idempotency_key=?",(project,confirm["idempotency_key"])).fetchone()[0]==1
                    assert owner.tool("co_partner_delivery_confirm",confirm)==accepted
                    print("Actual confirm process killed after independent fact commit but before settlement; persistent fact recovered, accepted once, original receipt replayed.")
                    return
                if args.external_concurrent_confirm:
                    from concurrent.futures import ThreadPoolExecutor
                    import sqlite3
                    barrier=threading.Barrier(2,timeout=10)
                    def concurrent(_):
                        with Client(binary,db,OWNER,git_config=(registration["repository_url"],str(repo)),evidence_root=trusted_records) as c:
                            barrier.wait()
                            return c.tool("co_partner_delivery_confirm",confirm)
                    with ThreadPoolExecutor(max_workers=2) as pool: both=list(pool.map(concurrent,range(2)))
                    assert both[0]==both[1] and both[0]["ok"] and both[0]["result"]["run"]["state"]=="DONE",both
                    with sqlite3.connect(db) as observer:
                        assert observer.execute("SELECT COUNT(*) FROM audit_events WHERE aggregate_id=? AND event_type='EXTERNAL_FACT_RECORDED'",(confirm["delivery_id"],)).fetchone()[0]==1
                        assert observer.execute("SELECT COUNT(*) FROM audit_events WHERE aggregate_id=? AND event_type='EXTERNAL_DELIVERY_OBSERVED'",(confirm["delivery_id"],)).fetchone()[0]==1
                        assert observer.execute("SELECT COUNT(*) FROM idempotency_receipts WHERE project_id=? AND tool_name='co_partner_delivery_confirm' AND idempotency_key=?",(project,confirm["idempotency_key"])).fetchone()[0]==1
                    print("Two independent MCP confirm processes raced same key; both returned exact original receipt, one external fact and one accepted delivery.")
                    return
                if args.external_cancel_effect:
                    cancelled=owner.tool("co_partner_requirement_cancel",{"project_id":project,"run_id":run_id,"idempotency_key":key(930),"expected_revision":"1","reason":"maintenance"})
                    assert cancelled["ok"] and cancelled["result"]["run"]["state"]=="CANCELLING",cancelled
                    rows=owner.tool("co_partner_delivery_get",{"project_id":project,"run_id":run_id,"limit":100})["result"]["items"]
                    row=next(d for d in rows if d["id"]==confirm["delivery_id"])
                    assert row["state"]=="UNKNOWN",row
                    result=owner.tool("co_partner_delivery_confirm",{**confirm,"idempotency_key":key(931),"expected_revision":row["revision"]})
                    assert result["ok"] and result["result"]["delivery"]["state"]=="CANCELLED" and result["result"]["run"]["state"]=="CANCELLED",result
                    assert result["result"]["delivery"]["observed_sha"]==fixed_candidate
                    import sqlite3
                    with sqlite3.connect(db) as conn:assert conn.execute("SELECT state FROM external_operations WHERE delivery_id=?",(confirm["delivery_id"],)).fetchone()[0]=="SUCCEEDED"
                    assert not owner.tool("co_partner_delivery_prepare",{**prepare,"idempotency_key":key(932),"mode":"VERIFIED_MERGE"})["ok"]
                    print("Observed actual external effect after cancellation: factual SUCCEEDED, delivery/run CANCELLED, no DONE/repeated action.")
                    return
                if args.external_gate_failure or args.external_cancel_pending:
                    import sqlite3
                    # Faithful newer authoritative provider record: independent CI failure.
                    latest=json.loads((trusted_records/"latest-pass.json").read_text())
                    latest["provider_revision"]+=100
                    latest["conclusion"]="FAIL"
                    path=trusted_records/"external-failure.json"
                    path.write_text(json.dumps(latest));path.chmod(0o600)
                    result=owner.tool("co_partner_delivery_confirm",confirm)
                    assert result["ok"] and result["result"]["delivery"]["state"]=="UNKNOWN" and result["result"]["run"]["state"]!="DONE",result
                    assert result["result"]["delivery"]["observed_sha"]==fixed_candidate,result
                    with sqlite3.connect(db) as conn:
                        assert conn.execute("SELECT state FROM external_operations WHERE delivery_id=?",(confirm["delivery_id"],)).fetchone()[0]=="SUCCEEDED"
                    print("Real isolated Git merge was observed and persisted despite newer CI FAIL; run not DONE.")
                    # New explicit review must precede reauthorization of the same recorded fact.
                    denied=owner.tool("co_partner_delivery_prepare",{**prepare,"idempotency_key":key(903),"mode":"VERIFIED_MERGE"})
                    assert not denied["ok"],denied
                    latest["provider_revision"]+=1;latest["conclusion"]="PASS"
                    path=trusted_records/"external-recovery.json";path.write_text(json.dumps(latest));path.chmod(0o600)
                    with Client(binary,db,STRANGER,evidence_root=trusted_records) as backup:
                        recovered=backup.tool("co_partner_evidence_attest",{**primary_attest,"idempotency_key":key(904),"source_check_ref":"external-recovery"})
                        assert recovered["ok"],recovered
                    if args.external_cancel_pending:
                        current=owner.tool("co_partner_project_get",{"project_id":project})["result"]
                        revised=current["policy"]["policy"];revised["resource_policy"]["exclusive_keys"]=["project:pending-review-probe"]
                        changed=owner.tool("co_partner_project_policy_update",{"project_id":project,"idempotency_key":key(939),"expected_revision":current["project"]["revision"],"policy":revised,"reason":"maintenance"})
                        assert changed["ok"],changed
                        with Client(binary,db,REVIEWER2,git_config=(registration["repository_url"],str(repo)),evidence_root=trusted_records) as reviewer:
                            active=reviewer.tool("co_partner_work_item_claim",{"project_id":project,"idempotency_key":key(940),"work_item_id":val2["work_item"]["id"],"phase":"REVIEW"})
                            assert active["ok"] and active["result"]["claimed"],active
                            running=active["result"]["assignment"]["execution"]
                        cancelled=owner.tool("co_partner_requirement_cancel",{"project_id":project,"run_id":run_id,"idempotency_key":key(941),"expected_revision":"1","reason":"maintenance"})
                        assert cancelled["ok"] and cancelled["result"]["run"]["state"]=="CANCELLING",cancelled
                        row=next(d for d in owner.tool("co_partner_delivery_get",{"project_id":project,"run_id":run_id,"limit":100})["result"]["items"] if d["id"]==confirm["delivery_id"])
                        observed=owner.tool("co_partner_delivery_confirm",{**confirm,"idempotency_key":key(942),"expected_revision":row["revision"],"evidence_ids":[recovered["result"]["id"]]})
                        assert observed["ok"] and observed["result"]["delivery"]["state"]=="CANCELLED" and observed["result"]["run"]["state"]=="CANCELLING",observed
                        with sqlite3.connect(db) as dbconn:assert dbconn.execute("SELECT state FROM external_operations WHERE delivery_id=?",(confirm["delivery_id"],)).fetchone()==("SUCCEEDED",)
                        with sqlite3.connect(db) as dbconn:assert dbconn.execute("SELECT COUNT(*) FROM resource_reservations WHERE execution_id=? AND released_at_ms IS NULL",(running["id"],)).fetchone()[0]==1
                        stop=owner.tool("co_partner_evidence_attest",{"project_id":project,"idempotency_key":key(943),"run_id":run_id,"work_item_id":val2["work_item"]["id"],"execution_id":running["id"],"candidate_epoch":running["candidate_epoch"],"candidate_sha":fixed_candidate,"kind":"RECONCILIATION","source":"MANUAL_ATTEST","conclusion":"PASS","source_check_ref":"STOPPED","reason":"maintenance"})
                        assert stop["ok"],stop
                        rec={"project_id":project,"idempotency_key":key(944),"execution_id":running["id"],"outcome":"STOPPED","evidence_ids":[stop["result"]["id"]],"reason":"maintenance"}
                        reconciled=owner.tool("co_partner_execution_reconcile",rec)
                        assert reconciled["ok"] and reconciled["result"]["run"]["state"]=="CANCELLED",reconciled
                        assert owner.tool("co_partner_execution_reconcile",rec)==reconciled
                        with sqlite3.connect(db) as dbconn:assert dbconn.execute("SELECT COUNT(*) FROM resource_reservations WHERE execution_id=? AND released_at_ms IS NULL",(running["id"],)).fetchone()[0]==0
                        print("External effect terminal CANCELLED with factual SUCCEEDED; pending revoked review retained CANCELLING until independent stop reconciliation, then run CANCELLED.")
                        return
                    for n,ident in enumerate((VALIDATOR,REVIEWER2)):
                        with Client(binary,db,ident,git_config=(registration["repository_url"],str(repo)),evidence_root=trusted_records) as reviewer:
                            refreshed=reviewer.tool("co_partner_work_item_claim",{"project_id":project,"idempotency_key":key(905+n*2),"work_item_id":val2["work_item"]["id"],"phase":"REVIEW"})
                            assert refreshed["ok"] and refreshed["result"]["claimed"],refreshed
                            ex=refreshed["result"]["assignment"]["execution"]
                            proof={**second_approve,"idempotency_key":key(906+n*2),"execution_id":ex["id"],"fence":ex["fence"],"criterion_results":[{"criterion_id":"c1","conclusion":"PASS","evidence_ids":[recovered["result"]["id"]]}]}
                            settled=reviewer.tool("co_partner_review_submit",proof)
                            assert settled["ok"],settled
                    reauth=owner.tool("co_partner_delivery_prepare",{**prepare,"idempotency_key":key(909),"mode":"VERIFIED_MERGE"})
                    assert reauth["ok"] and reauth["result"]["id"]==confirm["delivery_id"] and reauth["result"]["state"]=="AUTHORIZED",reauth
                    final=owner.tool("co_partner_delivery_confirm",{**confirm,"idempotency_key":key(910),"expected_revision":reauth["result"]["revision"],"evidence_ids":[recovered["result"]["id"],secondary_ok["result"]["id"]]})
                    assert final["ok"] and final["result"]["run"]["state"]=="DONE",final
                    assert git("rev-parse","refs/heads/main")==fixed_candidate
                    print("Fresh CI + renewed two independent reviews + explicit OWNER reauthorization accepted the same observed effect, without second external action.")
                    return
                accepted=owner.tool("co_partner_delivery_confirm",confirm)
                assert accepted["ok"] and accepted["result"]["run"]["state"]=="DONE" and accepted["result"]["delivery"]["state"]=="ACCEPTED",accepted
                assert accepted["result"]["delivery"]["observed_sha"]==fixed_candidate
                assert owner.tool("co_partner_delivery_confirm",confirm)==accepted
                assert git("rev-parse","refs/heads/main")==fixed_candidate
            else:
                accepted=owner.tool("co_partner_delivery_confirm",confirm)
                assert accepted["ok"] and accepted["result"]["run"]["state"]=="DONE" and accepted["result"]["delivery"]["state"]=="ACCEPTED",accepted
                assert owner.tool("co_partner_delivery_confirm",confirm)==accepted
                assert git("rev-parse","refs/heads/main")==target_before
        with Client(binary,db,OWNER) as owner:
            filters={"project_id":project,"run_id":run_id,"limit":1}
            first=owner.tool("co_partner_delivery_get",filters)
            assert first["ok"] and len(first["result"]["items"])==1 and first["result"]["next_cursor"],first
            cursor=first["result"]["next_cursor"]
        with Client(binary,db,OWNER) as owner:
            second=owner.tool("co_partner_delivery_get",{**filters,"cursor":cursor})
            assert second["ok"] and second["result"]["items"][0]["id"]!=first["result"]["items"][0]["id"],second
            assert owner.tool("co_partner_delivery_get",{**filters,"cursor":cursor[:-1]+("A" if cursor[-1]!="A" else "B")})["error"]["code"]=="CURSOR_INVALID"
            assert owner.tool("co_partner_delivery_get",{**filters,"limit":2,"cursor":cursor})["error"]["code"]=="CURSOR_INVALID"
            # Sign an expired payload using the isolated fixture database's own test-only key.
            # No key or token value is logged; there is no API that exports the signing key.
            import base64,hashlib,hmac,sqlite3
            with sqlite3.connect(db) as fixture:
                signing_key=fixture.execute("SELECT signing_key FROM cursor_signing WHERE singleton=1").fetchone()[0]
            enc=cursor.split(".")[0]
            payload=json.loads(base64.urlsafe_b64decode(enc+"="*((-len(enc))%4)))
            payload["expires_ms"]=0
            expired_part=base64.urlsafe_b64encode(json.dumps(payload,separators=(",",":")).encode()).decode().rstrip("=")
            expired_tag=base64.urlsafe_b64encode(hmac.new(signing_key,expired_part.encode(),hashlib.sha256).digest()).decode().rstrip("=")
            assert owner.tool("co_partner_delivery_get",{**filters,"cursor":expired_part+"."+expired_tag})["error"]["code"]=="CURSOR_EXPIRED"
            assert owner.tool("co_partner_delivery_get",{**filters,"limit":101})["error"]["code"]=="INVALID_ARGUMENT"
            for name,filter_arg in [("co_partner_evidence_list",{"project_id":project,"work_item_id":val2["work_item"]["id"],"limit":1}),("co_partner_execution_list",{"project_id":project,"run_id":run_id,"limit":1})]:
                seen=set(); page=owner.tool(name,filter_arg)
                while True:
                    assert page["ok"],page
                    for item in page["result"]["items"]:
                        assert item["id"] not in seen
                        seen.add(item["id"])
                    next_cursor=page["result"]["next_cursor"]
                    if next_cursor is None:break
                    page=owner.tool(name,{**filter_arg,"cursor":next_cursor})
                assert len(seen)>=2
            projects=owner.tool("co_partner_project_list",{"enabled":True})
            assert projects["ok"] and project in [p["id"] for p in projects["result"]["items"]]
            executors=owner.tool("co_partner_executor_list",{"project_id":project,"phase":"REVIEW","enabled":True})
            assert executors["ok"] and len(executors["result"]["items"])>=2,executors
            done=owner.tool("co_partner_requirement_list",{"project_id":project,"status":"DONE"})
            assert done["ok"] and any(r["id"]==third["result"]["requirement"]["id"] for r in done["result"]["items"]),done
            assert all(r["derived_status"]=="DONE" for r in done["result"]["items"])
            history={"project_id":project,"requirement_id":req,"kind":"VERSIONS","limit":1}
            first_version=owner.tool("co_partner_requirement_history",history)
            assert first_version["ok"] and first_version["result"]["kind"]=="VERSIONS" and first_version["result"]["items"][0]["version"]=="1",first_version
            assert owner.tool("co_partner_requirement_history",{**history,"cursor":first_version["result"]["next_cursor"]})["result"]["items"][0]["version"]=="2"
            runs=owner.tool("co_partner_requirement_history",{**history,"kind":"RUNS"})
            assert runs["ok"] and runs["result"]["kind"]=="RUNS" and runs["result"]["items"][0]["state"]=="CANCELLED",runs
            done_items=owner.tool("co_partner_work_item_list",{"project_id":project,"run_id":run_id,"state":"DONE"})
            assert done_items["ok"] and len(done_items["result"]["items"])==1
            work=owner.tool("co_partner_work_item_get",{"project_id":project,"work_item_id":val2["work_item"]["id"]})
            assert work["ok"] and work["result"]["work_item"]["state"]=="DONE" and work["result"]["latest_execution"],work
            details=owner.tool("co_partner_execution_get",{"project_id":project,"execution_id":work["result"]["latest_execution"]["id"]})
            assert details["ok"] and details["result"]["execution"]["work_item_id"]==val2["work_item"]["id"],details
            reviews=owner.tool("co_partner_review_list",{"project_id":project,"work_item_id":val2["work_item"]["id"],"target_sha":fixed_candidate})
            assert reviews["ok"] and len(reviews["result"]["items"])>=4,reviews
            findings=owner.tool("co_partner_finding_list",{"project_id":project,"work_item_id":val2["work_item"]["id"],"status":"RESOLVED","severity":"HIGH"})
            assert findings["ok"] and findings["result"]["items"][0]["id"]==finding,findings
            audit=owner.tool("co_partner_audit_list",{"project_id":project,"aggregate_type":"DELIVERY","limit":1})
            assert audit["ok"] and audit["result"]["items"] and audit["result"]["next_cursor"],audit
            later=owner.tool("co_partner_audit_list",{"project_id":project,"aggregate_type":"DELIVERY","limit":1,"cursor":audit["result"]["next_cursor"]})
            assert later["ok"] and int(later["result"]["items"][0]["seq"])>int(audit["result"]["items"][0]["seq"]),later
            incremental=owner.tool("co_partner_audit_list",{"project_id":project,"aggregate_type":"DELIVERY","after_seq":audit["result"]["items"][0]["seq"],"limit":1})
            assert incremental["ok"] and incremental["result"]["items"][0]==later["result"]["items"][0]

        with Client(binary,db,STRANGER) as another_member:
            assert another_member.tool("co_partner_delivery_get",{**filters,"cursor":cursor})["error"]["code"]=="CURSOR_INVALID"
        with Client(binary,db,ADMIN,admin=True) as admin:
            assert admin.tool("co_partner_project_list",{})["result"]["items"]==[]
            for name,args in [("co_partner_requirement_list",{"project_id":project}),("co_partner_audit_list",{"project_id":project}),("co_partner_execution_get",{"project_id":project,"execution_id":details["result"]["execution"]["id"]}),("co_partner_executor_list",{"project_id":project})]:
                assert admin.tool(name,args)["error"]["code"]=="NOT_FOUND"
        with Client(binary,db,OWNER,git_config=(registration["repository_url"],str(repo))) as owner:
            fresh=owner.tool("co_partner_requirement_create",{**content,"idempotency_key":key(125),"external_ref":"wire-decision"})
            assert fresh["ok"],fresh
            activated_decision=owner.tool("co_partner_requirement_activate",{**proof_command,"idempotency_key":key(126),"requirement_id":fresh["result"]["requirement"]["id"]})
            assert activated_decision["ok"],activated_decision
            itemid=activated_decision["result"]["work_items"][0]["id"]
            with Client(binary,db,EXECUTOR,git_config=(registration["repository_url"],str(repo))) as worker:
                a=worker.tool("co_partner_work_item_claim",{**claim,"work_item_id":itemid,"idempotency_key":key(127)})
                assert a["ok"] and a["result"]["claimed"],a
                ex=a["result"]["assignment"]["execution"]
                query={"project_id":project,"idempotency_key":key(128),"execution_id":ex["id"],"fence":ex["fence"],"outcome":"NEEDS_INPUT","summary":"decision","decision_request":{"question":"Choose fixture option","options":[{"id":"a","label":"Option A"}],"allow_free_text":False}}
                waiting=worker.tool("co_partner_execution_report",query)
                assert waiting["ok"] and waiting["result"]["work_item"]["state"]=="NEEDS_INPUT",waiting
                decision=waiting["result"]["decision"]
                assert decision["status"]=="OPEN"
                assert worker.tool("co_partner_execution_report",query)==waiting
                assert not worker.tool("co_partner_execution_heartbeat",{"project_id":project,"idempotency_key":key(129),"execution_id":ex["id"],"fence":ex["fence"],"heartbeat_seq":"1"})["ok"]
                assert not worker.tool("co_partner_work_item_claim",{**claim,"work_item_id":itemid,"idempotency_key":key(130)})["result"]["claimed"]
            listing=owner.tool("co_partner_decision_list",{"project_id":project,"run_id":activated_decision["result"]["run"]["id"],"status":"OPEN"})
            assert listing["ok"] and listing["result"]["items"][0]["id"]==decision["id"]
            answer={"project_id":project,"idempotency_key":key(131),"expected_revision":"1","decision_id":decision["id"],"option_id":"not-an-option","reason":"maintenance"}
            assert not owner.tool("co_partner_decision_resolve",answer)["ok"]
            answer["option_id"]="a"
            resolved=owner.tool("co_partner_decision_resolve",answer)
            assert resolved["ok"] and resolved["result"]["work_item"]["state"]=="QUEUED" and resolved["result"]["decision"]["response"]["option_id"]=="a",resolved
            assert owner.tool("co_partner_decision_resolve",answer)==resolved
            with Client(binary,db,EXECUTOR,git_config=(registration["repository_url"],str(repo))) as worker:
                retried=worker.tool("co_partner_work_item_claim",{**claim,"work_item_id":itemid,"idempotency_key":key(132)})
                assert retried["ok"] and retried["result"]["claimed"],retried
                a=retried["result"]["assignment"]
                assert a["execution"]["id"]!=ex["id"] and int(a["execution"]["fence"])>int(ex["fence"])
                assert a["resolved_decisions"][0]["response"]["option_id"]=="a"
                failed=worker.tool("co_partner_execution_report",{"project_id":project,"idempotency_key":key(133),"execution_id":a["execution"]["id"],"fence":a["execution"]["fence"],"outcome":"FAILED","summary":"uncertain","external_ref":"unverified-external-task","failure_code":"TRANSIENT"})
                assert failed["ok"] and failed["result"]["work_item"]["state"]=="BLOCKED",failed
            assert not owner.tool("co_partner_work_item_pause",{"project_id":project,"idempotency_key":key(134),"expected_revision":failed["result"]["work_item"]["revision"],"work_item_id":itemid,"reason":"maintenance"})["ok"]
            manual_ext={**preattest,"idempotency_key":key(135),"run_id":a["run"]["id"],"work_item_id":itemid,"execution_id":a["execution"]["id"]}
            external_evidence=owner.tool("co_partner_evidence_attest",manual_ext)
            assert external_evidence["ok"],external_evidence
            assert not owner.tool("co_partner_execution_reconcile",{"project_id":project,"idempotency_key":key(136),"execution_id":a["execution"]["id"],"outcome":"STOPPED","evidence_ids":[external_evidence["result"]["id"]],"reason":"maintenance"})["ok"]
            retry_req=owner.tool("co_partner_requirement_create",{**content,"idempotency_key":key(137),"external_ref":"wire-safe-retry"})
            retry_run=owner.tool("co_partner_requirement_activate",{**proof_command,"idempotency_key":key(138),"requirement_id":retry_req["result"]["requirement"]["id"]})
            retry_id=retry_run["result"]["work_items"][0]["id"]
            with Client(binary,db,EXECUTOR,git_config=(registration["repository_url"],str(repo))) as worker:
                assigned_retry=worker.tool("co_partner_work_item_claim",{**claim,"work_item_id":retry_id,"idempotency_key":key(139)})["result"]["assignment"]
                failed_retry=worker.tool("co_partner_execution_report",{"project_id":project,"idempotency_key":key(140),"execution_id":assigned_retry["execution"]["id"],"fence":assigned_retry["execution"]["fence"],"outcome":"FAILED","summary":"local fixture failure","failure_code":"TRANSIENT"})
                assert failed_retry["ok"],failed_retry
            proof_retry=owner.tool("co_partner_evidence_attest",{**preattest,"idempotency_key":key(141),"run_id":assigned_retry["run"]["id"],"work_item_id":retry_id,"execution_id":assigned_retry["execution"]["id"]})
            assert proof_retry["ok"],proof_retry
            settled_retry=owner.tool("co_partner_execution_reconcile",{"project_id":project,"idempotency_key":key(142),"execution_id":assigned_retry["execution"]["id"],"outcome":"STOPPED","evidence_ids":[proof_retry["result"]["id"]],"reason":"maintenance"})
            assert settled_retry["ok"] and settled_retry["result"]["work_item"]["state"]=="RETRY_WAIT",settled_retry
            with Client(binary,db,EXECUTOR,git_config=(registration["repository_url"],str(repo))) as worker:
                assert not worker.tool("co_partner_work_item_claim",{**claim,"work_item_id":retry_id,"idempotency_key":key(143)})["result"]["claimed"]
                from datetime import datetime,timezone
                import time
                until=datetime.fromisoformat(settled_retry["result"]["work_item"]["available_at"])
                delay=(until-datetime.now(timezone.utc)).total_seconds()
                assert 0 < delay <= 12.1,delay
                time.sleep(delay+0.15)
                retried_after_stop=worker.tool("co_partner_work_item_claim",{**claim,"work_item_id":retry_id,"idempotency_key":key(144)})
                assert retried_after_stop["ok"] and retried_after_stop["result"]["claimed"],retried_after_stop
                assert int(retried_after_stop["result"]["assignment"]["execution"]["fence"])>int(assigned_retry["execution"]["fence"])

        with Client(binary,db,OWNER) as owner:
            revoked=owner.tool("co_partner_project_member_set",{"project_id":project,"principal_id":EXECUTOR,"idempotency_key":key(17),"expected_revision":"15","roles":[],"enabled":False,"reason":"security incident"})
            assert revoked["ok"],revoked
            cancelled=owner.tool("co_partner_requirement_cancel",{"project_id":project,"idempotency_key":key(119),"expected_revision":resumed["result"]["revision"],"run_id":assignment["run"]["id"],"reason":"maintenance"})
            assert cancelled["ok"] and cancelled["result"]["run"]["state"]=="CANCELLING" and assignment["execution"]["id"] in cancelled["result"]["outstanding_reconciliation_ids"],cancelled
            rec={"project_id":project,"idempotency_key":key(120),"execution_id":assignment["execution"]["id"],"outcome":"UNKNOWN","evidence_ids":[],"reason":"maintenance"}
            unknown=owner.tool("co_partner_execution_reconcile",rec)
            assert unknown["ok"] and unknown["result"]["run"]["state"]=="CANCELLING" and unknown["result"]["reconciliation_state"]=="PENDING",unknown
            assert not owner.tool("co_partner_execution_reconcile",{**rec,"idempotency_key":key(121),"outcome":"STOPPED"})["ok"]
            attested=owner.tool("co_partner_evidence_attest",{"project_id":project,"idempotency_key":key(122),"run_id":assignment["run"]["id"],"work_item_id":assignment["work_item"]["id"],"execution_id":assignment["execution"]["id"],"candidate_epoch":"0","kind":"RECONCILIATION","source":"MANUAL_ATTEST","conclusion":"PASS","source_check_ref":"STOPPED","reason":"maintenance"})
            assert attested["ok"] and attested["result"]["verification"]=="REPORTED",attested
            rec={**rec,"idempotency_key":key(123),"outcome":"STOPPED","evidence_ids":[attested["result"]["id"]]}
            assert not owner.tool("co_partner_execution_reconcile",{**rec,"outcome":"NO_EFFECT"})["ok"]
            reconciled=owner.tool("co_partner_execution_reconcile",rec)
            assert reconciled["ok"] and reconciled["result"]["run"]["state"]=="CANCELLED" and reconciled["result"]["reconciliation_state"]=="RESOLVED" and reconciled["result"]["work_item"]["state"]=="CANCELLED",reconciled
            assert owner.tool("co_partner_execution_reconcile",rec)==reconciled
        with Client(binary,db,EXECUTOR,git_config=(registration["repository_url"],str(repo))) as worker:
            assert not worker.tool("co_partner_work_item_claim",claim)["ok"]
            assert not worker.tool("co_partner_execution_heartbeat",{**heartbeat,"idempotency_key":key(20),"heartbeat_seq":"2"})["ok"]
        # Incompatible frozen/current retry windows must block, never retry early.
        with Client(binary,db,ADMIN,admin=True) as admin:
            retry_project=admin.tool("co_partner_project_register",{**registration,"idempotency_key":key(145),"slug":"retry-conflict"})["result"]["project"]["id"]
        with Client(binary,db,OWNER,git_config=(registration["repository_url"],str(repo))) as owner:
            membership=owner.tool("co_partner_project_member_set",{"project_id":retry_project,"principal_id":FIXER,"idempotency_key":key(146),"expected_revision":"1","roles":["DEVELOPER"],"enabled":True,"reason":"maintenance"})
            assert membership["ok"],membership
            draft=owner.tool("co_partner_requirement_create",{**content,"project_id":retry_project,"idempotency_key":key(147),"external_ref":"conflict-fixture"})
            act=owner.tool("co_partner_requirement_activate",{**proof_command,"project_id":retry_project,"idempotency_key":key(148),"requirement_id":draft["result"]["requirement"]["id"]})
            assert act["ok"],act
            wi=act["result"]["work_items"][0]["id"]
            with Client(binary,db,FIXER,git_config=(registration["repository_url"],str(repo))) as worker:
                a=worker.tool("co_partner_work_item_claim",{**claim,"project_id":retry_project,"idempotency_key":key(149),"work_item_id":wi})["result"]["assignment"]
                x=a["execution"]
                report=worker.tool("co_partner_execution_report",{"project_id":retry_project,"idempotency_key":key(150),"execution_id":x["id"],"fence":x["fence"],"outcome":"FAILED","summary":"fixture retry window","failure_code":"TRANSIENT"})
                assert report["ok"],report
            conflicting=policy()
            conflicting["retry"]["base_seconds"]=1
            conflicting["retry"]["max_seconds"]=5
            updated=owner.tool("co_partner_project_policy_update",{"project_id":retry_project,"idempotency_key":key(151),"expected_revision":"2","policy":conflicting,"reason":"maintenance"})
            assert updated["ok"],updated
            stop=owner.tool("co_partner_evidence_attest",{**preattest,"project_id":retry_project,"idempotency_key":key(152),"run_id":a["run"]["id"],"work_item_id":wi,"execution_id":x["id"]})
            assert stop["ok"],stop
            rec=owner.tool("co_partner_execution_reconcile",{"project_id":retry_project,"idempotency_key":key(153),"execution_id":x["id"],"outcome":"STOPPED","evidence_ids":[stop["result"]["id"]],"reason":"maintenance"})
            assert rec["ok"] and rec["result"]["work_item"]["state"]=="BLOCKED" and rec["result"]["work_item"]["blocked_reason"]=="RETRY_POLICY_CONFLICT",rec
            resume={"project_id":retry_project,"idempotency_key":key(154),"work_item_id":wi,"expected_revision":rec["result"]["work_item"]["revision"],"reason":"maintenance"}
            assert not owner.tool("co_partner_work_item_resume",resume)["ok"]
            corrected=owner.tool("co_partner_project_policy_update",{"project_id":retry_project,"idempotency_key":key(155),"expected_revision":"3","policy":policy(),"reason":"maintenance"})
            assert corrected["ok"],corrected
            restarted=owner.tool("co_partner_work_item_resume",resume)
            assert restarted["ok"] and restarted["result"]["state"]=="RETRY_WAIT",restarted
        # Frozen attempt budget exhaustion is explicit and recoverable only by a new Run.
        with Client(binary,db,ADMIN,admin=True) as admin:
            limits=policy();limits["review"]["min_distinct_approvals"]=1;limits["max_attempts_per_phase"]=1;limits["max_failed_attempts_per_item"]=1
            limit_project=admin.tool("co_partner_project_register",{**registration,"idempotency_key":key(960),"slug":"retry-exhaustion","policy":limits})["result"]["project"]["id"]
        with Client(binary,db,OWNER,git_config=(registration["repository_url"],str(repo))) as owner:
            assert owner.tool("co_partner_project_member_set",{"project_id":limit_project,"principal_id":FIXER,"idempotency_key":key(961),"expected_revision":"1","roles":["DEVELOPER"],"enabled":True,"reason":"maintenance"})["ok"]
            draft=owner.tool("co_partner_requirement_create",{**content,"project_id":limit_project,"idempotency_key":key(962),"external_ref":"limit-fixture"})["result"]["requirement"]
            request={"project_id":limit_project,"idempotency_key":key(963),"requirement_id":draft["id"],"expected_revision":draft["revision"],"version":"1","base_sha":base}
            act=owner.tool("co_partner_requirement_activate",request);assert act["ok"],act
            wi=act["result"]["work_items"][0]["id"]
            with Client(binary,db,FIXER,git_config=(registration["repository_url"],str(repo))) as worker:
                a=worker.tool("co_partner_work_item_claim",{"project_id":limit_project,"idempotency_key":key(964),"work_item_id":wi,"phase":"DEVELOP"})["result"]["assignment"]
                x=a["execution"]
                fail=worker.tool("co_partner_execution_report",{"project_id":limit_project,"idempotency_key":key(965),"execution_id":x["id"],"fence":x["fence"],"outcome":"FAILED","summary":"fixture exhaustion","failure_code":"TRANSIENT"})
                assert fail["ok"],fail
            stop=owner.tool("co_partner_evidence_attest",{**preattest,"project_id":limit_project,"idempotency_key":key(966),"run_id":a["run"]["id"],"work_item_id":wi,"execution_id":x["id"]})
            assert stop["ok"],stop
            rec=owner.tool("co_partner_execution_reconcile",{"project_id":limit_project,"idempotency_key":key(967),"execution_id":x["id"],"outcome":"STOPPED","evidence_ids":[stop["result"]["id"]],"reason":"maintenance"})
            assert rec["ok"] and rec["result"]["work_item"]["state"]=="BLOCKED" and rec["result"]["work_item"]["blocked_reason"]=="ATTEMPT_LIMIT_REACHED",rec
            assert not owner.tool("co_partner_work_item_resume",{"project_id":limit_project,"idempotency_key":key(968),"work_item_id":wi,"expected_revision":rec["result"]["work_item"]["revision"],"reason":"maintenance"})["ok"]
            with Client(binary,db,FIXER,git_config=(registration["repository_url"],str(repo))) as worker:
                nonclaim=worker.tool("co_partner_work_item_claim",{"project_id":limit_project,"idempotency_key":key(969),"work_item_id":wi,"phase":"DEVELOP"})
                assert nonclaim["ok"] and not nonclaim["result"]["claimed"],nonclaim
            cancelled=owner.tool("co_partner_requirement_cancel",{"project_id":limit_project,"idempotency_key":key(970),"run_id":a["run"]["id"],"expected_revision":rec["result"]["run"]["revision"],"reason":"maintenance"})
            assert cancelled["ok"] and cancelled["result"]["run"]["state"]=="CANCELLED",cancelled
            latest=owner.tool("co_partner_requirement_get",{"project_id":limit_project,"requirement_id":draft["id"]})["result"]["requirement"]
            rerun=owner.tool("co_partner_requirement_activate",{**request,"idempotency_key":key(971),"expected_revision":latest["revision"],"rerun_from":a["run"]["id"]})
            assert rerun["ok"] and rerun["result"]["run"]["id"]!=a["run"]["id"],rerun
            with Client(binary,db,FIXER,git_config=(registration["repository_url"],str(repo))) as worker:
                resumed=worker.tool("co_partner_work_item_claim",{"project_id":limit_project,"idempotency_key":key(972),"work_item_id":rerun["result"]["work_items"][0]["id"],"phase":"DEVELOP"})
                assert resumed["ok"] and resumed["result"]["claimed"],resumed
        print("Actual transient failure + STOPPED reconciliation exhausted frozen attempt budget: BLOCKED, resume/claim rejected, explicit cancelled Run and new rerun eligible.")
        print("MCP stdio 2025-11-25 initialize/tools/list/call: 42 implemented tools; original envelope replay across processes, version CAS, cross-project and forged actor rejection passed.")

if __name__=="__main__":
    main()
