use super::*;
use serde_json::json;
use std::{collections::VecDeque, sync::Mutex};
struct Fixture {
    responses: Mutex<VecDeque<Value>>,
    calls: Mutex<Vec<Vec<String>>>,
}
#[async_trait]
impl GitHubJson for Fixture {
    async fn get(&self, segments: &[&str], query: &[(&str, String)]) -> ControlResult<Value> {
        if segments.ends_with(&["workflows", "42", "runs"]) {
            assert_eq!(query.len(), 5);
            assert_eq!(query[0], ("head_sha", "a".repeat(40)));
            assert_eq!(query[1].0, "branch");
            assert!(!query[1].1.is_empty());
            assert_eq!(query[2].0, "event");
            assert!(matches!(query[2].1.as_str(), "push" | "workflow_dispatch"));
            assert_eq!(query[3], ("per_page", "100".into()));
            assert!(query[4]
                .1
                .parse::<u8>()
                .is_ok_and(|v| (1..=10).contains(&v)));
        }
        self.calls
            .lock()
            .unwrap()
            .push(segments.iter().map(|s| s.to_string()).collect());
        self.responses
            .lock()
            .unwrap()
            .pop_front()
            .ok_or_else(unavailable)
    }
}
fn binding() -> GitHubWorkflowBinding {
    GitHubWorkflowBinding {
        repository_url: "https://github.com/example/repo".into(),
        repository_id: 100,
        workflow_id: 42,
        workflow_blob_sha: "b".repeat(40),
        workflow_path: ".github/workflows/ci.yml".into(),
        source: "github-actions:42".into(),
        check_key: "ci".into(),
        allowed_events: vec!["push".into()],
    }
}
fn scope() -> EvidenceScope {
    EvidenceScope {
        repository_url: binding().repository_url,
        project_id: "project".into(),
        work_item_id: "item".into(),
        candidate_sha: "a".repeat(40),
        candidate_epoch: 1,
        kind: "CI".into(),
        source: "github-actions:42".into(),
        check_key: "ci".into(),
    }
}
fn run(id: i64, number: i64, attempt: i64, status: &str, conclusion: Option<&str>) -> Value {
    json!({"id":id,"workflow_id":42,"run_number":number,"run_attempt":attempt,"head_sha":"a".repeat(40),"head_branch":"work-test","created_at":"2026-12-24T00:00:10Z","path":".github/workflows/ci.yml@work-test","event":"push","status":status,"conclusion":conclusion,"repository":{"id":100,"full_name":"example/repo"},"head_repository":{"id":100,"full_name":"example/repo"}})
}
fn fresh() -> CandidateFreshness {
    CandidateFreshness {
        created_at_ms: chrono::DateTime::parse_from_rfc3339("2026-12-24T00:00:00Z")
            .unwrap()
            .timestamp_millis(),
        work_ref: "refs/heads/work-test".into(),
    }
}
fn workflow() -> Value {
    json!({"type":"file","path":".github/workflows/ci.yml","sha":"b".repeat(40)})
}
#[tokio::test]
async fn newest_run_number_attempt_and_terminal_phase_are_authoritative() {
    let old = run(50, 1, 1, "completed", Some("success"));
    let pending = run(77, 2, 2, "in_progress", None);
    let failed = run(77, 2, 2, "completed", Some("failure"));
    let api = Arc::new(Fixture {
        responses: Mutex::new(VecDeque::from([
            workflow(),
            json!({"total_count":2,"workflow_runs":[old.clone(),pending.clone()]}),
            workflow(),
            json!({"total_count":2,"workflow_runs":[old.clone(),pending]}),
            workflow(),
            json!({"total_count":2,"workflow_runs":[failed.clone(),old.clone()]}),
            workflow(),
            json!({"total_count":2,"workflow_runs":[failed.clone(),old]}),
            workflow(),
            failed,
        ])),
        calls: Mutex::new(vec![]),
    });
    let m = GitHubEvidenceManager::with_api(vec![binding()], api.clone()).unwrap();
    let s = scope();
    let first = m
        .latest_fresh(std::slice::from_ref(&s), &fresh())
        .await
        .unwrap()
        .pop()
        .unwrap();
    assert_eq!(first.expectation.conclusion, "UNKNOWN");
    let second = m
        .latest_fresh(std::slice::from_ref(&s), &fresh())
        .await
        .unwrap()
        .pop()
        .unwrap();
    assert_eq!(second.expectation.conclusion, "FAIL");
    assert!(second.provider_revision > first.provider_revision);
    assert_eq!(second.provider_subject, first.provider_subject);
    assert_eq!(
        m.verify_fresh("github-run:77:2", &second.expectation, &fresh())
            .await
            .unwrap(),
        second
    );
    assert_eq!(
        api.calls.lock().unwrap()[9],
        vec!["repos", "example", "repo", "actions", "runs", "77", "attempts", "2"]
    );
}
#[tokio::test]
async fn same_sha_new_epoch_rejects_old_run_and_accepts_fresh_unique_branch() {
    let old = run(77, 2, 1, "completed", Some("success"));
    let mut new = run(78, 3, 1, "completed", Some("success"));
    new["created_at"] = json!("2026-12-24T00:00:30Z");
    new["head_branch"] = json!("work-new");
    new["path"] = json!(".github/workflows/ci.yml@work-new");
    let mut s = scope();
    s.candidate_epoch = 2;
    let fresh = CandidateFreshness {
        created_at_ms: chrono::DateTime::parse_from_rfc3339("2026-12-24T00:00:20Z")
            .unwrap()
            .timestamp_millis(),
        work_ref: "refs/heads/work-new".into(),
    };
    let api = Arc::new(Fixture {
        responses: Mutex::new(VecDeque::from([
            workflow(),
            old,
            workflow(),
            json!({"total_count":1,"workflow_runs":[new.clone()]}),
            workflow(),
            json!({"total_count":1,"workflow_runs":[new]}),
        ])),
        calls: Mutex::new(vec![]),
    });
    let m = GitHubEvidenceManager::with_api(vec![binding()], api).unwrap();
    let expected = EvidenceExpectation {
        repository_url: s.repository_url.clone(),
        project_id: s.project_id.clone(),
        work_item_id: s.work_item_id.clone(),
        candidate_sha: s.candidate_sha.clone(),
        candidate_epoch: s.candidate_epoch,
        kind: s.kind.clone(),
        source: s.source.clone(),
        check_key: s.check_key.clone(),
        conclusion: "PASS".into(),
        sha256: None,
    };
    assert!(m
        .verify_fresh("github-run:77:1", &expected, &fresh)
        .await
        .is_err());
    assert_eq!(
        m.latest_fresh(&[s], &fresh).await.unwrap()[0].expectation,
        expected
    );
}
#[tokio::test]
async fn stable_complete_pagination_and_multi_event_change_fail_closed() {
    let page1: Vec<_> = (1..=100)
        .map(|i| run(i, i, 1, "completed", Some("success")))
        .collect();
    let last = run(101, 101, 1, "completed", Some("failure"));
    let api = Arc::new(Fixture {
        responses: Mutex::new(VecDeque::from([
            workflow(),
            json!({"total_count":101,"workflow_runs":page1.clone()}),
            json!({"total_count":101,"workflow_runs":[last.clone()]}),
            workflow(),
            json!({"total_count":101,"workflow_runs":page1}),
            json!({"total_count":101,"workflow_runs":[last]}),
        ])),
        calls: Mutex::new(vec![]),
    });
    let m = GitHubEvidenceManager::with_api(vec![binding()], api).unwrap();
    assert_eq!(
        m.latest_fresh(&[scope()], &fresh()).await.unwrap()[0]
            .expectation
            .conclusion,
        "FAIL"
    );
    let a = run(2, 2, 1, "completed", Some("success"));
    let mut b = run(3, 3, 1, "completed", Some("failure"));
    b["event"] = json!("workflow_dispatch");
    let mut binding = binding();
    binding.allowed_events.push("workflow_dispatch".into());
    let api = Arc::new(Fixture {
        responses: Mutex::new(VecDeque::from([
            workflow(),
            json!({"total_count":1,"workflow_runs":[a.clone()]}),
            json!({"total_count":0,"workflow_runs":[]}),
            workflow(),
            json!({"total_count":1,"workflow_runs":[a]}),
            json!({"total_count":1,"workflow_runs":[b]}),
        ])),
        calls: Mutex::new(vec![]),
    });
    let m = GitHubEvidenceManager::with_api(vec![binding], api).unwrap();
    assert_eq!(
        m.latest_fresh(&[scope()], &fresh()).await.unwrap()[0]
            .expectation
            .conclusion,
        "CONFLICT"
    );
}
#[tokio::test]
async fn exact_external_merge_tree_and_release_digest_observation() {
    let base = "a".repeat(40);
    let candidate = "b".repeat(40);
    let merge = "c".repeat(40);
    let tree = "d".repeat(40);
    let identity = json!({"id":100,"full_name":"example/repo"});
    let target = json!({"ref":"refs/heads/main","object":{"type":"commit","sha":merge}});
    let candidate_commit = json!({"sha":candidate,"tree":{"sha":tree},"parents":[{"sha":base}]});
    let merged =
        json!({"sha":merge,"tree":{"sha":tree},"parents":[{"sha":base},{"sha":candidate}]});
    let ancestry = json!({"status":"ahead","merge_base_commit":{"sha":base}});
    let api = Arc::new(Fixture {
        responses: Mutex::new(VecDeque::from([
            identity.clone(),
            target.clone(),
            candidate_commit.clone(),
            merged.clone(),
            ancestry.clone(),
            target.clone(),
        ])),
        calls: Mutex::new(vec![]),
    });
    let m = GitHubDeliveryManager::with_api(&[binding()], api).unwrap();
    assert_eq!(
        m.observe_merge(
            &scope().repository_url,
            "refs/heads/main",
            &base,
            &candidate
        )
        .await
        .unwrap()
        .observed_sha,
        merge
    );
    let mut conflict = merged.clone();
    conflict["tree"]["sha"] = json!("e".repeat(40));
    let api = Arc::new(Fixture {
        responses: Mutex::new(VecDeque::from([
            identity.clone(),
            target.clone(),
            candidate_commit.clone(),
            conflict,
        ])),
        calls: Mutex::new(vec![]),
    });
    let m = GitHubDeliveryManager::with_api(&[binding()], api).unwrap();
    assert!(m
        .observe_merge(
            &scope().repository_url,
            "refs/heads/main",
            &base,
            &candidate
        )
        .await
        .is_err());
    let tag = json!({"ref":"refs/tags/v1","object":{"type":"commit","sha":candidate}});
    let digest = "f".repeat(64);
    let release = json!({"id":123,"draft":false,"prerelease":false,"published_at":"2026-12-24T00:00:30Z","tag_name":"v1"});
    let assets = json!([{"id":1,"name":"app.bin","size":10,"state":"uploaded","digest":format!("sha256:{digest}")}]);
    let api = Arc::new(Fixture {
        responses: Mutex::new(VecDeque::from([
            identity.clone(),
            target.clone(),
            candidate_commit,
            merged,
            ancestry,
            target.clone(),
            identity,
            release.clone(),
            assets.clone(),
            tag.clone(),
            release,
            assets,
            target,
            tag,
        ])),
        calls: Mutex::new(vec![]),
    });
    let m = GitHubDeliveryManager::with_api(&[binding()], api).unwrap();
    let proof = m
        .observe_release(
            &scope().repository_url,
            "refs/heads/main",
            &base,
            &candidate,
            &ReleaseExpectation {
                release_id: "123".into(),
                authorized_at_ms: fresh().created_at_ms,
                artifact_sha256: vec![digest.clone()],
            },
        )
        .await
        .unwrap();
    assert_eq!(proof.artifact_digests, vec![digest]);
    assert_eq!(proof.provider_ref, "github-release:123");
}
#[test]
fn release_snapshot_requires_fresh_exact_approved_assets() {
    let want = ReleaseExpectation {
        release_id: "123".into(),
        authorized_at_ms: fresh().created_at_ms,
        artifact_sha256: vec!["f".repeat(64)],
    };
    let release = json!({"id":123,"draft":false,"prerelease":false,"published_at":"2026-12-24T00:00:30Z","tag_name":"v1"});
    let asset = json!({"id":1,"name":"app.bin","size":10,"state":"uploaded","digest":format!("sha256:{}","f".repeat(64))});
    assert!(release_snapshot(&release, &json!([asset.clone()]), &want).is_ok());
    let mut old = release.clone();
    old["published_at"] = json!("2026-12-23T23:59:59Z");
    assert!(release_snapshot(&old, &json!([asset.clone()]), &want).is_err());
    let mut wrong = asset.clone();
    wrong["digest"] = json!(format!("sha256:{}", "e".repeat(64)));
    wrong["id"] = json!(2);
    assert!(release_snapshot(&release, &json!([wrong.clone()]), &want).is_err());
    assert!(release_snapshot(&release, &json!([asset.clone(), wrong]), &want).is_err());
    assert!(release_snapshot(&release, &json!([]), &want).is_err());
    let mut changed = asset.clone();
    changed["name"] = json!("different.bin");
    assert_ne!(
        release_snapshot(&release, &json!([asset]), &want).unwrap(),
        release_snapshot(&release, &json!([changed]), &want).unwrap()
    );
}
#[tokio::test]
async fn reject_mutated_workflow_and_recreated_repository() {
    let mut modified = workflow();
    modified["sha"] = json!("c".repeat(40));
    let mut reused_name = run(77, 2, 1, "completed", Some("success"));
    reused_name["repository"]["id"] = json!(101);
    let api = Arc::new(Fixture {
        responses: Mutex::new(VecDeque::from([
            modified,
            workflow(),
            json!({"total_count":1,"workflow_runs":[reused_name]}),
        ])),
        calls: Mutex::new(vec![]),
    });
    let manager = GitHubEvidenceManager::with_api(vec![binding()], api).unwrap();
    assert!(manager.latest_fresh(&[scope()], &fresh()).await.is_err());
    assert!(manager.latest_fresh(&[scope()], &fresh()).await.is_err());
}
#[tokio::test]
async fn reject_foreign_repo_wrong_path_missing_page_and_caller_selected_scope() {
    let mut wrong = run(77, 2, 1, "completed", Some("success"));
    wrong["head_repository"]["full_name"] = json!("fork/repo");
    let api = Arc::new(Fixture {
        responses: Mutex::new(VecDeque::from([
            workflow(),
            json!({"total_count":1,"workflow_runs":[wrong]}),
            workflow(),
            json!({"total_count":101,"workflow_runs":[run(77,2,1,"completed",Some("success"))]}),
        ])),
        calls: Mutex::new(vec![]),
    });
    let manager = GitHubEvidenceManager::with_api(vec![binding()], api).unwrap();
    assert!(manager.latest_fresh(&[scope()], &fresh()).await.is_err());
    assert!(manager.latest_fresh(&[scope()], &fresh()).await.is_err());
    let mut out = scope();
    out.repository_url = "https://evil.invalid/user/repo".into();
    assert!(manager
        .latest_fresh(&[out], &fresh())
        .await
        .unwrap()
        .is_empty());
    assert!(RepoName::parse("https://github.com/example/../repo").is_err());
}
