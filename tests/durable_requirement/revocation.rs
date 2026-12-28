use super::*;
#[tokio::test]
async fn actual_live_profile_and_policy_revocation_and_current_resource() {
    const EXECUTOR: &str = "00000000-0000-4000-8000-000000000005";
    let (dir, _store, domain) = fixture().await;
    let gitdir = private_test_dir();
    fn git(path: &std::path::Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .current_dir(path)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success());
        String::from_utf8(out.stdout).unwrap().trim().into()
    }
    git(gitdir.path(), &["init", "--initial-branch=main"]);
    git(
        gitdir.path(),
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
    let base = git(gitdir.path(), &["rev-parse", "HEAD"]);
    let project_command = project_command(500);
    let original_policy = project_command.policy.clone();
    git(
        gitdir.path(),
        &["remote", "add", "origin", &project_command.repository_url],
    );
    let domain = domain.with_trusted_git(Arc::new(
        co_partner::manager::LocalGitManager::new(
            project_command.repository_url.clone(),
            gitdir.path().to_owned(),
        )
        .unwrap(),
    ));
    domain
        .identity()
        .provision_local_executor(LocalExecutor {
            id: EXECUTOR.into(),
            issuer: "test-issuer".into(),
            subject: "security-worker".into(),
            display_name: "security-worker".into(),
        })
        .await
        .unwrap();
    let profile = ExecutorRegister {
        principal_id: EXECUTOR.into(),
        idempotency_key: key(501),
        engine: "test-engine".into(),
        model_label: None,
        capabilities: vec!["develop".into()],
        enabled: true,
        expected_revision: None,
        reason: "maintenance".into(),
    };
    domain
        .project()
        .executor_register(&auth(ADMIN, true), profile.clone())
        .await
        .unwrap();
    let project = domain
        .project()
        .project_register(&auth(ADMIN, true), project_command)
        .await
        .unwrap()
        .result
        .project;
    domain
        .project()
        .project_member_set(
            &auth(OWNER, false),
            ProjectMemberSet {
                project_id: project.id.clone(),
                idempotency_key: key(502),
                expected_revision: "1".into(),
                principal_id: EXECUTOR.into(),
                roles: vec![ProjectRole::Developer],
                enabled: true,
                reason: "maintenance".into(),
            },
        )
        .await
        .unwrap();
    let mut tasks = Vec::new();
    for i in 0..3 {
        let req = domain
            .requirement()
            .requirement_create(
                &auth(OWNER, false),
                requirement_command(&project.id, 510 + i),
            )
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
                    idempotency_key: key(520 + i),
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
        tasks.push(activated.work_items[0].id.clone());
    }
    let claim_command = |item: String, n| WorkItemClaim {
        project_id: project.id.clone(),
        idempotency_key: key(n),
        work_item_id: Some(item),
        phase: Some(WorkPhase::Develop),
        capabilities: None,
        lease_seconds: Some(300),
    };
    let pool = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new().filename(dir.path().join("test.db")),
    )
    .await
    .unwrap();
    sqlx::query("CREATE TRIGGER fault_claim BEFORE INSERT ON audit_events WHEN NEW.event_type='ITEM_CLAIMED' BEGIN SELECT RAISE(ABORT,'claim fault'); END").execute(&pool).await.unwrap();
    assert!(domain
        .dispatch()
        .work_item_claim(&auth(EXECUTOR, false), claim_command(tasks[0].clone(), 530))
        .await
        .is_err());
    let zero: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM executions")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(zero, 0);
    let fence: (i64, String) = sqlx::query_as("SELECT fence_seq,state FROM work_items WHERE id=?")
        .bind(&tasks[0])
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(fence, (0, "QUEUED".into()));
    sqlx::query("DROP TRIGGER fault_claim")
        .execute(&pool)
        .await
        .unwrap();
    let first = domain
        .dispatch()
        .work_item_claim(&auth(EXECUTOR, false), claim_command(tasks[0].clone(), 530))
        .await
        .unwrap()
        .result;
    let first = match first {
        ClaimResult::Claimed { assignment, .. } => assignment,
        _ => panic!("actual claim expected"),
    };
    let expiry: i64 = sqlx::query_scalar("SELECT lease_expires_at_ms FROM executions WHERE id=?")
        .bind(&first.execution.id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(expiry > chrono::Utc::now().timestamp_millis());
    domain
        .project()
        .executor_register(
            &auth(ADMIN, true),
            ExecutorRegister {
                idempotency_key: key(531),
                expected_revision: Some("1".into()),
                enabled: false,
                ..profile.clone()
            },
        )
        .await
        .unwrap();
    let status: (String, String) =
        sqlx::query_as("SELECT state,reconciliation_state FROM executions WHERE id=?")
            .bind(&first.execution.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(status, ("REVOKED".into(), "PENDING".into()));
    domain
        .project()
        .executor_register(
            &auth(ADMIN, true),
            ExecutorRegister {
                idempotency_key: key(532),
                expected_revision: Some("2".into()),
                enabled: true,
                ..profile
            },
        )
        .await
        .unwrap();
    assert!(domain
        .dispatch()
        .work_item_claim(&auth(EXECUTOR, false), claim_command(tasks[0].clone(), 530))
        .await
        .is_err());
    let second = domain
        .dispatch()
        .work_item_claim(&auth(EXECUTOR, false), claim_command(tasks[1].clone(), 533))
        .await
        .unwrap()
        .result;
    let second = match second {
        ClaimResult::Claimed { assignment, .. } => assignment,
        _ => panic!("actual claim expected"),
    };
    let mut updated = original_policy;
    updated.resource_policy.exclusive_keys = vec!["project:new-mandatory".into()];
    domain
        .project()
        .project_policy_update(
            &auth(OWNER, false),
            ProjectPolicyUpdate {
                migrate_run: None,
                project_id: project.id.clone(),
                idempotency_key: key(534),
                expected_revision: "2".into(),
                policy: updated,
                reason: "security incident".into(),
            },
        )
        .await
        .unwrap();
    let status: (String, String) =
        sqlx::query_as("SELECT state,reconciliation_state FROM executions WHERE id=?")
            .bind(&second.execution.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(status, ("REVOKED".into(), "PENDING".into()));
    let third = domain
        .dispatch()
        .work_item_claim(&auth(EXECUTOR, false), claim_command(tasks[2].clone(), 535))
        .await
        .unwrap()
        .result;
    let third = match third {
        ClaimResult::Claimed { assignment, .. } => assignment,
        _ => panic!("actual claim expected"),
    };
    assert_eq!(third.policy.version, "1");
    assert_eq!(third.project.policy_version, "2");
    let key:String=sqlx::query_scalar("SELECT resource_key FROM resource_reservations WHERE execution_id=? AND released_at_ms IS NULL").bind(&third.execution.id).fetch_one(&pool).await.unwrap();
    assert_eq!(key, format!("project:{}:new-mandatory", project.id));
    // Simulate passage of time explicitly on the real claimed lease; no 300s wait in CI.
    sqlx::query("UPDATE executions SET lease_expires_at_ms=leased_at_ms+1 WHERE id=?")
        .bind(&third.execution.id)
        .execute(&pool)
        .await
        .unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    let expired = domain
        .execution()
        .execution_heartbeat(
            &auth(EXECUTOR, false),
            ExecutionHeartbeat {
                project_id: project.id.clone(),
                idempotency_key: self::key(536),
                execution_id: third.execution.id.clone(),
                fence: third.execution.fence.clone(),
                heartbeat_seq: "1".into(),
                progress_summary: None,
            },
        )
        .await
        .unwrap_err();
    assert_eq!(expired.code, ErrorCode::LeaseExpired);
    let status: (String, String) =
        sqlx::query_as("SELECT state,reconciliation_state FROM executions WHERE id=?")
            .bind(&third.execution.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(status, ("EXPIRED".into(), "PENDING".into()));
    let count:i64=sqlx::query_scalar("SELECT COUNT(*) FROM resource_reservations WHERE execution_id=? AND released_at_ms IS NULL").bind(&third.execution.id).fetch_one(&pool).await.unwrap();
    assert_eq!(count, 1);
    pool.close().await;
}
