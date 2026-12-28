use super::*;
#[tokio::test]
async fn project_policy_and_enabled_cas_are_durable() {
    let (dir, _store, domain) = fixture().await;
    let command = project_command(20);
    let mut policy = command.policy.clone();
    let project = domain
        .project()
        .project_register(&auth(ADMIN, true), command)
        .await
        .unwrap()
        .result
        .project;
    policy.max_parallel_executions = 2;
    let update = ProjectPolicyUpdate {
        migrate_run: None,
        project_id: project.id.clone(),
        idempotency_key: key(21),
        expected_revision: "1".into(),
        policy,
        reason: "reduce concurrency".into(),
    };
    assert_eq!(
        domain
            .project()
            .project_policy_update(&auth(STRANGER, false), update.clone())
            .await
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );
    let pool = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new().filename(dir.path().join("test.db")),
    )
    .await
    .unwrap();
    sqlx::query("INSERT INTO project_members(project_id,principal_id,role,created_at_ms) VALUES (?,?,'EDITOR',0)").bind(&project.id).bind(STRANGER).execute(&pool).await.unwrap();
    assert_eq!(
        domain
            .project()
            .project_policy_update(&auth(STRANGER, false), update.clone())
            .await
            .unwrap_err()
            .code,
        ErrorCode::Forbidden
    );
    let changed = domain
        .project()
        .project_policy_update(&auth(OWNER, false), update.clone())
        .await
        .unwrap();
    assert_eq!(changed.result.project.revision, "2");
    assert_eq!(changed.result.policy.version, "2");
    assert_eq!(changed.result.policy.policy.max_parallel_executions, 2);
    assert_eq!(
        domain
            .project()
            .project_policy_update(&auth(OWNER, false), update.clone())
            .await
            .unwrap(),
        changed
    );
    let stale = ProjectSetEnabled {
        project_id: project.id.clone(),
        idempotency_key: key(22),
        expected_revision: "1".into(),
        enabled: false,
        reason: "maintenance".into(),
    };
    assert_eq!(
        domain
            .project()
            .project_set_enabled(&auth(OWNER, false), stale.clone())
            .await
            .unwrap_err()
            .code,
        ErrorCode::RevisionConflict
    );
    let disable = ProjectSetEnabled {
        expected_revision: "2".into(),
        ..stale
    };
    let disabled = domain
        .project()
        .project_set_enabled(&auth(OWNER, false), disable.clone())
        .await
        .unwrap();
    assert!(!disabled.result.enabled);
    assert_eq!(disabled.result.revision, "3");
    assert_eq!(
        domain
            .project()
            .project_set_enabled(&auth(OWNER, false), disable)
            .await
            .unwrap(),
        disabled
    );
    let read = domain
        .project()
        .project_get(&auth(OWNER, false), &project.id)
        .await
        .unwrap();
    assert!(!read.project.enabled);
    assert_eq!(read.policy.version, "2");
    let previous: String = sqlx::query_scalar(
        "SELECT policy_json FROM project_policies WHERE project_id=? AND version=1",
    )
    .bind(&project.id)
    .fetch_one(&pool)
    .await
    .unwrap();
    let previous: Policy = serde_json::from_str(&previous).unwrap();
    assert_eq!(previous.max_parallel_executions, 3);
    let audit: Vec<String> =
        sqlx::query_scalar("SELECT payload_json FROM audit_events WHERE project_id=? ORDER BY seq")
            .bind(&project.id)
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(audit.len(), 3);
    assert!(audit[1].contains("reduce concurrency"));
    assert!(audit[2].contains("maintenance"));
    let receipts: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM idempotency_receipts WHERE scope_key=?")
            .bind(&project.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(receipts, 2);
    let sensitive = "https://username:secret-password@example.test/?token=secret-token";
    let enable = ProjectSetEnabled {
        project_id: project.id.clone(),
        idempotency_key: key(23),
        expected_revision: "3".into(),
        enabled: true,
        reason: sensitive.into(),
    };
    domain
        .project()
        .project_set_enabled(&auth(OWNER, false), enable)
        .await
        .unwrap();
    let last: String = sqlx::query_scalar(
        "SELECT payload_json FROM audit_events WHERE project_id=? ORDER BY seq DESC LIMIT 1",
    )
    .bind(&project.id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(
        !last.contains("secret-password")
            && !last.contains("secret-token")
            && !last.contains("username")
    );
    assert!(last.contains("reason_sha256") && last.contains("redacted"));
    pool.close().await;
}
