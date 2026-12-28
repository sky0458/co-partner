use super::*;
#[tokio::test]
async fn report_develop_success_requires_real_scoped_candidate() {
    const EXECUTOR: &str = "00000000-0000-4000-8000-000000000005";
    const VALIDATOR: &str = "00000000-0000-4000-8000-000000000006";
    let (dir, _store, domain) = fixture().await;
    let repo = private_test_dir();
    let path = repo.path();
    fn git(path: &std::path::Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .current_dir(path)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{:?}", out.stderr);
        String::from_utf8(out.stdout).unwrap().trim().into()
    }
    git(path, &["init", "--initial-branch=main"]);
    git(
        path,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "--allow-empty",
            "-m",
            "base",
        ],
    );
    let base = git(path, &["rev-parse", "HEAD"]);
    let mut p = project_command(700);
    p.policy.allowed_paths = vec!["src/**".into()];
    p.policy.resource_policy.exclusive_keys = vec!["project:report-test".into()];
    git(path, &["remote", "add", "origin", &p.repository_url]);
    let domain = domain.with_trusted_git(Arc::new(
        co_partner::manager::LocalGitManager::new(p.repository_url.clone(), path.into()).unwrap(),
    ));
    let evidence_dir = private_test_dir();
    let domain = domain.with_trusted_evidence(Arc::new(
        co_partner::manager::LocalEvidenceManager::new(evidence_dir.path().into()).unwrap(),
    ));
    domain
        .identity()
        .provision_local_executor(LocalExecutor {
            id: EXECUTOR.into(),
            issuer: "test-issuer".into(),
            subject: "report-worker".into(),
            display_name: "report-worker".into(),
        })
        .await
        .unwrap();
    domain
        .project()
        .executor_register(
            &auth(ADMIN, true),
            ExecutorRegister {
                principal_id: EXECUTOR.into(),
                idempotency_key: key(701),
                engine: "test-engine".into(),
                model_label: None,
                capabilities: vec!["develop".into()],
                enabled: true,
                expected_revision: None,
                reason: "maintenance".into(),
            },
        )
        .await
        .unwrap();
    let project = domain
        .project()
        .project_register(&auth(ADMIN, true), p)
        .await
        .unwrap()
        .result
        .project;
    // This test deliberately locks the old validation-before-review behavior.
    // Construct the pre-upgrade policy before any run has been created.
    let pool = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new().filename(dir.path().join("test.db")),
    )
    .await
    .unwrap();
    let raw: String = sqlx::query_scalar(
        "SELECT policy_json FROM project_policies WHERE project_id=? AND version=1",
    )
    .bind(&project.id)
    .fetch_one(&pool)
    .await
    .unwrap();
    let mut old: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert!(old.as_object_mut().unwrap().remove("workflow").is_some());
    let raw = serde_json::to_string(&old).unwrap();
    use sha2::Digest;
    let digest = hex::encode(sha2::Sha256::digest(raw.as_bytes()));
    sqlx::query(
        "UPDATE project_policies SET policy_json=?,digest=? WHERE project_id=? AND version=1",
    )
    .bind(raw)
    .bind(digest)
    .bind(&project.id)
    .execute(&pool)
    .await
    .unwrap();
    pool.close().await;
    domain
        .project()
        .project_member_set(
            &auth(OWNER, false),
            ProjectMemberSet {
                project_id: project.id.clone(),
                idempotency_key: key(702),
                expected_revision: "1".into(),
                principal_id: EXECUTOR.into(),
                roles: vec![ProjectRole::Developer],
                enabled: true,
                reason: "maintenance".into(),
            },
        )
        .await
        .unwrap();
    domain
        .identity()
        .provision_local_executor(LocalExecutor {
            id: VALIDATOR.into(),
            issuer: "test-issuer".into(),
            subject: "validator".into(),
            display_name: "validator".into(),
        })
        .await
        .unwrap();
    domain
        .project()
        .executor_register(
            &auth(ADMIN, true),
            ExecutorRegister {
                principal_id: VALIDATOR.into(),
                idempotency_key: key(711),
                engine: "test-engine".into(),
                model_label: None,
                capabilities: vec!["validate".into(), "review".into()],
                enabled: true,
                expected_revision: None,
                reason: "maintenance".into(),
            },
        )
        .await
        .unwrap();
    domain
        .project()
        .project_member_set(
            &auth(OWNER, false),
            ProjectMemberSet {
                project_id: project.id.clone(),
                idempotency_key: key(712),
                expected_revision: "2".into(),
                principal_id: VALIDATOR.into(),
                roles: vec![
                    ProjectRole::Validator,
                    ProjectRole::Verifier,
                    ProjectRole::Reviewer,
                ],
                enabled: true,
                reason: "maintenance".into(),
            },
        )
        .await
        .unwrap();
    domain
        .project()
        .project_member_set(
            &auth(OWNER, false),
            ProjectMemberSet {
                project_id: project.id.clone(),
                idempotency_key: key(713),
                expected_revision: "3".into(),
                principal_id: STRANGER.into(),
                roles: vec![ProjectRole::Verifier],
                enabled: true,
                reason: "maintenance".into(),
            },
        )
        .await
        .unwrap();
    domain
        .project()
        .project_member_set(
            &auth(OWNER, false),
            ProjectMemberSet {
                project_id: project.id.clone(),
                idempotency_key: key(714),
                expected_revision: "4".into(),
                principal_id: EXECUTOR.into(),
                roles: vec![ProjectRole::Developer, ProjectRole::Reviewer],
                enabled: true,
                reason: "maintenance".into(),
            },
        )
        .await
        .unwrap();
    let req = domain
        .requirement()
        .requirement_create(&auth(OWNER, false), requirement_command(&project.id, 703))
        .await
        .unwrap()
        .result
        .requirement;
    let activated = domain
        .requirement()
        .requirement_activate(
            &auth(OWNER, false),
            RequirementActivate {
                project_id: project.id.clone(),
                idempotency_key: key(704),
                expected_revision: "1".into(),
                requirement_id: req.id,
                version: "1".into(),
                base_sha: base.clone(),
                plan: None,
                rerun_from: None,
            },
        )
        .await
        .unwrap()
        .result;
    let claim = domain
        .dispatch()
        .work_item_claim(
            &auth(EXECUTOR, false),
            WorkItemClaim {
                project_id: project.id.clone(),
                idempotency_key: key(705),
                work_item_id: Some(activated.work_items[0].id.clone()),
                phase: None,
                capabilities: None,
                lease_seconds: None,
            },
        )
        .await
        .unwrap()
        .result;
    let assignment = match claim {
        ClaimResult::Claimed { assignment, .. } => assignment,
        _ => panic!("claim required"),
    };
    let pool = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new().filename(dir.path().join("test.db")),
    )
    .await
    .unwrap();
    let occupied:i64=sqlx::query_scalar("SELECT COUNT(*) FROM resource_reservations WHERE execution_id=? AND released_at_ms IS NULL").bind(&assignment.execution.id).fetch_one(&pool).await.unwrap();
    assert_eq!(occupied, 1);
    let report = ExecutionReport {
        project_id: project.id.clone(),
        idempotency_key: key(706),
        execution_id: assignment.execution.id.clone(),
        fence: assignment.execution.fence.clone(),
        outcome: ReportOutcome::Succeeded,
        summary: "completed".into(),
        external_ref: None,
        candidate_sha: Some("f".repeat(40)),
        evidence_ids: vec![],
        failure_code: None,
        decision_request: None,
    };
    assert_eq!(
        domain
            .execution()
            .execution_report(&auth(EXECUTOR, false), report.clone())
            .await
            .unwrap_err()
            .code,
        ErrorCode::EvidenceUnverified
    );
    git(path, &["checkout", "--detach", &base]);
    std::fs::write(path.join("outside.txt"), "outside").unwrap();
    git(path, &["add", "outside.txt"]);
    git(
        path,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-m",
            "outside",
        ],
    );
    let outside = git(path, &["rev-parse", "HEAD"]);
    git(
        path,
        &["update-ref", &assignment.workspace_spec.work_ref, &outside],
    );
    assert_eq!(
        domain
            .execution()
            .execution_report(
                &auth(EXECUTOR, false),
                ExecutionReport {
                    candidate_sha: Some(outside),
                    ..report.clone()
                }
            )
            .await
            .unwrap_err()
            .code,
        ErrorCode::CandidateMismatch
    );
    git(path, &["checkout", "--detach", &base]);
    std::fs::create_dir(path.join("src")).unwrap();
    std::fs::write(path.join("src/good.rs"), "// change").unwrap();
    git(path, &["add", "src/good.rs"]);
    git(
        path,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-m",
            "within",
        ],
    );
    let good = git(path, &["rev-parse", "HEAD"]);
    git(
        path,
        &["update-ref", &assignment.workspace_spec.work_ref, &good],
    );
    let report = ExecutionReport {
        candidate_sha: Some(good.clone()),
        ..report
    };
    let reported = domain
        .execution()
        .execution_report(&auth(EXECUTOR, false), report.clone())
        .await
        .unwrap();
    assert_eq!(reported.result.work_item.phase, WorkPhase::Validate);
    assert_eq!(reported.result.work_item.candidate_sha, Some(good.clone()));
    assert_eq!(reported.result.execution.state, ExecutionState::Succeeded);
    assert_eq!(
        domain
            .execution()
            .execution_report(&auth(EXECUTOR, false), report)
            .await
            .unwrap(),
        reported
    );
    let occupied:i64=sqlx::query_scalar("SELECT COUNT(*) FROM resource_reservations WHERE execution_id=? AND released_at_ms IS NULL").bind(&assignment.execution.id).fetch_one(&pool).await.unwrap();
    assert_eq!(occupied, 0);
    let validator = domain
        .dispatch()
        .work_item_claim(
            &auth(VALIDATOR, false),
            WorkItemClaim {
                project_id: project.id.clone(),
                idempotency_key: key(715),
                work_item_id: Some(reported.result.work_item.id.clone()),
                phase: Some(WorkPhase::Validate),
                capabilities: None,
                lease_seconds: None,
            },
        )
        .await
        .unwrap()
        .result;
    let ClaimResult::Claimed {
        assignment: val, ..
    } = validator
    else {
        panic!("actual VALIDATE claim required");
    };
    assert_eq!(val.workspace_spec.checkout_sha, good);
    let verify_report = ExecutionReport {
        project_id: project.id.clone(),
        idempotency_key: key(716),
        execution_id: val.execution.id.clone(),
        fence: val.execution.fence.clone(),
        outcome: ReportOutcome::Succeeded,
        summary: "completed".into(),
        external_ref: None,
        candidate_sha: Some(good.clone()),
        evidence_ids: vec![],
        failure_code: None,
        decision_request: None,
    };
    assert_eq!(
        domain
            .execution()
            .execution_report(&auth(VALIDATOR, false), verify_report.clone())
            .await
            .unwrap_err()
            .code,
        ErrorCode::EvidenceRequired
    );
    let outcomes = [
        (2, EvidenceConclusion::Fail, "FAIL"),
        (1, EvidenceConclusion::Pass, "PASS"),
        (3, EvidenceConclusion::Pass, "PASS"),
    ];
    for (i, (revision, conclusion, label)) in outcomes.into_iter().enumerate() {
        let evidence = domain
            .evidence()
            .evidence_add(
                &auth(VALIDATOR, false),
                EvidenceAdd {
                    project_id: project.id.clone(),
                    idempotency_key: key(720 + i as u32),
                    execution_id: val.execution.id.clone(),
                    fence: val.execution.fence.clone(),
                    kind: EvidenceKind::Test,
                    source: "trusted-validator".into(),
                    check_key: Some("test".into()),
                    external_ref: None,
                    uri: None,
                    sha256: None,
                    conclusion,
                    metadata: None,
                    candidate_sha: Some(good.clone()),
                },
            )
            .await
            .unwrap()
            .result;
        assert_eq!(evidence.verification, EvidenceVerification::Reported);
        let reference = format!("check-{i}");
        let record = serde_json::json!({"repository_url":project.repository_url,"project_id":project.id,"work_item_id":val.work_item.id,"candidate_sha":good,"candidate_epoch":1,"kind":"TEST","source":"trusted-validator","check_key":"test","conclusion":label,"sha256":null,"provider_revision":revision});
        use std::os::unix::fs::PermissionsExt;
        let file = evidence_dir.path().join(format!("{reference}.json"));
        std::fs::write(&file, serde_json::to_vec(&record).unwrap()).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        let command = EvidenceVerify {
            project_id: project.id.clone(),
            idempotency_key: key(730 + i as u32),
            evidence_id: evidence.id.clone(),
            verification: EvidenceVerification::Verified,
            source_check_ref: reference,
            reason: "maintenance".into(),
        };
        assert_eq!(
            domain
                .evidence()
                .evidence_verify(&auth(VALIDATOR, false), command.clone())
                .await
                .unwrap_err()
                .code,
            ErrorCode::Forbidden
        );
        let verified = domain
            .evidence()
            .evidence_verify(&auth(STRANGER, false), command)
            .await
            .unwrap()
            .result;
        assert_eq!(verified.verification, EvidenceVerification::Verified);
        assert_eq!(verified.provider_revision, Some(revision.to_string()));
        if i < 2 {
            assert_eq!(
                domain
                    .execution()
                    .execution_report(&auth(VALIDATOR, false), verify_report.clone())
                    .await
                    .unwrap_err()
                    .code,
                ErrorCode::EvidenceRequired
            );
        }
    }
    // The provider can advance without any client report. Gate must directly observe this
    // failure, and a rolled-back/missing authority record must not restore an older PASS.
    let authority_record = |revision: i64, conclusion: &str| serde_json::json!({"repository_url":project.repository_url,"project_id":project.id,"work_item_id":val.work_item.id,"candidate_sha":good,"candidate_epoch":1,"kind":"TEST","source":"trusted-validator","check_key":"test","conclusion":conclusion,"sha256":null,"provider_revision":revision});
    use std::os::unix::fs::PermissionsExt;
    let hidden = evidence_dir.path().join("unreported-fail.json");
    std::fs::write(
        &hidden,
        serde_json::to_vec(&authority_record(4, "FAIL")).unwrap(),
    )
    .unwrap();
    std::fs::set_permissions(&hidden, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(
        domain
            .execution()
            .execution_report(&auth(VALIDATOR, false), verify_report.clone())
            .await
            .unwrap_err()
            .code,
        ErrorCode::EvidenceRequired
    );
    let head: (i64, String) = sqlx::query_as(
        "SELECT provider_revision,conclusion FROM evidence_provider_heads WHERE work_item_id=?",
    )
    .bind(&val.work_item.id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(head, (4, "FAIL".into()));
    std::fs::remove_file(&hidden).unwrap();
    assert_eq!(
        domain
            .execution()
            .execution_report(&auth(VALIDATOR, false), verify_report.clone())
            .await
            .unwrap_err()
            .code,
        ErrorCode::EvidenceRequired
    );
    let fresh = evidence_dir.path().join("fresh-pass.json");
    std::fs::write(
        &fresh,
        serde_json::to_vec(&authority_record(5, "PASS")).unwrap(),
    )
    .unwrap();
    std::fs::set_permissions(&fresh, std::fs::Permissions::from_mode(0o600)).unwrap();
    let fresh_evidence = domain
        .evidence()
        .evidence_add(
            &auth(VALIDATOR, false),
            EvidenceAdd {
                project_id: project.id.clone(),
                idempotency_key: key(741),
                execution_id: val.execution.id.clone(),
                fence: val.execution.fence.clone(),
                kind: EvidenceKind::Test,
                source: "trusted-validator".into(),
                check_key: Some("test".into()),
                external_ref: None,
                uri: None,
                sha256: None,
                conclusion: EvidenceConclusion::Pass,
                metadata: None,
                candidate_sha: Some(good.clone()),
            },
        )
        .await
        .unwrap()
        .result;
    domain
        .evidence()
        .evidence_verify(
            &auth(STRANGER, false),
            EvidenceVerify {
                project_id: project.id.clone(),
                idempotency_key: key(742),
                evidence_id: fresh_evidence.id,
                verification: EvidenceVerification::Verified,
                source_check_ref: "fresh-pass".into(),
                reason: "maintenance".into(),
            },
        )
        .await
        .unwrap();
    // Same highest revision with contradictory records must persist CONFLICT even if
    // one conflicting file is subsequently removed.
    let conflict_file = evidence_dir.path().join("same-rev-conflict.json");
    std::fs::write(
        &conflict_file,
        serde_json::to_vec(&authority_record(5, "FAIL")).unwrap(),
    )
    .unwrap();
    std::fs::set_permissions(&conflict_file, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(
        domain
            .execution()
            .execution_report(&auth(VALIDATOR, false), verify_report.clone())
            .await
            .unwrap_err()
            .code,
        ErrorCode::EvidenceRequired
    );
    let head: (i64, String) = sqlx::query_as(
        "SELECT provider_revision,conclusion FROM evidence_provider_heads WHERE work_item_id=?",
    )
    .bind(&val.work_item.id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(head, (5, "CONFLICT".into()));
    std::fs::remove_file(&conflict_file).unwrap();
    assert_eq!(
        domain
            .execution()
            .execution_report(&auth(VALIDATOR, false), verify_report.clone())
            .await
            .unwrap_err()
            .code,
        ErrorCode::EvidenceRequired
    );
    let newer = evidence_dir.path().join("newer-pass.json");
    std::fs::write(
        &newer,
        serde_json::to_vec(&authority_record(6, "PASS")).unwrap(),
    )
    .unwrap();
    std::fs::set_permissions(&newer, std::fs::Permissions::from_mode(0o600)).unwrap();
    let newer_evidence = domain
        .evidence()
        .evidence_add(
            &auth(VALIDATOR, false),
            EvidenceAdd {
                project_id: project.id.clone(),
                idempotency_key: key(745),
                execution_id: val.execution.id.clone(),
                fence: val.execution.fence.clone(),
                kind: EvidenceKind::Test,
                source: "trusted-validator".into(),
                check_key: Some("test".into()),
                external_ref: None,
                uri: None,
                sha256: None,
                conclusion: EvidenceConclusion::Pass,
                metadata: None,
                candidate_sha: Some(good.clone()),
            },
        )
        .await
        .unwrap()
        .result;
    domain
        .evidence()
        .evidence_verify(
            &auth(STRANGER, false),
            EvidenceVerify {
                project_id: project.id.clone(),
                idempotency_key: key(746),
                evidence_id: newer_evidence.id,
                verification: EvidenceVerification::Verified,
                source_check_ref: "newer-pass".into(),
                reason: "maintenance".into(),
            },
        )
        .await
        .unwrap();
    let reviewed = domain
        .execution()
        .execution_report(&auth(VALIDATOR, false), verify_report)
        .await
        .unwrap()
        .result;
    assert_eq!(reviewed.work_item.phase, WorkPhase::Review);
    let contributor = domain
        .dispatch()
        .work_item_claim(
            &auth(EXECUTOR, false),
            WorkItemClaim {
                project_id: project.id.clone(),
                idempotency_key: key(740),
                work_item_id: Some(reviewed.work_item.id.clone()),
                phase: Some(WorkPhase::Review),
                capabilities: None,
                lease_seconds: None,
            },
        )
        .await
        .unwrap()
        .result;
    assert!(matches!(contributor, ClaimResult::NotClaimed { .. }));
    let late = evidence_dir.path().join("late-fail.json");
    std::fs::write(
        &late,
        serde_json::to_vec(&authority_record(7, "FAIL")).unwrap(),
    )
    .unwrap();
    std::fs::set_permissions(&late, std::fs::Permissions::from_mode(0o600)).unwrap();
    let review = WorkItemClaim {
        project_id: project.id.clone(),
        idempotency_key: key(743),
        work_item_id: Some(reviewed.work_item.id.clone()),
        phase: Some(WorkPhase::Review),
        capabilities: None,
        lease_seconds: None,
    };
    let denied = domain
        .dispatch()
        .work_item_claim(&auth(VALIDATOR, false), review.clone())
        .await
        .unwrap()
        .result;
    assert!(matches!(denied, ClaimResult::NotClaimed { .. }));
    std::fs::remove_file(&late).unwrap();
    let still_denied = domain
        .dispatch()
        .work_item_claim(
            &auth(VALIDATOR, false),
            WorkItemClaim {
                idempotency_key: key(744),
                ..review
            },
        )
        .await
        .unwrap()
        .result;
    assert!(matches!(still_denied, ClaimResult::NotClaimed { .. }));
    let req = domain
        .requirement()
        .requirement_create(&auth(OWNER, false), requirement_command(&project.id, 707))
        .await
        .unwrap()
        .result
        .requirement;
    let activated = domain
        .requirement()
        .requirement_activate(
            &auth(OWNER, false),
            RequirementActivate {
                project_id: project.id.clone(),
                idempotency_key: key(708),
                expected_revision: "1".into(),
                requirement_id: req.id,
                version: "1".into(),
                base_sha: base,
                plan: None,
                rerun_from: None,
            },
        )
        .await
        .unwrap()
        .result;
    let second = domain
        .dispatch()
        .work_item_claim(
            &auth(EXECUTOR, false),
            WorkItemClaim {
                project_id: project.id.clone(),
                idempotency_key: key(709),
                work_item_id: Some(activated.work_items[0].id.clone()),
                phase: None,
                capabilities: None,
                lease_seconds: None,
            },
        )
        .await
        .unwrap()
        .result;
    let ClaimResult::Claimed {
        assignment: second, ..
    } = second
    else {
        panic!("expected new lease");
    };
    let pending = domain
        .execution()
        .execution_report(
            &auth(EXECUTOR, false),
            ExecutionReport {
                project_id: project.id.clone(),
                idempotency_key: key(710),
                execution_id: second.execution.id.clone(),
                fence: second.execution.fence.clone(),
                outcome: ReportOutcome::Failed,
                summary: "unknown tool result".into(),
                external_ref: Some("provider-job-1".into()),
                candidate_sha: None,
                evidence_ids: vec![],
                failure_code: Some(FailureCode::Transient),
                decision_request: None,
            },
        )
        .await
        .unwrap()
        .result;
    assert_eq!(pending.work_item.state, WorkState::Blocked);
    assert!(pending
        .execution
        .external_ref
        .as_ref()
        .is_some_and(|r| r.starts_with("unverified-sha256:") && !r.contains("provider-job-1")));
    let occupied:i64=sqlx::query_scalar("SELECT COUNT(*) FROM resource_reservations WHERE execution_id=? AND released_at_ms IS NULL").bind(&second.execution.id).fetch_one(&pool).await.unwrap();
    assert_eq!(occupied, 1);
    pool.close().await;
}
