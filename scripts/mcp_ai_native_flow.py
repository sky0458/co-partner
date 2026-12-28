"""Real MCP + trusted local Git/provider qualification of AI-native workflow.
No production workspace, accounts, or keys. Provider fixture observes exact committed bytes.
"""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile

from mcp_stdio_smoke import (
    ADMIN, OWNER, EXECUTOR, VALIDATOR, REVIEWER2, STRANGER, Client, key, policy, legacy_fixture_policy,
)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    args = parser.parse_args()
    binary = str(Path(args.binary).resolve())
    Client.enable_local_merge = True
    with tempfile.TemporaryDirectory(prefix="co-partner-ai-flow-") as temporary:
        root = Path(temporary)
        db = str(root / "control.sqlite")
        repo, records = root / "repo", root / "provider"
        repo.mkdir(mode=0o700)
        records.mkdir(mode=0o700)
        url = "https://example.invalid/co-partner-ai-native"
        counter = 0

        def k():
            nonlocal counter
            counter += 1
            return key(counter)

        def git(*args):
            return subprocess.run(["git", "-C", str(repo), *args], check=True,
                                  capture_output=True, text=True).stdout.strip()

        def commit(title):
            git("-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid",
                "commit", "-m", title)
            return git("rev-parse", "HEAD")

        def client(actor, admin=False):
            return Client(binary, db, actor, admin=admin, git_config=(url, str(repo)), evidence_root=records)

        def invoke(c, name, data, *, error=None):
            response = c.tool("co_partner_" + name, data)
            if error:
                assert not response["ok"] and response["error"]["code"] == error, response
                return response
            assert response["ok"], response
            return response["result"]

        git("init", "--initial-branch=main")
        (repo / "base.txt").write_text("base\n")
        git("add", "base.txt")
        base = commit("base")
        git("remote", "add", "origin", url)
        env = {**os.environ, "CO_PARTNER_LOCAL_OPERATOR": "1"}
        for actor, kind in ((ADMIN, "human"), (OWNER, "human"), (STRANGER, "human"),
                            (EXECUTOR, "executor"), (VALIDATOR, "executor"), (REVIEWER2, "executor")):
            subprocess.run([binary, "provision-" + kind, db, actor, "ai-native-fixture", actor, actor],
                           env=env, check=True, capture_output=True)

        def create_project(admin, label, strict):
            pol = policy()
            pol["review"] = {"min_distinct_approvals": 1, "blocking_severities": ["BLOCKER", "HIGH"],
                             "independent": strict}
            pol["validation"]["required"][0]["allowed_sources"] = ["trusted-validator"]
            pol["allowed_capabilities"] = ["rust"]  # Ordinary phase labels not required.
            if strict:
                pol["workflow"] = {"independent_test": True}
            if not strict:
                del pol["review"]  # Defaults should permit the same Agent.
            # Default case intentionally omits workflow; server must select AI-native.
            result = invoke(admin, "project_register", {
                "idempotency_key": k(), "slug": label, "name": label, "repository_url": url,
                "target_ref": "refs/heads/main", "owner_principal_id": OWNER, "policy": pol})
            assert result["policy"]["policy"]["workflow"]["independent_test"] == strict
            return result["project"]["id"]

        with client(ADMIN, True) as admin:
            projects = [create_project(admin, "ai-default", False), create_project(admin, "ai-independent", True),
                        create_project(admin, "legacy-migrate", True), create_project(admin, "ai-tightened", False),
                        create_project(admin, "ai-review-tightened", False)]
            for actor in (EXECUTOR, VALIDATOR, REVIEWER2):
                invoke(admin, "executor_register", {
                    "principal_id": actor, "idempotency_key": k(), "engine": "test-engine",
                    "capabilities": ["rust"], "enabled": True, "reason": "maintenance"})

        legacy_fixture_policy(db, projects[2], 1)

        def grant(owner, project, actor, roles):
            revision = invoke(owner, "project_get", {"project_id": project})["project"]["revision"]
            invoke(owner, "project_member_set", {"project_id": project, "expected_revision": revision,
                "idempotency_key": k(), "principal_id": actor, "roles": roles, "enabled": True, "reason": "maintenance"})

        with client(OWNER) as owner:
            for index, project in enumerate(projects):
                grant(owner, project, EXECUTOR, ["DEVELOPER"])
                if index == 1:
                    # Each is a generic Agent; independence enforced by candidate and actual review actor.
                    grant(owner, project, REVIEWER2, ["DEVELOPER"])
                    grant(owner, project, VALIDATOR, ["DEVELOPER"])

        def claim(c, project, wi, phase, expect=True):
            result = invoke(c, "work_item_claim", {"project_id": project, "work_item_id": wi,
                            "phase": phase, "idempotency_key": k()})
            assert result["claimed"] == expect, result
            return result.get("assignment")

        def report(c, project, a, sha, *, error=None):
            return invoke(c, "execution_report", {"project_id": project, "idempotency_key": k(),
                "execution_id": a["execution"]["id"], "fence": a["execution"]["fence"],
                "outcome": "SUCCEEDED", "summary": "Fixture action completed", "candidate_sha": sha}, error=error)

        for index, project in enumerate(projects):
            strict = index == 1
            migrate = index == 2
            tighten = index == 3
            review_tighten = index == 4
            base = git("rev-parse", "refs/heads/main")
            with client(OWNER) as owner:
                req = invoke(owner, "requirement_create", {"project_id": project, "idempotency_key": k(),
                    "title": "Exact candidate", "body_markdown": "Create fixture text.",
                    "acceptance_criteria": [{"id": "c1", "text": "Committed text is correct"}]})
                result = invoke(owner, "requirement_activate", {"project_id": project, "idempotency_key": k(),
                    "requirement_id": req["requirement"]["id"], "version": "1", "expected_revision": "1", "base_sha": base})
            wi, run = result["work_items"][0]["id"], result["run"]["id"]

            with client(EXECUTOR) as dev, client(STRANGER) as stranger:
                invoke(stranger, "work_item_get", {"project_id": project, "work_item_id": wi}, error="NOT_FOUND")
                invoke(stranger, "work_item_claim", {"project_id": project, "work_item_id": wi,
                       "phase": "DEVELOP", "idempotency_key": k()}, error="NOT_FOUND")
                a = claim(dev, project, wi, "DEVELOP")
                if migrate:
                    with client(OWNER) as owner:
                        curr = invoke(owner, "project_get", {"project_id": project})
                        next_policy = curr["policy"]["policy"]
                        assert "workflow" not in next_policy and next_policy["review"]["independent"]
                        next_policy["workflow"] = {"independent_test": False}
                        next_policy["review"]["independent"] = False
                        command = {"project_id": project, "expected_revision": curr["project"]["revision"],
                            "idempotency_key": k(), "policy": next_policy, "reason": "migration fixture",
                            "migrate_run": {"run_id": run, "expected_run_revision": a["run"]["revision"]}}
                        invoke(owner, "project_policy_update", command, error="INVALID_TRANSITION")
                git("checkout", "--detach", base)
                name = f"candidate-{index}.txt"
                (repo / name).write_text("accepted\n")
                git("add", name)
                sha = commit(name)
                git("update-ref", a["workspace_spec"]["work_ref"], sha)
                settled = report(dev, project, a, sha)
                item = settled["work_item"]
                epoch = item["candidate_epoch"]
                if migrate:
                    assert item["phase"] == "VALIDATE" and item["state"] == "QUEUED", settled
                    # No run/attempt/candidate rewrite; owner CAS migrates the quiescent work.
                    with client(OWNER) as owner:
                        current = invoke(owner, "requirement_get", {"project_id": project,
                            "requirement_id": req["requirement"]["id"]})
                        command["migrate_run"]["expected_run_revision"] = current["run"]["revision"]
                        command["idempotency_key"] = k()
                        changed = invoke(owner, "project_policy_update", command)
                        assert changed["policy"]["version"] == "2"
                        current = invoke(owner, "work_item_get", {"project_id": project, "work_item_id": wi})
                        item = current["work_item"]
                        assert item["candidate_sha"] == sha and item["candidate_epoch"] == epoch
                        assert current["latest_execution"]["id"] == a["execution"]["id"]
                        assert current["latest_execution"]["state"] == "SUCCEEDED"
                assert item["phase"] == "REVIEW" and item["state"] == "QUEUED", settled
                claim(dev, project, wi, "VALIDATE", False)
                if strict:
                    claim(dev, project, wi, "REVIEW", False)

            reviewer = REVIEWER2 if strict else EXECUTOR
            with client(reviewer) as c:
                # Read-only eligibility and claim must agree.
                listed = invoke(c, "work_item_list", {"project_id": project, "phase": "REVIEW", "eligible_only": True})
                assert wi in [x["id"] for x in listed["items"]], listed
                r = claim(c, project, wi, "REVIEW")
                assert r["workspace_spec"]["checkout_sha"] == sha
                review = invoke(c, "review_submit", {"project_id": project, "idempotency_key": k(),
                    "execution_id": r["execution"]["id"], "fence": r["execution"]["fence"],
                    "target_sha": sha, "verdict": "APPROVE", "summary": "Reviewed exact candidate and criterion",
                    "findings": [], "resolved_finding_ids": [],
                    "criterion_results": [{"criterion_id": "c1", "conclusion": "PASS", "evidence_ids": []}]})
                assert review["work_item"]["phase"] == "VALIDATE" and review["work_item"]["state"] == "QUEUED", review
                if strict:
                    claim(c, project, wi, "VALIDATE", False)
            if strict:
                with client(EXECUTOR) as dev:
                    claim(dev, project, wi, "VALIDATE", False)

            tester = VALIDATOR if strict else EXECUTOR
            with client(tester) as t:
                v = claim(t, project, wi, "VALIDATE")
                assert v["workspace_spec"]["checkout_sha"] == sha
                report(t, project, v, sha, error="EVIDENCE_REQUIRED")
                evidence = invoke(t, "evidence_add", {"project_id": project, "idempotency_key": k(),
                    "execution_id": v["execution"]["id"], "fence": v["execution"]["fence"], "kind": "TEST",
                    "source": "trusted-validator", "check_key": "test", "candidate_sha": sha, "conclusion": "PASS"})
                assert evidence["verification"] == "REPORTED"
                verify = {"project_id": project, "idempotency_key": k(), "evidence_id": evidence["id"],
                          "verification": "VERIFIED", "source_check_ref": wi, "reason": "maintenance"}
                # A self-report alone cannot establish a verified result.
                failed = t.tool("co_partner_evidence_verify", verify)
                assert not failed["ok"], failed
                invoke(t, "evidence_verify", {**verify, "idempotency_key": k(), "verification": "REJECTED"},
                       error="FORBIDDEN")
                # Operator-controlled local provider records a real assertion of exact git bytes.
                assert git("show", f"{sha}:{name}") == "accepted"
                record = {"repository_url": url, "project_id": project, "work_item_id": wi,
                    "candidate_sha": sha, "candidate_epoch": int(epoch), "kind": "TEST", "source": "trusted-validator",
                    "check_key": "test", "conclusion": "PASS", "sha256": None, "provider_revision": 1}
                path = records / (wi + ".json")
                path.write_text(json.dumps(record))
                path.chmod(0o600)
                verification_request = {**verify, "idempotency_key": k()}
                verified = invoke(t, "evidence_verify", verification_request)
                assert verified["verification"] == "VERIFIED", verified
                attest = {"project_id": project, "idempotency_key": k(), "run_id": run,
                    "work_item_id": wi, "execution_id": v["execution"]["id"], "candidate_epoch": epoch,
                    "candidate_sha": sha, "kind": "TEST", "source": "trusted-validator",
                    "check_key": "test", "conclusion": "PASS", "source_check_ref": wi, "reason": "maintenance"}
                invoke(t, "evidence_attest", {**attest, "candidate_sha": "0"*40}, error="CANDIDATE_MISMATCH")
                invoke(t, "evidence_attest", {**attest, "idempotency_key": k(), "source": "MANUAL_ATTEST",
                    "kind": "DELIVERY", "source_check_ref": "ACCEPTED"}, error="FORBIDDEN")
                invoke(t, "evidence_attest", {**attest, "idempotency_key": k(), "check_key": "not-in-policy"}, error="FORBIDDEN")
                attestation_request = {**attest, "idempotency_key": k()}
                observed = invoke(t, "evidence_attest", attestation_request)
                assert observed["verification"] == "VERIFIED" and observed["verified_by"] == tester
                settled = report(t, project, v, sha)
                assert settled["work_item"]["phase"] == "DELIVER" and settled["work_item"]["state"] == "APPROVED", settled
                # Exact original idempotency receipts survive the phase transition,
                # but the same key cannot authorize a different payload.
                assert invoke(t, "evidence_verify", verification_request) == verified
                assert invoke(t, "evidence_attest", attestation_request) == observed
                invoke(t, "evidence_verify", {**verification_request, "reason": "different intent"}, error="IDEMPOTENCY_CONFLICT")
                invoke(t, "evidence_attest", {**attestation_request, "reason": "different intent"}, error="IDEMPOTENCY_CONFLICT")
                invoke(t, "delivery_prepare", {"project_id": project, "idempotency_key": k(), "run_id": run,
                    "expected_revision": "1", "candidate_sha": sha, "expected_target_sha": base,
                    "mode": "VERIFIED_MERGE", "reason": "maintenance"}, error="FORBIDDEN")
            if tighten:
                first_tester = tester
                with client(OWNER) as owner:
                    grant(owner, project, VALIDATOR, ["DEVELOPER"])
                    current = invoke(owner, "project_get", {"project_id": project})
                    next_policy = current["policy"]["policy"]
                    next_policy["workflow"]["independent_test"] = True
                    invoke(owner, "project_policy_update", {"project_id": project,
                        "idempotency_key": k(), "expected_revision": current["project"]["revision"],
                        "policy": next_policy, "reason": "tighten independent testing"})
                    latest = invoke(owner, "requirement_get", {"project_id": project, "requirement_id": req["requirement"]["id"]})
                    denied = owner.tool("co_partner_delivery_prepare", {"project_id": project,
                        "idempotency_key": k(), "run_id": run, "expected_revision": latest["run"]["revision"],
                        "candidate_sha": sha, "expected_target_sha": base, "mode": "VERIFIED_MERGE",
                        "reason": "maintenance"})
                    assert not denied["ok"], denied
                    waiting = invoke(owner, "work_item_get", {"project_id": project, "work_item_id": wi})["work_item"]
                    assert waiting["phase"] == "VALIDATE" and waiting["state"] == "QUEUED", waiting
                    assert waiting["candidate_sha"] == sha and waiting["candidate_epoch"] == epoch
                with client(first_tester) as old_tester:
                    claim(old_tester, project, wi, "VALIDATE", False)
                tester = VALIDATOR
                with client(tester) as t:
                    v2 = claim(t, project, wi, "VALIDATE")
                    assert v2["workspace_spec"]["checkout_sha"] == sha
                    # A new actor cannot simply republish the previous actor's
                    # PASS as a new independent test execution.
                    report(t, project, v2, sha, error="EVIDENCE_REQUIRED")
                    stale_request = {**attestation_request, "idempotency_key": k(),
                                     "execution_id": v2["execution"]["id"]}
                    # Rebinding the previous trusted proof to the new execution
                    # cannot turn an old observation into a new independent test.
                    stale = t.tool("co_partner_evidence_attest", stale_request)
                    if stale["ok"]:
                        assert stale["result"]["provider_revision"] == "1", stale
                    else:
                        assert stale["error"]["code"] in ("EVIDENCE_REQUIRED", "EVIDENCE_UNVERIFIED"), stale
                    report(t, project, v2, sha, error="EVIDENCE_REQUIRED")
                    # A genuinely fresh provider result on the same candidate.
                    assert git("show", f"{sha}:{name}") == "accepted"
                    record["provider_revision"] = 2
                    path.write_text(json.dumps(record))
                    path.chmod(0o600)
                    attestation_request = {**attestation_request, "idempotency_key": k(),
                                           "execution_id": v2["execution"]["id"]}
                    verified = invoke(t, "evidence_attest", attestation_request)
                    assert verified["verification"] == "VERIFIED" and verified["provider_revision"] == "2"
                    assert verified["verified_by"] == tester
                    retested = report(t, project, v2, sha)
                    assert retested["work_item"]["phase"] == "DELIVER"
                    assert retested["work_item"]["state"] == "APPROVED"
            if review_tighten:
                with client(OWNER) as owner:
                    grant(owner, project, REVIEWER2, ["DEVELOPER"])
                    current = invoke(owner, "project_get", {"project_id": project})
                    next_policy = current["policy"]["policy"]
                    next_policy["review"]["independent"] = True
                    assert next_policy["review"]["min_distinct_approvals"] == 1
                    assert not next_policy["workflow"]["independent_test"]
                    invoke(owner, "project_policy_update", {"project_id": project, "idempotency_key": k(),
                        "expected_revision": current["project"]["revision"], "policy": next_policy,
                        "reason": "tighten independent review"})
                    latest = invoke(owner, "requirement_get", {"project_id": project, "requirement_id": req["requirement"]["id"]})
                    denied = owner.tool("co_partner_delivery_prepare", {"project_id": project,
                        "idempotency_key": k(), "run_id": run, "expected_revision": latest["run"]["revision"],
                        "candidate_sha": sha, "expected_target_sha": base, "mode": "VERIFIED_MERGE", "reason": "maintenance"})
                    assert not denied["ok"], denied
                    waiting = invoke(owner, "work_item_get", {"project_id": project, "work_item_id": wi})["work_item"]
                    assert waiting["phase"] == "REVIEW" and waiting["state"] == "QUEUED", waiting
                    assert waiting["candidate_epoch"] == epoch and waiting["candidate_sha"] == sha
                with client(EXECUTOR) as old_reviewer:
                    claim(old_reviewer, project, wi, "REVIEW", False)
                    claim(old_reviewer, project, wi, "VALIDATE", False)
                reviewer = REVIEWER2
                with client(reviewer) as c:
                    r2 = claim(c, project, wi, "REVIEW")
                    assert r2["workspace_spec"]["checkout_sha"] == sha
                    rereview = invoke(c, "review_submit", {"project_id": project, "idempotency_key": k(),
                        "execution_id": r2["execution"]["id"], "fence": r2["execution"]["fence"],
                        "target_sha": sha, "verdict": "APPROVE", "summary": "Independent re-review after policy tightening",
                        "findings": [], "resolved_finding_ids": [],
                        "criterion_results": [{"criterion_id": "c1", "conclusion": "PASS", "evidence_ids": []}]})
                    assert rereview["work_item"]["phase"] == "VALIDATE" and rereview["work_item"]["state"] == "QUEUED"
                with client(tester) as t:
                    v2 = claim(t, project, wi, "VALIDATE")
                    assert v2["workspace_spec"]["checkout_sha"] == sha
                    assert git("show", f"{sha}:{name}") == "accepted"
                    record["provider_revision"] = 2
                    path.write_text(json.dumps(record))
                    path.chmod(0o600)
                    attestation_request = {**attestation_request, "idempotency_key": k(), "execution_id": v2["execution"]["id"]}
                    verified = invoke(t, "evidence_attest", attestation_request)
                    assert verified["verification"] == "VERIFIED" and verified["provider_revision"] == "2"
                    retested = report(t, project, v2, sha)
                    assert retested["work_item"]["phase"] == "DELIVER" and retested["work_item"]["state"] == "APPROVED"
            with client(OWNER) as owner:
                latest = invoke(owner, "requirement_get", {"project_id": project, "requirement_id": req["requirement"]["id"]})
                delivery = invoke(owner, "delivery_prepare", {"project_id": project, "idempotency_key": k(),
                    "run_id": run, "expected_revision": latest["run"]["revision"], "candidate_sha": sha, "expected_target_sha": base,
                    "mode": "VERIFIED_MERGE", "reason": "maintenance"})
                git("update-ref", "refs/heads/main", sha, base)
                final = invoke(owner, "delivery_confirm", {"project_id": project, "idempotency_key": k(),
                    "delivery_id": delivery["id"], "expected_revision": delivery["revision"],
                    "outcome": "ACCEPTED", "observed_sha": sha, "evidence_ids": [verified["id"]], "reason": "maintenance"})
                assert final["run"]["state"] == "DONE", final
                executions = invoke(owner, "execution_list", {"project_id": project, "run_id": run})["items"]
                assert len(executions) == (5 if review_tighten else 4 if tighten else 3), executions
                assert {e["actor_id"] for e in executions if e["phase"] == "DEVELOP"} == {EXECUTOR}
                assert {e["actor_id"] for e in executions if e["phase"] == "REVIEW"} == (
                    {EXECUTOR, REVIEWER2} if review_tighten else {reviewer})
                assert {e["actor_id"] for e in executions if e["phase"] == "VALIDATE"} == (
                    {EXECUTOR, VALIDATOR} if tighten else {tester}), executions
                # A receipt is not a transferable capability. Revocation takes
                # effect even when the original key and request remain known.
                rev = invoke(owner, "project_get", {"project_id": project})["project"]["revision"]
                invoke(owner, "project_member_set", {"project_id": project, "expected_revision": rev,
                    "idempotency_key": k(), "principal_id": tester, "roles": [], "enabled": False, "reason": "maintenance"})
            with client(tester) as revoked:
                if not tighten:
                    invoke(revoked, "evidence_verify", verification_request, error="NOT_FOUND")
                invoke(revoked, "evidence_attest", attestation_request, error="NOT_FOUND")
        print("Actual MCP default same-agent and explicitly independent reviewer/tester and quiescent legacy migration, and both current-policy tightening recovery flows: exact SHA, no premature validation/delivery, no cross-project access, trusted evidence and owner-only delivery PASS")


if __name__ == "__main__":
    main()
