//! Explicit operator-owned local evidence record; no untrusted URI or network.
#![cfg(target_os = "linux")]
use co_partner_infrastructure::{EvidenceExpectation, LocalEvidenceManager, TrustedEvidence};
use serde_json::json;
use std::{fs, os::unix::fs::PermissionsExt};
#[tokio::test]
async fn trusted_record_is_bound_to_exact_candidate_and_provider_version() {
    let dir = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap();
    let manager = LocalEvidenceManager::new(dir.path().into()).unwrap();
    let expected = EvidenceExpectation {
        repository_url: "https://example.invalid/project".into(),
        project_id: "project".into(),
        work_item_id: "item".into(),
        candidate_sha: "a".repeat(40),
        candidate_epoch: 1,
        kind: "TEST".into(),
        source: "trusted-validator".into(),
        check_key: "unit".into(),
        conclusion: "PASS".into(),
        sha256: None,
    };
    let record = json!({"repository_url":expected.repository_url,"project_id":expected.project_id,"work_item_id":expected.work_item_id,"candidate_sha":expected.candidate_sha,"candidate_epoch":1,"kind":"TEST","source":"trusted-validator","check_key":"unit","conclusion":"PASS","sha256":null,"provider_revision":9});
    let file = dir.path().join("fixture.json");
    fs::write(&file, serde_json::to_vec(&record).unwrap()).unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
    let proof = manager.verify("fixture", &expected).await.unwrap();
    assert_eq!(proof.provider_revision, 9);
    let mut newer = record.clone();
    newer["provider_revision"] = json!(10);
    newer["conclusion"] = json!("FAIL");
    let newest = dir.path().join("unreported-newer.json");
    fs::write(&newest, serde_json::to_vec(&newer).unwrap()).unwrap();
    fs::set_permissions(&newest, fs::Permissions::from_mode(0o600)).unwrap();
    let latest = manager
        .latest(&[co_partner_infrastructure::EvidenceScope::from(&expected)])
        .await
        .unwrap();
    assert_eq!(latest.len(), 1);
    assert_eq!(latest[0].provider_revision, 10);
    assert_eq!(latest[0].expectation.conclusion, "FAIL");
    let mut conflict = record.clone();
    conflict["provider_revision"] = json!(10);
    let conflict_file = dir.path().join("conflicting.json");
    fs::write(&conflict_file, serde_json::to_vec(&conflict).unwrap()).unwrap();
    fs::set_permissions(&conflict_file, fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(
        manager
            .latest(&[co_partner_infrastructure::EvidenceScope::from(&expected)])
            .await
            .unwrap()[0]
            .expectation
            .conclusion,
        "CONFLICT"
    );
    conflict["provider_revision"] = json!(11);
    fs::write(&conflict_file, serde_json::to_vec(&conflict).unwrap()).unwrap();
    assert_eq!(
        manager
            .latest(&[co_partner_infrastructure::EvidenceScope::from(&expected)])
            .await
            .unwrap()[0]
            .expectation
            .conclusion,
        "PASS"
    );
    let mut wrong = expected.clone();
    wrong.candidate_sha = "b".repeat(40);
    assert!(manager.verify("fixture", &wrong).await.is_err());
    assert!(manager.verify("../fixture", &expected).await.is_err());
    fs::set_permissions(&file, fs::Permissions::from_mode(0o666)).unwrap();
    assert!(manager.verify("fixture", &expected).await.is_err());
}
