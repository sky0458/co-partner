use super::*;
#[tokio::test]
async fn real_claim_32_concurrent_and_member_revocation() {
    const EXECUTOR: &str = "00000000-0000-4000-8000-000000000005";
    let (dir, store, domain) = fixture().await;
    let gitdir = private_test_dir();
    fn git(path: &std::path::Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .current_dir(path)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{:?}", out.stderr);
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
    let mut project_command = project_command(200);
    project_command.policy.resource_policy.exclusive_keys = vec!["project:fixture".into()];
    git(
        gitdir.path(),
        &["remote", "add", "origin", &project_command.repository_url],
    );
    let manager = co_partner::manager::LocalGitManager::new(
        project_command.repository_url.clone(),
        gitdir.path().to_owned(),
    )
    .unwrap();
    let domain = domain.with_trusted_git(Arc::new(manager));
    domain
        .identity()
        .provision_local_executor(LocalExecutor {
            id: EXECUTOR.into(),
            issuer: "test-issuer".into(),
            subject: "claim-worker".into(),
            display_name: "claim-worker".into(),
        })
        .await
        .unwrap();
    domain
        .project()
        .executor_register(
            &auth(ADMIN, true),
            ExecutorRegister {
                principal_id: EXECUTOR.into(),
                idempotency_key: key(201),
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
                idempotency_key: key(202),
                expected_revision: "1".into(),
                principal_id: EXECUTOR.into(),
                roles: vec![ProjectRole::Developer],
                enabled: true,
                reason: "maintenance".into(),
            },
        )
        .await
        .unwrap();
    let req = domain
        .requirement()
        .requirement_create(&auth(OWNER, false), requirement_command(&project.id, 203))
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
                idempotency_key: key(204),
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
    let item = activated.work_items[0].id.clone();
    let barrier = Arc::new(tokio::sync::Barrier::new(32));
    let mut jobs = Vec::new();
    for i in 0..32 {
        let domain = domain.clone();
        let barrier = barrier.clone();
        let command = WorkItemClaim {
            project_id: project.id.clone(),
            idempotency_key: key(300 + i),
            work_item_id: Some(item.clone()),
            phase: Some(WorkPhase::Develop),
            capabilities: None,
            lease_seconds: Some(300),
        };
        jobs.push(tokio::spawn(async move {
            barrier.wait().await;
            let result = domain
                .dispatch()
                .work_item_claim(&auth(EXECUTOR, false), command.clone())
                .await;
            (command, result)
        }));
    }
    let mut winner = None;
    for job in jobs {
        let (command, result) = job.await.unwrap();
        let result = result.unwrap();
        match &result.result {
            ClaimResult::Claimed { assignment, .. } => {
                assert!(winner.is_none());
                assert_eq!(assignment.execution.fence, "1");
                winner = Some((command, result));
            }
            ClaimResult::NotClaimed { .. } => {}
        }
    }
    let (command, result) = winner.unwrap();
    assert_eq!(
        domain
            .dispatch()
            .work_item_claim(&auth(EXECUTOR, false), command.clone())
            .await
            .unwrap(),
        result
    );
    let assigned = match &result.result {
        ClaimResult::Claimed { assignment, .. } => assignment,
        _ => panic!("must claim"),
    };
    let heartbeat = ExecutionHeartbeat {
        project_id: project.id.clone(),
        idempotency_key: key(350),
        execution_id: assigned.execution.id.clone(),
        fence: assigned.execution.fence.clone(),
        heartbeat_seq: "1".into(),
        progress_summary: Some("maintenance".into()),
    };
    let renewed = domain
        .execution()
        .execution_heartbeat(&auth(EXECUTOR, false), heartbeat.clone())
        .await
        .unwrap();
    assert_eq!(renewed.result.heartbeat_seq, "1");
    assert_eq!(renewed.result.state, ExecutionState::Running);
    assert!(renewed.result.lease_expires_at >= assigned.execution.lease_expires_at);
    assert_eq!(
        domain
            .execution()
            .execution_heartbeat(&auth(EXECUTOR, false), heartbeat.clone())
            .await
            .unwrap(),
        renewed
    );
    assert_eq!(
        domain
            .execution()
            .execution_heartbeat(
                &auth(EXECUTOR, false),
                ExecutionHeartbeat {
                    idempotency_key: key(351),
                    ..heartbeat.clone()
                }
            )
            .await
            .unwrap_err()
            .code,
        ErrorCode::HeartbeatSequenceConflict
    );
    assert_eq!(
        domain
            .execution()
            .execution_heartbeat(
                &auth(EXECUTOR, false),
                ExecutionHeartbeat {
                    idempotency_key: key(352),
                    fence: "999".into(),
                    heartbeat_seq: "2".into(),
                    ..heartbeat.clone()
                }
            )
            .await
            .unwrap_err()
            .code,
        ErrorCode::StaleFence
    );
    let pool = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new().filename(dir.path().join("test.db")),
    )
    .await
    .unwrap();
    let live:i64=sqlx::query_scalar("SELECT COUNT(*) FROM executions WHERE state IN ('LEASED','RUNNING') AND lease_expires_at_ms>leased_at_ms").fetch_one(&pool).await.unwrap();
    assert_eq!(live, 1);
    let expiry: i64 = sqlx::query_scalar("SELECT lease_expires_at_ms FROM executions")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(expiry > chrono::Utc::now().timestamp_millis());
    domain
        .project()
        .project_member_set(
            &auth(OWNER, false),
            ProjectMemberSet {
                project_id: project.id.clone(),
                idempotency_key: key(401),
                expected_revision: "2".into(),
                principal_id: EXECUTOR.into(),
                roles: vec![],
                enabled: false,
                reason: "security incident".into(),
            },
        )
        .await
        .unwrap();
    let state: (String, String) =
        sqlx::query_as("SELECT state,reconciliation_state FROM executions")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(state, ("REVOKED".into(), "PENDING".into()));
    let retained: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM resource_reservations WHERE released_at_ms IS NULL",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(retained, 1);
    assert!(domain
        .dispatch()
        .work_item_claim(&auth(EXECUTOR, false), command.clone())
        .await
        .is_err());
    domain
        .project()
        .project_member_set(
            &auth(OWNER, false),
            ProjectMemberSet {
                project_id: project.id.clone(),
                idempotency_key: key(402),
                expected_revision: "3".into(),
                principal_id: EXECUTOR.into(),
                roles: vec![ProjectRole::Developer],
                enabled: true,
                reason: "maintenance complete".into(),
            },
        )
        .await
        .unwrap();
    assert!(domain
        .dispatch()
        .work_item_claim(&auth(EXECUTOR, false), command.clone())
        .await
        .is_err());
    assert!(domain
        .execution()
        .execution_heartbeat(
            &auth(EXECUTOR, false),
            ExecutionHeartbeat {
                idempotency_key: key(353),
                heartbeat_seq: "2".into(),
                ..heartbeat
            }
        )
        .await
        .is_err());
    let retry = domain
        .dispatch()
        .work_item_claim(
            &auth(EXECUTOR, false),
            WorkItemClaim {
                idempotency_key: key(403),
                ..command
            },
        )
        .await
        .unwrap();
    assert!(matches!(retry.result, ClaimResult::NotClaimed { .. }));
    pool.close().await;
    drop(domain);
    store.close().await;
}
