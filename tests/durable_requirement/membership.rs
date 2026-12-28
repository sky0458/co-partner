use super::*;
#[tokio::test]
async fn executor_identity_registration_and_membership_protect_last_owner() {
    const EXECUTOR: &str = "00000000-0000-4000-8000-000000000005";
    let (_dir, _store, domain) = fixture().await;
    let project = domain
        .project()
        .project_register(&auth(ADMIN, true), project_command(100))
        .await
        .unwrap()
        .result
        .project;
    domain
        .identity()
        .provision_local_executor(LocalExecutor {
            id: EXECUTOR.into(),
            issuer: "test-issuer".into(),
            subject: "worker".into(),
            display_name: "worker".into(),
        })
        .await
        .unwrap();
    let profile = ExecutorRegister {
        principal_id: EXECUTOR.into(),
        idempotency_key: key(101),
        engine: "test-engine".into(),
        model_label: None,
        capabilities: vec!["develop".into()],
        enabled: true,
        expected_revision: None,
        reason: "maintenance".into(),
    };
    assert_eq!(
        domain
            .project()
            .executor_register(&auth(OWNER, false), profile.clone())
            .await
            .unwrap_err()
            .code,
        ErrorCode::Forbidden
    );
    let registered = domain
        .project()
        .executor_register(&auth(ADMIN, true), profile.clone())
        .await
        .unwrap();
    assert_eq!(registered.result.revision, "1");
    assert_eq!(
        domain
            .project()
            .executor_register(&auth(ADMIN, true), profile.clone())
            .await
            .unwrap(),
        registered
    );
    let update = ExecutorRegister {
        idempotency_key: key(102),
        expected_revision: Some("1".into()),
        model_label: Some("label-not-identity".into()),
        ..profile.clone()
    };
    assert_eq!(
        domain
            .project()
            .executor_register(&auth(ADMIN, true), update)
            .await
            .unwrap()
            .result
            .revision,
        "2"
    );
    let member = ProjectMemberSet {
        project_id: project.id.clone(),
        idempotency_key: key(103),
        expected_revision: "1".into(),
        principal_id: EXECUTOR.into(),
        roles: vec![ProjectRole::Developer],
        enabled: true,
        reason: "maintenance".into(),
    };
    let set = domain
        .project()
        .project_member_set(&auth(OWNER, false), member.clone())
        .await
        .unwrap();
    assert_eq!(set.result.project.revision, "2");
    assert_eq!(
        domain
            .project()
            .project_member_set(&auth(OWNER, false), member)
            .await
            .unwrap(),
        set
    );
    let remove_owner = ProjectMemberSet {
        project_id: project.id.clone(),
        idempotency_key: key(104),
        expected_revision: "2".into(),
        principal_id: OWNER.into(),
        roles: vec![ProjectRole::Owner],
        enabled: false,
        reason: "maintenance".into(),
    };
    assert_eq!(
        domain
            .project()
            .project_member_set(&auth(OWNER, false), remove_owner)
            .await
            .unwrap_err()
            .code,
        ErrorCode::InvalidTransition
    );
}

#[tokio::test]
async fn policy_resources_are_mandatory_and_plan_bounds_apply() {
    let (_dir, _store, domain) = fixture().await;
    let mut p = project_command(110);
    p.policy.resource_policy.exclusive_keys = vec![
        "global:shared-target".into(),
        "project:private-target".into(),
    ];
    let project = domain
        .project()
        .project_register(&auth(ADMIN, true), p)
        .await
        .unwrap()
        .result
        .project;
    let mut draft = requirement_command(&project.id, 111);
    draft.body_markdown = "a".repeat(256 * 1024);
    let req = domain
        .requirement()
        .requirement_create(&auth(OWNER, false), draft)
        .await
        .unwrap()
        .result
        .requirement;
    let plan_item = PlanItemInput {
        key: "main".into(),
        title: "change".into(),
        instructions: "x".repeat(65537),
        criterion_ids: vec!["criterion-1".into()],
        depends_on: vec![],
        phase_required_capabilities: None,
        required_capabilities: vec![],
        allowed_paths: vec!["**".into()],
        resource_keys: vec![],
    };
    let command = RequirementActivate {
        project_id: project.id.clone(),
        idempotency_key: key(112),
        expected_revision: "1".into(),
        requirement_id: req.id.clone(),
        version: "1".into(),
        base_sha: "a".repeat(40),
        plan: Some(PlanInput {
            items: vec![plan_item.clone()],
            delivery_key: "main".into(),
        }),
        rerun_from: None,
    };
    assert_eq!(
        domain
            .requirement()
            .requirement_activate(&auth(OWNER, false), command.clone())
            .await
            .unwrap_err()
            .code,
        ErrorCode::LimitExceeded
    );
    let many_edges = (0..46)
        .map(|i| PlanItemInput {
            key: format!("key-{i}"),
            depends_on: (0..i).map(|j| format!("key-{j}")).collect(),
            instructions: "work".into(),
            ..plan_item.clone()
        })
        .collect();
    let dense = RequirementActivate {
        plan: Some(PlanInput {
            items: many_edges,
            delivery_key: "key-45".into(),
        }),
        ..command.clone()
    };
    assert_eq!(
        domain
            .requirement()
            .requirement_activate(&auth(OWNER, false), dense)
            .await
            .unwrap_err()
            .code,
        ErrorCode::PlanInvalid
    );
    let activated = domain
        .requirement()
        .requirement_activate(
            &auth(OWNER, false),
            RequirementActivate {
                plan: None,
                ..command
            },
        )
        .await
        .unwrap()
        .result;
    let work = &activated.work_items[0];
    assert!(work.instructions.len() < 65536);
    assert_eq!(
        work.resource_keys,
        vec![
            "global:shared-target".into(),
            format!("project:{}:private-target", project.id)
        ]
    );
}

#[tokio::test]
async fn revoke_member_preserves_pending_resource_and_fence() {
    const EXECUTOR: &str = "00000000-0000-4000-8000-000000000005";
    let (dir, _store, domain) = fixture().await;
    domain
        .identity()
        .provision_local_executor(LocalExecutor {
            id: EXECUTOR.into(),
            issuer: "test-issuer".into(),
            subject: "worker".into(),
            display_name: "worker".into(),
        })
        .await
        .unwrap();
    let project = domain
        .project()
        .project_register(&auth(ADMIN, true), project_command(120))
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
                idempotency_key: key(121),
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
        .requirement_create(&auth(OWNER, false), requirement_command(&project.id, 122))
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
                idempotency_key: key(123),
                expected_revision: "1".into(),
                requirement_id: req.id,
                version: "1".into(),
                base_sha: "a".repeat(40),
                plan: None,
                rerun_from: None,
            },
        )
        .await
        .unwrap()
        .result;
    // Explicit synthetic persisted in-flight state for revocation test, not a successful claim.
    let item = &activated.work_items[0].id;
    let pool = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new()
            .filename(dir.path().join("test.db"))
            .foreign_keys(true),
    )
    .await
    .unwrap();
    sqlx::query("UPDATE work_items SET state='RUNNING',fence_seq=1 WHERE id=?")
        .bind(item)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO executions(id,project_id,work_item_id,phase,attempt_no,fence,principal_id,state,lease_duration_ms,leased_at_ms,lease_expires_at_ms,hard_deadline_ms,candidate_epoch,work_ref) VALUES ('test-execution',?,?,'DEVELOP',1,1,?,'RUNNING',1000,10,1010,2010,0,'refs/heads/test-work')").bind(&project.id).bind(item).bind(EXECUTOR).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO resource_reservations(id,project_id,execution_id,resource_key,reserved_at_ms) VALUES ('test-reservation',?,'test-execution','global:physical-resource',10)").bind(&project.id).execute(&pool).await.unwrap();
    domain
        .project()
        .project_member_set(
            &auth(OWNER, false),
            ProjectMemberSet {
                project_id: project.id.clone(),
                idempotency_key: key(124),
                expected_revision: "2".into(),
                principal_id: EXECUTOR.into(),
                roles: vec![],
                enabled: false,
                reason: "security incident".into(),
            },
        )
        .await
        .unwrap();
    let execution: (String, String) = sqlx::query_as(
        "SELECT state,reconciliation_state FROM executions WHERE id='test-execution'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(execution, ("REVOKED".into(), "PENDING".into()));
    let work: (String, String, i64) =
        sqlx::query_as("SELECT state,block_reason,fence_seq FROM work_items WHERE id=?")
            .bind(item)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        work,
        ("BLOCKED".into(), "RECONCILIATION_REQUIRED".into(), 2)
    );
    let occupied:i64=sqlx::query_scalar("SELECT COUNT(*) FROM resource_reservations WHERE id='test-reservation' AND released_at_ms IS NULL").fetch_one(&pool).await.unwrap();
    assert_eq!(occupied, 1);
    pool.close().await;
}
