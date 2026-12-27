#![cfg(target_os = "linux")]
//! Actual command boundary exercised through the native file-backed repository.
use co_partner_contracts::v1::*;
use co_partner_domain::ControlDomain;
use co_partner_infrastructure::SqliteRepository;
use serde_json::json;
use std::sync::Arc;
use tempfile::TempDir;

fn private_test_dir() -> tempfile::TempDir {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir()
            .unwrap()
    }
    #[cfg(not(unix))]
    tempfile::tempdir().unwrap()
}

const ADMIN: &str = "00000000-0000-4000-8000-000000000001";
const OWNER: &str = "00000000-0000-4000-8000-000000000002";
const STRANGER: &str = "00000000-0000-4000-8000-000000000003";
fn auth(id: &str, admin: bool) -> AuthContext {
    AuthContext {
        principal_id: id.into(),
        global_admin: admin,
        request_id: "test-request".into(),
        web_session_id: None,
    }
}
fn key(number: u32) -> String {
    format!("test-key-{number:020}")
}
fn project_command(number: u32) -> ProjectRegister {
    serde_json::from_value(json!({
        "idempotency_key":key(number), "slug":format!("project-{number}"), "name":"测试项目",
        "repository_url":"https://github.com/example/test", "target_ref":"refs/heads/main",
        "owner_principal_id": OWNER,
        "policy": {
            "allowed_engines":["test-engine"],"allowed_capabilities":["develop","validate","review"],
            "allowed_paths":["**"],"max_parallel_executions":3,"max_attempts_per_phase":3,
            "max_failed_attempts_per_item":10,
            "lease":{"default_seconds":300,"min_seconds":60,"max_seconds":900,"hard_deadline_seconds":3600},
            "retry":{"base_seconds":10,"max_seconds":300,"max_reconciliation_seconds":1800},
            "validation":{"required":[{"check_key":"test","kind":"TEST","allowed_sources":["trusted-validator"]}]},
            "review":{"min_distinct_approvals":1,"blocking_severities":["BLOCKER","HIGH"],"independent":true},
            "delivery":{"allowed_modes":["MANUAL_ACCEPT"],"require_owner_authorization":true},
            "resource_policy":{"require_isolated_worktree":true,"exclusive_keys":[]}
        }
    })).unwrap()
}
fn requirement_command(project_id: &str, number: u32) -> RequirementCreate {
    serde_json::from_value(json!({
        "project_id": project_id, "idempotency_key": key(number),
        "external_ref":format!("REQ-{number}"),"title":"需求标题",
        "body_markdown":"# 需求\n必须保存原始内容。",
        "acceptance_criteria":[{"id":"criterion-1","text":"重启后可读取"}],
        "references":[], "priority":50
    }))
    .unwrap()
}
async fn fixture() -> (TempDir, SqliteRepository, ControlDomain) {
    let dir = private_test_dir();
    let store = SqliteRepository::open(&dir.path().join("test.db"))
        .await
        .unwrap();
    for (id, subject) in [(ADMIN, "admin"), (OWNER, "owner"), (STRANGER, "stranger")] {
        store
            .provision_human(id, "test-issuer", subject, subject)
            .await
            .unwrap();
    }
    let domain = ControlDomain::new(Arc::new(store.clone()));
    (dir, store, domain)
}
#[tokio::test]
async fn register_and_replay_without_membership_bypass() {
    let (_dir, _store, domain) = fixture().await;
    let input = project_command(1);
    let error = domain
        .project_register(&auth(OWNER, false), input.clone())
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::Forbidden);
    let registered = domain
        .project_register(&auth(ADMIN, true), input.clone())
        .await
        .unwrap();
    assert_eq!(
        domain
            .project_register(&auth(ADMIN, true), input.clone())
            .await
            .unwrap(),
        registered
    );
    let mut different = input.clone();
    different.name.push_str("变化");
    assert_eq!(
        domain
            .project_register(&auth(ADMIN, true), different)
            .await
            .unwrap_err()
            .code,
        ErrorCode::IdempotencyConflict
    );
    let id = registered.result.project.id;
    assert_eq!(
        domain
            .project_get(&auth(ADMIN, true), &id)
            .await
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );
    assert_eq!(
        domain
            .project_get(&auth(OWNER, false), &id)
            .await
            .unwrap()
            .project
            .id,
        id
    );
}
#[tokio::test]
async fn draft_persists_and_replay_survives_restart() {
    let (dir, store, domain) = fixture().await;
    let project = domain
        .project_register(&auth(ADMIN, true), project_command(1))
        .await
        .unwrap()
        .result
        .project;
    let command = requirement_command(&project.id, 2);
    let created = domain
        .requirement_create(&auth(OWNER, false), command.clone())
        .await
        .unwrap();
    assert_eq!(
        created.result.requirement.derived_status,
        RequirementStatus::Draft
    );
    assert_eq!(created.result.requirement.head_version, "1");
    assert_eq!(created.result.requirement.revision, "1");
    assert_eq!(
        created.result.version.body_markdown,
        "# 需求\n必须保存原始内容。"
    );
    assert_eq!(
        domain
            .requirement_create(&auth(STRANGER, false), command.clone())
            .await
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );
    drop(domain);
    store.close().await;
    let reopened = SqliteRepository::open(&dir.path().join("test.db"))
        .await
        .unwrap();
    let domain = ControlDomain::new(Arc::new(reopened));
    assert_eq!(
        domain
            .requirement_create(
                &AuthContext {
                    request_id: "retry-request".into(),
                    ..auth(OWNER, false)
                },
                command
            )
            .await
            .unwrap(),
        created
    );
    assert_eq!(
        domain
            .requirement_get(
                &auth(OWNER, false),
                RequirementGet {
                    project_id: project.id,
                    requirement_id: created.result.requirement.id.clone(),
                    version: None,
                    run_id: None
                },
            )
            .await
            .unwrap(),
        created.result
    );
}
#[tokio::test]
async fn rollback_if_audit_write_fails() {
    let (dir, _store, domain) = fixture().await;
    let project = domain
        .project_register(&auth(ADMIN, true), project_command(1))
        .await
        .unwrap()
        .result
        .project;
    let options = sqlx::sqlite::SqliteConnectOptions::new().filename(dir.path().join("test.db"));
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .connect_with(options)
        .await
        .unwrap();
    sqlx::query("CREATE TRIGGER fault_audit BEFORE INSERT ON audit_events WHEN NEW.event_type='REQUIREMENT_CREATED' BEGIN SELECT RAISE(ABORT,'synthetic fault'); END").execute(&pool).await.unwrap();
    let command = requirement_command(&project.id, 2);
    assert!(domain
        .requirement_create(&auth(OWNER, false), command.clone())
        .await
        .is_err());
    let count = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM requirements")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 0);
    let count = sqlx::query_scalar::<_, i64>(
        "SELECT count(*) FROM idempotency_receipts WHERE tool_name='co_partner_requirement_create'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(count, 0);
    sqlx::query("DROP TRIGGER fault_audit")
        .execute(&pool)
        .await
        .unwrap();
    assert!(domain
        .requirement_create(&auth(OWNER, false), command)
        .await
        .is_ok());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn version_cas_has_one_winner() {
    let (_dir, _store, domain) = fixture().await;
    let p = domain
        .project_register(&auth(ADMIN, true), project_command(1))
        .await
        .unwrap()
        .result
        .project;
    let original = domain
        .requirement_create(&auth(OWNER, false), requirement_command(&p.id, 2))
        .await
        .unwrap();
    let barrier = Arc::new(tokio::sync::Barrier::new(33));
    let mut joins = Vec::new();
    for i in 0..32u32 {
        let d = domain.clone();
        let b = barrier.clone();
        let p = p.id.clone();
        let id = original.result.requirement.id.clone();
        joins.push(tokio::spawn(async move {
            let command = RequirementUpdate {
                repository_base: None,
                project_id: p,
                idempotency_key: key(100 + i),
                expected_revision: "1".into(),
                requirement_id: id,
                title: format!("修改 {i}"),
                body_markdown: format!("内容 {i}"),
                acceptance_criteria: vec![],
                references: vec![],
                priority: None,
                reason: "版本并发测试".into(),
            };
            b.wait().await;
            d.requirement_update(&auth(OWNER, false), command).await
        }));
    }
    barrier.wait().await;
    let mut winners = 0;
    for join in joins {
        match join.await.unwrap() {
            Ok(result) => {
                winners += 1;
                assert_eq!(result.result.requirement.revision, "2");
                assert_eq!(result.result.version.version, "2");
            }
            Err(err) => assert_eq!(err.code, ErrorCode::RevisionConflict),
        }
    }
    assert_eq!(winners, 1);
    let history = domain
        .requirement_get(
            &auth(OWNER, false),
            RequirementGet {
                project_id: p.id,
                requirement_id: original.result.requirement.id.clone(),
                version: Some("1".into()),
                run_id: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(history.version, original.result.version);
}

#[tokio::test]
async fn durable_receipt_retains_response_metadata() {
    let (dir, _store, domain) = fixture().await;
    let project = domain
        .project_register(&auth(ADMIN, true), project_command(1))
        .await
        .unwrap()
        .result
        .project;
    let command = requirement_command(&project.id, 2);
    domain
        .requirement_create(&auth(OWNER, false), command)
        .await
        .unwrap();
    let conn = sqlx::sqlite::SqlitePoolOptions::new()
        .connect_with(
            sqlx::sqlite::SqliteConnectOptions::new().filename(dir.path().join("test.db")),
        )
        .await
        .unwrap();
    let json_text=sqlx::query_scalar::<_,String>("SELECT result_json FROM idempotency_receipts WHERE tool_name='co_partner_requirement_create'").fetch_one(&conn).await.unwrap();
    let result: serde_json::Value = serde_json::from_str(&json_text).unwrap();
    assert_eq!(result["request_id"], "test-request");
    assert!(result["server_time"].as_str().is_some());
    assert_eq!(result["api_version"], "1");
    assert_eq!(result["ok"], true);
    assert!(result["result"]["requirement"].is_object());
}

#[tokio::test]
async fn unchanged_criterion_id_cannot_change() {
    let (_dir, _store, domain) = fixture().await;
    let p = domain
        .project_register(&auth(ADMIN, true), project_command(1))
        .await
        .unwrap()
        .result
        .project;
    let original = domain
        .requirement_create(&auth(OWNER, false), requirement_command(&p.id, 2))
        .await
        .unwrap();
    let mut criteria = original.result.version.acceptance_criteria.clone();
    criteria[0].id = "unstable-id".into();
    let update = RequirementUpdate {
        repository_base: None,
        project_id: p.id,
        idempotency_key: key(3),
        expected_revision: "1".into(),
        requirement_id: original.result.requirement.id,
        title: original.result.version.title,
        body_markdown: original.result.version.body_markdown,
        acceptance_criteria: criteria,
        references: vec![],
        priority: None,
        reason: "测试不允许改未修改验收ID".into(),
    };
    assert_eq!(
        domain
            .requirement_update(&auth(OWNER, false), update)
            .await
            .unwrap_err()
            .code,
        ErrorCode::InvalidArgument
    );
}

#[tokio::test]
async fn project_policy_and_enabled_cas_are_durable() {
    let (dir, _store, domain) = fixture().await;
    let command = project_command(20);
    let mut policy = command.policy.clone();
    let project = domain
        .project_register(&auth(ADMIN, true), command)
        .await
        .unwrap()
        .result
        .project;
    policy.max_parallel_executions = 2;
    let update = ProjectPolicyUpdate {
        project_id: project.id.clone(),
        idempotency_key: key(21),
        expected_revision: "1".into(),
        policy,
        reason: "reduce concurrency".into(),
    };
    assert_eq!(
        domain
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
            .project_policy_update(&auth(STRANGER, false), update.clone())
            .await
            .unwrap_err()
            .code,
        ErrorCode::Forbidden
    );
    let changed = domain
        .project_policy_update(&auth(OWNER, false), update.clone())
        .await
        .unwrap();
    assert_eq!(changed.result.project.revision, "2");
    assert_eq!(changed.result.policy.version, "2");
    assert_eq!(changed.result.policy.policy.max_parallel_executions, 2);
    assert_eq!(
        domain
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
        .project_set_enabled(&auth(OWNER, false), disable.clone())
        .await
        .unwrap();
    assert!(!disabled.result.enabled);
    assert_eq!(disabled.result.revision, "3");
    assert_eq!(
        domain
            .project_set_enabled(&auth(OWNER, false), disable)
            .await
            .unwrap(),
        disabled
    );
    let read = domain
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

#[tokio::test]
async fn activate_freezes_real_plan_atomically_and_replays() {
    let (dir, store, domain) = fixture().await;
    let project = domain
        .project_register(&auth(ADMIN, true), project_command(31))
        .await
        .unwrap()
        .result
        .project;
    let req = domain
        .requirement_create(&auth(OWNER, false), requirement_command(&project.id, 32))
        .await
        .unwrap()
        .result;
    let plan = PlanInput {
        delivery_key: "anchor".into(),
        items: vec![
            PlanItemInput {
                key: "change".into(),
                title: "change".into(),
                instructions: "implement".into(),
                criterion_ids: vec!["criterion-1".into()],
                depends_on: vec![],
                phase_required_capabilities: None,
                required_capabilities: vec!["develop".into()],
                allowed_paths: vec!["src".into()],
                resource_keys: vec![],
            },
            PlanItemInput {
                key: "anchor".into(),
                title: "anchor".into(),
                instructions: "integrate".into(),
                criterion_ids: vec!["criterion-1".into()],
                depends_on: vec!["change".into()],
                phase_required_capabilities: None,
                required_capabilities: vec!["develop".into()],
                allowed_paths: vec!["src".into()],
                resource_keys: vec![],
            },
        ],
    };
    let command = RequirementActivate {
        project_id: project.id.clone(),
        idempotency_key: key(33),
        expected_revision: "1".into(),
        requirement_id: req.requirement.id.clone(),
        version: "1".into(),
        base_sha: "a".repeat(40),
        plan: Some(plan.clone()),
        rerun_from: None,
    };
    let mut cyclic = command.clone();
    cyclic.plan.as_mut().unwrap().items[0].depends_on = vec!["anchor".into()];
    assert_eq!(
        domain
            .requirement_activate(&auth(OWNER, false), cyclic)
            .await
            .unwrap_err()
            .code,
        ErrorCode::PlanCycle
    );
    let activated = domain
        .requirement_activate(&auth(OWNER, false), command.clone())
        .await
        .unwrap();
    assert_eq!(activated.result.work_items.len(), 2);
    assert_eq!(
        activated.result.requirement.derived_status,
        RequirementStatus::Ready
    );
    assert_eq!(activated.result.run.policy_version, "1");
    assert_eq!(activated.result.run.requirement_version, "1");
    let anchor = activated
        .result
        .work_items
        .iter()
        .find(|x| x.plan_key == "anchor")
        .unwrap();
    let change = activated
        .result
        .work_items
        .iter()
        .find(|x| x.plan_key == "change")
        .unwrap();
    assert_eq!(anchor.dependency_ids, vec![change.id.clone()]);
    assert_eq!(activated.result.run.delivery_item_id, anchor.id);
    drop(domain);
    store.close().await;
    let reopened = SqliteRepository::open(&dir.path().join("test.db"))
        .await
        .unwrap();
    let domain = ControlDomain::new(Arc::new(reopened));
    assert_eq!(
        domain
            .requirement_activate(&auth(OWNER, false), command.clone())
            .await
            .unwrap(),
        activated
    );
    let read = domain
        .requirement_get(
            &auth(OWNER, false),
            RequirementGet {
                project_id: project.id.clone(),
                requirement_id: req.requirement.id.clone(),
                version: None,
                run_id: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(read.run.unwrap(), activated.result.run);
    assert_eq!(
        domain
            .requirement_activate(
                &auth(OWNER, false),
                RequirementActivate {
                    idempotency_key: key(34),
                    expected_revision: "2".into(),
                    ..command
                }
            )
            .await
            .unwrap_err()
            .code,
        ErrorCode::PlanFrozen
    );
}

#[tokio::test]
async fn activation_rejects_unreachable_unauthorized_and_rolls_back_failed_audit() {
    use sqlx::sqlite::SqliteConnectOptions;
    let (dir, _store, domain) = fixture().await;
    let mut project_cmd = project_command(44);
    project_cmd.policy.allowed_paths = vec!["src/**".into()];
    let project = domain
        .project_register(&auth(ADMIN, true), project_cmd)
        .await
        .unwrap()
        .result
        .project;
    let req = domain
        .requirement_create(&auth(OWNER, false), requirement_command(&project.id, 45))
        .await
        .unwrap()
        .result
        .requirement;
    let item = PlanItemInput {
        key: "main".into(),
        title: "change".into(),
        instructions: "implement".into(),
        criterion_ids: vec!["criterion-1".into()],
        depends_on: vec![],
        phase_required_capabilities: None,
        required_capabilities: vec!["develop".into()],
        allowed_paths: vec!["src/**".into()],
        resource_keys: vec![],
    };
    let command = RequirementActivate {
        project_id: project.id.clone(),
        idempotency_key: key(46),
        expected_revision: "1".into(),
        requirement_id: req.id.clone(),
        version: "1".into(),
        base_sha: "b".repeat(40),
        plan: Some(PlanInput {
            items: vec![item.clone()],
            delivery_key: "main".into(),
        }),
        rerun_from: None,
    };
    let mut outside = command.clone();
    outside.plan.as_mut().unwrap().items[0].allowed_paths = vec!["other/**".into()];
    assert_eq!(
        domain
            .requirement_activate(&auth(OWNER, false), outside)
            .await
            .unwrap_err()
            .code,
        ErrorCode::PlanInvalid
    );
    let mut orphan = command.clone();
    orphan.plan.as_mut().unwrap().items.push(PlanItemInput {
        key: "orphan".into(),
        ..item
    });
    assert_eq!(
        domain
            .requirement_activate(&auth(OWNER, false), orphan)
            .await
            .unwrap_err()
            .code,
        ErrorCode::PlanInvalid
    );
    let pool = sqlx::SqlitePool::connect_with(
        SqliteConnectOptions::new().filename(dir.path().join("test.db")),
    )
    .await
    .unwrap();
    sqlx::query("CREATE TRIGGER fail_run_audit BEFORE INSERT ON audit_events WHEN NEW.event_type='REQUIREMENT_ACTIVATED' BEGIN SELECT RAISE(ABORT,'test fault'); END").execute(&pool).await.unwrap();
    assert!(domain
        .requirement_activate(&auth(OWNER, false), command.clone())
        .await
        .is_err());
    for count_sql in [
        "SELECT COUNT(*) FROM requirement_runs",
        "SELECT COUNT(*) FROM work_items",
        "SELECT COUNT(*) FROM work_item_dependencies",
    ] {
        let count: i64 = sqlx::query_scalar(count_sql)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 0);
    }
    let rev: i64 = sqlx::query_scalar("SELECT revision FROM requirements WHERE id=?")
        .bind(&req.id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(rev, 1);
    sqlx::query("DROP TRIGGER fail_run_audit")
        .execute(&pool)
        .await
        .unwrap();
    assert!(domain
        .requirement_activate(&auth(OWNER, false), command)
        .await
        .is_ok());
    pool.close().await;
}

#[tokio::test]
async fn concurrent_activation_commits_one_run() {
    let (dir, _store, domain) = fixture().await;
    let project = domain
        .project_register(&auth(ADMIN, true), project_command(51))
        .await
        .unwrap()
        .result
        .project;
    let req = domain
        .requirement_create(&auth(OWNER, false), requirement_command(&project.id, 52))
        .await
        .unwrap()
        .result
        .requirement;
    let barrier = Arc::new(tokio::sync::Barrier::new(32));
    let mut jobs = Vec::new();
    for i in 0..32 {
        let domain = domain.clone();
        let barrier = barrier.clone();
        let command = RequirementActivate {
            project_id: project.id.clone(),
            idempotency_key: key(60 + i),
            expected_revision: "1".into(),
            requirement_id: req.id.clone(),
            version: "1".into(),
            base_sha: "f".repeat(40),
            plan: None,
            rerun_from: None,
        };
        jobs.push(tokio::spawn(async move {
            barrier.wait().await;
            domain
                .requirement_activate(&auth(OWNER, false), command)
                .await
        }));
    }
    let mut successes = 0;
    for job in jobs {
        match job.await.unwrap() {
            Ok(_) => successes += 1,
            Err(e) => assert_eq!(e.code, ErrorCode::RevisionConflict),
        }
    }
    assert_eq!(successes, 1);
    let pool = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new().filename(dir.path().join("test.db")),
    )
    .await
    .unwrap();
    for query in [
        "SELECT COUNT(*) FROM requirement_runs",
        "SELECT COUNT(*) FROM work_items",
    ] {
        let n: i64 = sqlx::query_scalar(query).fetch_one(&pool).await.unwrap();
        assert_eq!(n, 1);
    }
    pool.close().await;
}

#[tokio::test]
async fn executor_identity_registration_and_membership_protect_last_owner() {
    const EXECUTOR: &str = "00000000-0000-4000-8000-000000000005";
    let (_dir, _store, domain) = fixture().await;
    let project = domain
        .project_register(&auth(ADMIN, true), project_command(100))
        .await
        .unwrap()
        .result
        .project;
    domain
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
            .executor_register(&auth(OWNER, false), profile.clone())
            .await
            .unwrap_err()
            .code,
        ErrorCode::Forbidden
    );
    let registered = domain
        .executor_register(&auth(ADMIN, true), profile.clone())
        .await
        .unwrap();
    assert_eq!(registered.result.revision, "1");
    assert_eq!(
        domain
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
        .project_member_set(&auth(OWNER, false), member.clone())
        .await
        .unwrap();
    assert_eq!(set.result.project.revision, "2");
    assert_eq!(
        domain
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
        .project_register(&auth(ADMIN, true), p)
        .await
        .unwrap()
        .result
        .project;
    let mut draft = requirement_command(&project.id, 111);
    draft.body_markdown = "a".repeat(256 * 1024);
    let req = domain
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
            .requirement_activate(&auth(OWNER, false), dense)
            .await
            .unwrap_err()
            .code,
        ErrorCode::PlanInvalid
    );
    let activated = domain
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
        .provision_local_executor(LocalExecutor {
            id: EXECUTOR.into(),
            issuer: "test-issuer".into(),
            subject: "worker".into(),
            display_name: "worker".into(),
        })
        .await
        .unwrap();
    let project = domain
        .project_register(&auth(ADMIN, true), project_command(120))
        .await
        .unwrap()
        .result
        .project;
    domain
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
        .requirement_create(&auth(OWNER, false), requirement_command(&project.id, 122))
        .await
        .unwrap()
        .result
        .requirement;
    let activated = domain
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
    let manager = co_partner_infrastructure::LocalGitManager::new(
        project_command.repository_url.clone(),
        gitdir.path().to_owned(),
    )
    .unwrap();
    let domain = domain.with_trusted_git(Arc::new(manager));
    domain
        .provision_local_executor(LocalExecutor {
            id: EXECUTOR.into(),
            issuer: "test-issuer".into(),
            subject: "claim-worker".into(),
            display_name: "claim-worker".into(),
        })
        .await
        .unwrap();
    domain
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
        .project_register(&auth(ADMIN, true), project_command)
        .await
        .unwrap()
        .result
        .project;
    domain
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
        .requirement_create(&auth(OWNER, false), requirement_command(&project.id, 203))
        .await
        .unwrap()
        .result
        .requirement;
    let activated = domain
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
        .execution_heartbeat(&auth(EXECUTOR, false), heartbeat.clone())
        .await
        .unwrap();
    assert_eq!(renewed.result.heartbeat_seq, "1");
    assert_eq!(renewed.result.state, ExecutionState::Running);
    assert!(renewed.result.lease_expires_at >= assigned.execution.lease_expires_at);
    assert_eq!(
        domain
            .execution_heartbeat(&auth(EXECUTOR, false), heartbeat.clone())
            .await
            .unwrap(),
        renewed
    );
    assert_eq!(
        domain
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
        .work_item_claim(&auth(EXECUTOR, false), command.clone())
        .await
        .is_err());
    domain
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
        .work_item_claim(&auth(EXECUTOR, false), command.clone())
        .await
        .is_err());
    assert!(domain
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
        co_partner_infrastructure::LocalGitManager::new(
            project_command.repository_url.clone(),
            gitdir.path().to_owned(),
        )
        .unwrap(),
    ));
    domain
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
        .executor_register(&auth(ADMIN, true), profile.clone())
        .await
        .unwrap();
    let project = domain
        .project_register(&auth(ADMIN, true), project_command)
        .await
        .unwrap()
        .result
        .project;
    domain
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
            .requirement_create(
                &auth(OWNER, false),
                requirement_command(&project.id, 510 + i),
            )
            .await
            .unwrap()
            .result
            .requirement;
        let activated = domain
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
        .work_item_claim(&auth(EXECUTOR, false), claim_command(tasks[0].clone(), 530))
        .await
        .is_err());
    let second = domain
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
        .project_policy_update(
            &auth(OWNER, false),
            ProjectPolicyUpdate {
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
        co_partner_infrastructure::LocalGitManager::new(p.repository_url.clone(), path.into())
            .unwrap(),
    ));
    let evidence_dir = private_test_dir();
    let domain = domain.with_trusted_evidence(Arc::new(
        co_partner_infrastructure::LocalEvidenceManager::new(evidence_dir.path().into()).unwrap(),
    ));
    domain
        .provision_local_executor(LocalExecutor {
            id: EXECUTOR.into(),
            issuer: "test-issuer".into(),
            subject: "report-worker".into(),
            display_name: "report-worker".into(),
        })
        .await
        .unwrap();
    domain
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
        .project_register(&auth(ADMIN, true), p)
        .await
        .unwrap()
        .result
        .project;
    domain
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
        .provision_local_executor(LocalExecutor {
            id: VALIDATOR.into(),
            issuer: "test-issuer".into(),
            subject: "validator".into(),
            display_name: "validator".into(),
        })
        .await
        .unwrap();
    domain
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
        .requirement_create(&auth(OWNER, false), requirement_command(&project.id, 703))
        .await
        .unwrap()
        .result
        .requirement;
    let activated = domain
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
        .execution_report(&auth(EXECUTOR, false), report.clone())
        .await
        .unwrap();
    assert_eq!(reported.result.work_item.phase, WorkPhase::Validate);
    assert_eq!(reported.result.work_item.candidate_sha, Some(good.clone()));
    assert_eq!(reported.result.execution.state, ExecutionState::Succeeded);
    assert_eq!(
        domain
            .execution_report(&auth(EXECUTOR, false), report)
            .await
            .unwrap(),
        reported
    );
    let occupied:i64=sqlx::query_scalar("SELECT COUNT(*) FROM resource_reservations WHERE execution_id=? AND released_at_ms IS NULL").bind(&assignment.execution.id).fetch_one(&pool).await.unwrap();
    assert_eq!(occupied, 0);
    let validator = domain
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
                .evidence_verify(&auth(VALIDATOR, false), command.clone())
                .await
                .unwrap_err()
                .code,
            ErrorCode::Forbidden
        );
        let verified = domain
            .evidence_verify(&auth(STRANGER, false), command)
            .await
            .unwrap()
            .result;
        assert_eq!(verified.verification, EvidenceVerification::Verified);
        assert_eq!(verified.provider_revision, Some(revision.to_string()));
        if i < 2 {
            assert_eq!(
                domain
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
        .execution_report(&auth(VALIDATOR, false), verify_report)
        .await
        .unwrap()
        .result;
    assert_eq!(reviewed.work_item.phase, WorkPhase::Review);
    let contributor = domain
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
        .work_item_claim(&auth(VALIDATOR, false), review.clone())
        .await
        .unwrap()
        .result;
    assert!(matches!(denied, ClaimResult::NotClaimed { .. }));
    std::fs::remove_file(&late).unwrap();
    let still_denied = domain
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
        .requirement_create(&auth(OWNER, false), requirement_command(&project.id, 707))
        .await
        .unwrap()
        .result
        .requirement;
    let activated = domain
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

#[tokio::test]
async fn manager_proof_must_match_requested_base_and_algorithm() {
    #[derive(Clone)]
    struct WrongManager;
    #[async_trait::async_trait]
    impl co_partner_infrastructure::TrustedGit for WrongManager {
        async fn verify_base(
            &self,
            _: &str,
            _: &str,
            _: &str,
        ) -> ControlResult<co_partner_infrastructure::BaseProof> {
            Ok(co_partner_infrastructure::BaseProof {
                base_sha: "b".repeat(40),
                target_sha: "c".repeat(64),
            })
        }
    }
    let (_dir, _store, domain) = fixture().await;
    let domain = domain.with_trusted_git(Arc::new(WrongManager));
    let project = domain
        .project_register(&auth(ADMIN, true), project_command(600))
        .await
        .unwrap()
        .result
        .project;
    let req = domain
        .requirement_create(&auth(OWNER, false), requirement_command(&project.id, 601))
        .await
        .unwrap()
        .result
        .requirement;
    let result = domain
        .requirement_activate(
            &auth(OWNER, false),
            RequirementActivate {
                project_id: project.id.clone(),
                idempotency_key: key(602),
                expected_revision: "1".into(),
                requirement_id: req.id.clone(),
                version: "1".into(),
                base_sha: "a".repeat(40),
                plan: None,
                rerun_from: None,
            },
        )
        .await
        .unwrap_err();
    assert_eq!(result.code, ErrorCode::EvidenceUnverified);
    let current = domain
        .requirement_get(
            &auth(OWNER, false),
            RequirementGet {
                project_id: project.id,
                requirement_id: req.id,
                version: None,
                run_id: None,
            },
        )
        .await
        .unwrap();
    assert!(current.run.is_none());
}

#[tokio::test]
async fn claim_keyset_skips_more_than_one_page_of_ineligible_work() {
    const EXECUTOR: &str = "00000000-0000-4000-8000-000000000005";
    let (_dir, _store, domain) = fixture().await;
    let repo = private_test_dir();
    fn git(path: &std::path::Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .current_dir(path)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success());
        String::from_utf8(out.stdout).unwrap().trim().into()
    }
    git(repo.path(), &["init", "--initial-branch=main"]);
    git(
        repo.path(),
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
    let base = git(repo.path(), &["rev-parse", "HEAD"]);
    let p = project_command(800);
    git(repo.path(), &["remote", "add", "origin", &p.repository_url]);
    domain
        .provision_local_executor(LocalExecutor {
            id: EXECUTOR.into(),
            issuer: "test-issuer".into(),
            subject: "paged-worker".into(),
            display_name: "paged-worker".into(),
        })
        .await
        .unwrap();
    domain
        .executor_register(
            &auth(ADMIN, true),
            ExecutorRegister {
                principal_id: EXECUTOR.into(),
                idempotency_key: key(801),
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
        .project_register(&auth(ADMIN, true), p.clone())
        .await
        .unwrap()
        .result
        .project;
    domain
        .project_member_set(
            &auth(OWNER, false),
            ProjectMemberSet {
                project_id: project.id.clone(),
                idempotency_key: key(802),
                expected_revision: "1".into(),
                principal_id: EXECUTOR.into(),
                roles: vec![ProjectRole::Developer],
                enabled: true,
                reason: "maintenance".into(),
            },
        )
        .await
        .unwrap();
    let mut low = String::new();
    for n in 0..102u32 {
        let mut draft = requirement_command(&project.id, 1000 + n);
        draft.priority = Some(if n == 101 { 1 } else { 100 });
        let req = domain
            .requirement_create(&auth(OWNER, false), draft)
            .await
            .unwrap()
            .result
            .requirement;
        let plan = PlanInput {
            delivery_key: "main".into(),
            items: vec![PlanItemInput {
                key: "main".into(),
                title: "work".into(),
                instructions: "work".into(),
                criterion_ids: vec!["criterion-1".into()],
                depends_on: vec![],
                phase_required_capabilities: None,
                required_capabilities: vec![if n == 101 {
                    "develop".into()
                } else {
                    "review".into()
                }],
                allowed_paths: vec!["**".into()],
                resource_keys: vec![],
            }],
        };
        let activated = domain
            .requirement_activate(
                &auth(OWNER, false),
                RequirementActivate {
                    project_id: project.id.clone(),
                    idempotency_key: key(2000 + n),
                    expected_revision: "1".into(),
                    requirement_id: req.id,
                    version: "1".into(),
                    base_sha: base.clone(),
                    plan: Some(plan),
                    rerun_from: None,
                },
            )
            .await
            .unwrap()
            .result;
        if n == 101 {
            low = activated.work_items[0].id.clone();
        }
    }
    let domain = domain.with_trusted_git(Arc::new(
        co_partner_infrastructure::LocalGitManager::new(p.repository_url, repo.path().into())
            .unwrap(),
    ));
    let result = domain
        .work_item_claim(
            &auth(EXECUTOR, false),
            WorkItemClaim {
                project_id: project.id,
                idempotency_key: key(999),
                work_item_id: None,
                phase: None,
                capabilities: None,
                lease_seconds: None,
            },
        )
        .await
        .unwrap()
        .result;
    let ClaimResult::Claimed { assignment, .. } = result else {
        panic!("eligible work on second page must not starve");
    };
    assert_eq!(assignment.work_item.id, low);
}

#[tokio::test]
async fn phase_capability_map_is_frozen_and_survives_reopen_without_touching_legacy_plans() {
    let (dir, store, domain) = fixture().await;
    let project = domain
        .project_register(&auth(ADMIN, true), project_command(8901))
        .await
        .unwrap()
        .result
        .project;
    let req = domain
        .requirement_create(&auth(OWNER, false), requirement_command(&project.id, 8902))
        .await
        .unwrap()
        .result;
    let caps =
        json!({"DEVELOP":["develop"],"VALIDATE":["validate"],"REVIEW":["review"],"DELIVER":[]});
    let cmd:RequirementActivate=serde_json::from_value(json!({"project_id":project.id,"idempotency_key":key(8903),"expected_revision":"1","requirement_id":req.requirement.id,"version":"1","base_sha":"a".repeat(40),"plan":{"delivery_key":"anchor","items":[{"key":"anchor","title":"anchor","instructions":"implement","criterion_ids":["criterion-1"],"depends_on":[],"required_capabilities":[],"phase_required_capabilities":caps,"allowed_paths":["src"],"resource_keys":[]}]}})).unwrap();
    let result = domain
        .requirement_activate(&auth(OWNER, false), cmd)
        .await
        .unwrap()
        .result;
    assert_eq!(
        serde_json::to_value(&result.work_items[0]).unwrap()["phase_required_capabilities"],
        caps
    );
    drop(domain);
    store.close().await;
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .connect_with(
            sqlx::sqlite::SqliteConnectOptions::new().filename(dir.path().join("test.db")),
        )
        .await
        .unwrap();
    let item = sqlx::query_scalar::<_, String>(
        "SELECT phase_required_capabilities_json FROM work_items WHERE id=?",
    )
    .bind(&result.work_items[0].id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&item).unwrap(),
        caps
    );
}

#[tokio::test]
async fn manual_review_profile_requires_separate_admin_and_project_role() {
    let (_dir, _store, d) = fixture().await;
    let admin = auth(ADMIN, true);
    let owner = auth(OWNER, false);
    let project = d
        .project_register(&admin, project_command(8908))
        .await
        .unwrap()
        .result
        .project;
    let reg = ExecutorRegister {
        principal_id: OWNER.into(),
        idempotency_key: key(8909),
        engine: "human-review".into(),
        model_label: None,
        capabilities: vec!["review".into()],
        enabled: true,
        expected_revision: None,
        reason: "test independent human enrollment".into(),
    };
    assert!(d.executor_register(&owner, reg.clone()).await.is_err());
    assert!(d
        .executor_register(
            &admin,
            ExecutorRegister {
                principal_id: ADMIN.into(),
                ..reg.clone()
            }
        )
        .await
        .is_err());
    let stored = d.executor_register(&admin, reg).await.unwrap().result;
    assert_eq!(stored.kind, "HUMAN");
    assert!(d.check_human_reviewer(&owner, &project.id).await.is_err()); // OWNER is not REVIEWER.
}

#[tokio::test]
async fn scoped_multi_repository_claims_create_isolated_worktrees_and_conservatively_retire() {
    use co_partner_infrastructure::{ControlStore, LocalGitRegistry};
    const WORKER: &str = "00000000-0000-4000-8000-000000000095";
    fn git(dir: &std::path::Path, args: &[&str]) -> String {
        let r = std::process::Command::new("git")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .current_dir(dir)
            .args(args)
            .output()
            .unwrap();
        assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
        String::from_utf8(r.stdout).unwrap().trim().into()
    }
    let (dir, store, d) = fixture().await;
    let project = d
        .project_register(&auth(ADMIN, true), project_command(9100))
        .await
        .unwrap()
        .result
        .project;
    let conf = private_test_dir();
    let mut repos = Vec::new();
    let mut jsons = Vec::new();
    for i in 0..2 {
        let repo = private_test_dir();
        let wt = private_test_dir();
        let url = format!("https://git.example.invalid/team/rep{i}");
        git(
            repo.path(),
            &[
                "init",
                "--initial-branch=main",
                if i == 0 {
                    "--object-format=sha1"
                } else {
                    "--object-format=sha256"
                },
            ],
        );
        std::fs::write(repo.path().join("baseline.txt"), "original").unwrap();
        git(repo.path(), &["add", "baseline.txt"]);
        git(
            repo.path(),
            &[
                "-c",
                "user.name=test",
                "-c",
                "user.email=f@example.invalid",
                "commit",
                "--allow-empty",
                "-m",
                "baseline",
            ],
        );
        git(repo.path(), &["branch", "alt"]);
        git(repo.path(), &["remote", "add", "origin", &url]);
        let base = git(repo.path(), &["rev-parse", "HEAD"]);
        jsons.push(json!({"repository_url":url,"checkout":repo.path(),"workspace_root":wt.path(),"projects":[project.id]}));
        repos.push((repo, wt, url, base));
    }
    let file = conf.path().join("registry.json");
    std::fs::write(&file, serde_json::to_vec(&jsons).unwrap()).unwrap();
    let d = d.with_trusted_git(Arc::new(LocalGitRegistry::load(&file, None).unwrap()));
    // Independent service instance, separate same-repository mutex, shared actual
    // persisted authority and OS directory lock just as across processes.
    let peer = ControlDomain::new(Arc::new(store.clone()))
        .with_trusted_git(Arc::new(LocalGitRegistry::load(&file, None).unwrap()));
    let pool = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new().filename(dir.path().join("test.db")),
    )
    .await
    .unwrap();
    d.provision_local_executor(LocalExecutor {
        id: WORKER.into(),
        issuer: "test-issuer".into(),
        subject: "multi-repo-work".into(),
        display_name: "worker".into(),
    })
    .await
    .unwrap();
    d.executor_register(
        &auth(ADMIN, true),
        ExecutorRegister {
            principal_id: WORKER.into(),
            idempotency_key: key(9101),
            engine: "test-engine".into(),
            model_label: None,
            capabilities: vec!["develop".into()],
            enabled: true,
            expected_revision: None,
            reason: "qualification".into(),
        },
    )
    .await
    .unwrap();
    d.project_member_set(
        &auth(OWNER, false),
        ProjectMemberSet {
            project_id: project.id.clone(),
            idempotency_key: key(9102),
            expected_revision: "1".into(),
            principal_id: WORKER.into(),
            roles: vec![ProjectRole::Developer],
            enabled: true,
            reason: "qualification".into(),
        },
    )
    .await
    .unwrap();
    let mut wrong = requirement_command(&project.id, 9103);
    wrong.repository_base = Some(RepositoryBase {
        repository_url: "https://git.example.invalid/other".into(),
        base_ref: "refs/heads/main".into(),
    });
    assert_eq!(
        d.requirement_create(&auth(OWNER, false), wrong)
            .await
            .unwrap_err()
            .code,
        ErrorCode::Forbidden
    );
    let mut cases = vec![];
    for (i, (repo, branch)) in [
        (0, "main"),
        (0, "main"),
        (0, "alt"),
        (1, "alt"),
        (1, "alt"),
        (0, "alt"),
        (1, "main"),
        (0, "alt"),
    ]
    .iter()
    .enumerate()
    {
        let idx = i as u32;
        let (_, _, url, base) = &repos[*repo];
        let mut draft = requirement_command(&project.id, 9110 + idx);
        draft.repository_base = Some(RepositoryBase {
            repository_url: url.clone(),
            base_ref: format!("refs/heads/{branch}"),
        });
        let req = d
            .requirement_create(&auth(OWNER, false), draft)
            .await
            .unwrap()
            .result;
        let active = d
            .requirement_activate(
                &auth(OWNER, false),
                RequirementActivate {
                    project_id: project.id.clone(),
                    idempotency_key: key(9120 + idx),
                    expected_revision: req.requirement.revision,
                    requirement_id: req.requirement.id,
                    version: "1".into(),
                    base_sha: base.clone(),
                    plan: None,
                    rerun_from: None,
                },
            )
            .await
            .unwrap()
            .result;
        assert_eq!(
            active.run.repository_base.as_ref().unwrap().base_ref,
            format!("refs/heads/{branch}")
        );
        cases.push((
            active.run,
            WorkItemClaim {
                project_id: project.id.clone(),
                idempotency_key: key(9130 + idx),
                work_item_id: Some(active.work_items[0].id.clone()),
                phase: Some(WorkPhase::Develop),
                capabilities: None,
                lease_seconds: Some(60),
            },
        ));
    }
    // Observe real concurrent RPC-domain calls on two executions sharing a branch.
    let c1 = cases[0].1.clone();
    let c2 = cases[1].1.clone();
    let principal = auth(WORKER, false);
    let (first, second, duplicate) = tokio::join!(
        d.work_item_claim(&principal, c1.clone()),
        peer.work_item_claim(&principal, c2.clone()),
        peer.work_item_claim(&principal, c1.clone())
    );
    let take = |v: ApiSuccess<ClaimResult>| match v.result {
        ClaimResult::Claimed { assignment, .. } => *assignment,
        _ => panic!("Expected physical checkout"),
    };
    let a = take(first.unwrap());
    let b = take(second.unwrap());
    let same = take(duplicate.unwrap());
    assert_eq!(a.execution.id, same.execution.id);
    assert_eq!(a.workspace_spec, same.workspace_spec);
    assert_ne!(
        a.workspace_spec.worktree_path,
        b.workspace_spec.worktree_path
    );
    assert_ne!(a.workspace_spec.work_ref, b.workspace_spec.work_ref);
    let replay = take(d.work_item_claim(&principal, c1.clone()).await.unwrap());
    assert_eq!(a.workspace_spec, replay.workspace_spec);
    assert_eq!(a.execution.fence, replay.execution.fence);
    let p0 = std::path::Path::new(a.workspace_spec.worktree_path.as_ref().unwrap());
    let p1 = std::path::Path::new(b.workspace_spec.worktree_path.as_ref().unwrap());
    assert_eq!(git(p0, &["rev-parse", "HEAD"]), repos[0].3);
    assert_eq!(
        git(p1, &["symbolic-ref", "HEAD"]),
        b.workspace_spec.work_ref
    );
    std::fs::write(p1.join("uncommitted.txt"), "keep").unwrap();
    let current = |r: &Run, n: u32| RunControl {
        project_id: project.id.clone(),
        idempotency_key: key(n),
        expected_revision: r.revision.clone(),
        run_id: r.id.clone(),
        reason: "cancel test".into(),
    };
    // A real external worker still owns the working directory when the
    // service revokes its lease. No fence can kill this OS process.
    let mut worker = std::process::Command::new("sleep")
        .arg("30")
        .current_dir(p0)
        .spawn()
        .unwrap();
    let r0 = d
        .requirement_cancel(&auth(OWNER, false), current(&a.run, 9140))
        .await
        .unwrap();
    assert!(r0
        .result
        .outstanding_reconciliation_ids
        .contains(&a.execution.id));
    d.requirement_cancel(&auth(OWNER, false), current(&b.run, 9141))
        .await
        .unwrap();
    let (one, two) = tokio::join!(d.reap_expired(), peer.reap_expired());
    one.unwrap();
    two.unwrap();
    assert!(worker.try_wait().unwrap().is_none());
    assert!(
        p0.exists(),
        "an unreconciled old worker retains its clean tree"
    );
    assert!(p1.join("uncommitted.txt").exists());
    assert!(d.work_item_claim(&principal, c1.clone()).await.is_err());
    let attest = |a: &Assignment, n: u32, outcome: &str| EvidenceAttest {
        project_id: project.id.clone(),
        idempotency_key: key(n),
        run_id: a.run.id.clone(),
        work_item_id: a.work_item.id.clone(),
        execution_id: Some(a.execution.id.clone()),
        candidate_epoch: a.work_item.candidate_epoch.clone(),
        candidate_sha: a.execution.candidate_sha.clone(),
        kind: EvidenceKind::Reconciliation,
        source: "MANUAL_ATTEST".into(),
        check_key: None,
        external_ref: None,
        uri: None,
        sha256: None,
        conclusion: EvidenceConclusion::Pass,
        source_check_ref: outcome.into(),
        reason: "independent operator verified the exact worker and terminal facts".into(),
    };
    assert_eq!(
        d.evidence_attest(&principal, attest(&a, 9180, "STOPPED"))
            .await
            .unwrap_err()
            .code,
        ErrorCode::Forbidden
    );
    // The fixture operator actually terminates and reaps the independent OS
    // child before attesting STOPPED. The service has no remote kill ability.
    worker.kill().unwrap();
    worker.wait().unwrap();
    async fn reconcile(
        d: &ControlDomain,
        a: &Assignment,
        e: EvidenceAttest,
        n: u32,
        outcome: ReconcileOutcome,
    ) {
        let proof = d
            .evidence_attest(&auth(OWNER, false), e)
            .await
            .unwrap()
            .result;
        let r = d
            .execution_reconcile(
                &auth(OWNER, false),
                ExecutionReconcile {
                    project_id: a.project.id.clone(),
                    idempotency_key: key(n),
                    execution_id: a.execution.id.clone(),
                    outcome,
                    evidence_ids: vec![proof.id],
                    reason: "independent terminal verification".into(),
                },
            )
            .await
            .unwrap();
        assert_eq!(r.result.reconciliation_state, "RESOLVED");
    }
    reconcile(
        &d,
        &a,
        attest(&a, 9181, "STOPPED"),
        9182,
        ReconcileOutcome::Stopped,
    )
    .await;
    reconcile(
        &d,
        &b,
        attest(&b, 9183, "STOPPED"),
        9184,
        ReconcileOutcome::Stopped,
    )
    .await;
    // A real OS directory lock acquired via a separate open handle simulates a
    // cooperating service instance. Defer retry from the actual failure time.
    let held = std::fs::File::open(repos[0].1.path()).unwrap();
    held.try_lock().unwrap();
    let started = chrono::Utc::now().timestamp_millis();
    d.reap_expired().await.unwrap();
    // Both assignments share the locked root. Each failed attempt records its
    // own retry deadline, which can differ by more than one scheduler slice.
    let deadlines: Vec<(String, i64, i64)> = sqlx::query_as(
        "SELECT id,workspace_cleanup_attempts,workspace_cleanup_after_ms
         FROM executions WHERE id IN (?,?)",
    )
    .bind(&a.execution.id)
    .bind(&b.execution.id)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(deadlines.len(), 2);
    assert!(p0.exists());
    assert!(p1.join("uncommitted.txt").exists());
    drop(held);
    let mut read = store.begin_read().await.unwrap();
    for (id, attempts, due) in &deadlines {
        assert_eq!(*attempts, 1);
        assert!(*due >= started + 1000);
        assert!(read
            .workspace_retirement(&project.id, id, due - 1)
            .await
            .unwrap()
            .is_none());
        assert!(read
            .workspace_retirement(&project.id, id, *due)
            .await
            .unwrap()
            .is_some());
    }
    read.commit().await.unwrap();
    let latest = deadlines.iter().map(|(_, _, due)| *due).max().unwrap();
    let wait = latest
        .saturating_sub(chrono::Utc::now().timestamp_millis())
        .max(0) as u64;
    tokio::time::sleep(std::time::Duration::from_millis(wait + 1)).await;
    let (one, two) = tokio::join!(d.reap_expired(), peer.reap_expired());
    one.unwrap();
    two.unwrap();
    assert!(!p0.exists());
    assert_eq!(
        git(
            repos[0].0.path(),
            &["rev-parse", &a.workspace_spec.work_ref]
        ),
        repos[0].3
    );
    assert_eq!(
        std::fs::read_to_string(p1.join("uncommitted.txt")).unwrap(),
        "keep"
    );
    assert!(d.work_item_claim(&principal, c1).await.is_err());
    assert!(d.work_item_claim(&principal, c2).await.is_err());
    let phase = |id: String| {
        let pool = pool.clone();
        async move {
            sqlx::query_scalar::<_, String>("select workspace_phase from executions where id=?")
                .bind(id)
                .fetch_one(&pool)
                .await
                .unwrap()
        }
    };
    assert_eq!(phase(a.execution.id.clone()).await, "RETIRED");
    assert_eq!(phase(b.execution.id.clone()).await, "RETAINED");
    let mut expiring = Vec::new();
    for (index, (run, cmd)) in cases.iter().enumerate().skip(2).take(2) {
        let a = take(d.work_item_claim(&principal, cmd.clone()).await.unwrap());
        let (_, _, url, base) = &repos[index - 2];
        assert_eq!(&a.workspace_spec.repository_url, url);
        let p = std::path::Path::new(a.workspace_spec.worktree_path.as_ref().unwrap());
        assert_eq!(&git(p, &["rev-parse", "HEAD"]), base);
        assert_eq!(a.run.id, run.id);
        expiring.push((p.to_path_buf(), cmd.clone(), a));
    }
    // A validly ended failure is also pending until actual independent stop
    // evidence. NO_EFFECT alone does not prove stopped local input.
    let failed = take(
        d.work_item_claim(&principal, cases[4].1.clone())
            .await
            .unwrap(),
    );
    let failpath = std::path::PathBuf::from(failed.workspace_spec.worktree_path.as_ref().unwrap());
    d.execution_report(
        &principal,
        ExecutionReport {
            project_id: project.id.clone(),
            idempotency_key: key(9190),
            execution_id: failed.execution.id.clone(),
            fence: failed.execution.fence.clone(),
            outcome: ReportOutcome::Failed,
            summary: "failure requires independent stop".into(),
            candidate_sha: None,
            external_ref: None,
            evidence_ids: vec![],
            failure_code: Some(FailureCode::Transient),
            decision_request: None,
        },
    )
    .await
    .unwrap();
    d.reap_expired().await.unwrap();
    assert!(failpath.exists());
    reconcile(
        &d,
        &failed,
        attest(&failed, 9191, "STOPPED"),
        9192,
        ReconcileOutcome::Stopped,
    )
    .await;
    d.reap_expired().await.unwrap();
    assert!(!failpath.exists());
    let noeff = take(
        d.work_item_claim(&principal, cases[5].1.clone())
            .await
            .unwrap(),
    );
    let noeffpath = std::path::PathBuf::from(noeff.workspace_spec.worktree_path.as_ref().unwrap());
    d.requirement_cancel(&auth(OWNER, false), current(&noeff.run, 9193))
        .await
        .unwrap();
    reconcile(
        &d,
        &noeff,
        attest(&noeff, 9194, "NO_EFFECT"),
        9195,
        ReconcileOutcome::NoEffect,
    )
    .await;
    d.reap_expired().await.unwrap();
    assert!(noeffpath.exists());
    let succeeded = take(
        d.work_item_claim(&principal, cases[6].1.clone())
            .await
            .unwrap(),
    );
    let done = std::path::PathBuf::from(succeeded.workspace_spec.worktree_path.as_ref().unwrap());
    git(
        &done,
        &[
            "-c",
            "user.name=test",
            "-c",
            "user.email=f@example.invalid",
            "commit",
            "--allow-empty",
            "-m",
            "completed",
        ],
    );
    let candidate = git(&done, &["rev-parse", "HEAD"]);
    d.execution_report(
        &principal,
        ExecutionReport {
            project_id: project.id.clone(),
            idempotency_key: key(9196),
            execution_id: succeeded.execution.id.clone(),
            fence: succeeded.execution.fence.clone(),
            outcome: ReportOutcome::Succeeded,
            summary: "worker finished all child processes".into(),
            candidate_sha: Some(candidate.clone()),
            external_ref: None,
            evidence_ids: vec![],
            failure_code: None,
            decision_request: None,
        },
    )
    .await
    .unwrap();
    d.reap_expired().await.unwrap();
    assert!(!done.exists());
    assert_eq!(
        git(
            repos[1].0.path(),
            &["rev-parse", &succeeded.workspace_spec.work_ref]
        ),
        candidate
    );
    // Git status can hide tracked modifications under index flags; never
    // let a verified STOPPED authorise deletion of that obscured local data.
    let hidden = take(
        d.work_item_claim(&principal, cases[7].1.clone())
            .await
            .unwrap(),
    );
    let obscure = std::path::PathBuf::from(hidden.workspace_spec.worktree_path.as_ref().unwrap());
    git(
        &obscure,
        &["update-index", "--assume-unchanged", "baseline.txt"],
    );
    std::fs::write(obscure.join("baseline.txt"), "local modifications").unwrap();
    assert!(git(&obscure, &["status", "--porcelain"]).is_empty());
    d.requirement_cancel(&auth(OWNER, false), current(&hidden.run, 9197))
        .await
        .unwrap();
    reconcile(
        &d,
        &hidden,
        attest(&hidden, 9198, "STOPPED"),
        9199,
        ReconcileOutcome::Stopped,
    )
    .await;
    d.reap_expired().await.unwrap();
    assert_eq!(
        std::fs::read_to_string(obscure.join("baseline.txt")).unwrap(),
        "local modifications"
    );
    assert_eq!(phase(hidden.execution.id.clone()).await, "RETAINED");
    // Include ignored files explicitly; they must also survive.
    std::fs::write(
        repos[1].0.path().join(".git/info/exclude"),
        "ignored.cache\n",
    )
    .unwrap();
    std::fs::write(
        expiring[1].0.join("ignored.cache"),
        "do not discard ignored data",
    )
    .unwrap();
    // A new activation cannot silently adopt a branch that advanced since review.
    git(
        repos[0].0.path(),
        &[
            "-c",
            "user.name=test",
            "-c",
            "user.email=f@example.invalid",
            "commit",
            "--allow-empty",
            "-m",
            "legitimate main progression",
        ],
    );
    let mut draft = requirement_command(&project.id, 9170);
    draft.repository_base = Some(RepositoryBase {
        repository_url: repos[0].2.clone(),
        base_ref: "refs/heads/main".into(),
    });
    let ready = d
        .requirement_create(&auth(OWNER, false), draft)
        .await
        .unwrap()
        .result;
    let stale = d
        .requirement_activate(
            &auth(OWNER, false),
            RequirementActivate {
                project_id: project.id.clone(),
                idempotency_key: key(9171),
                expected_revision: ready.requirement.revision,
                requirement_id: ready.requirement.id,
                version: "1".into(),
                base_sha: repos[0].3.clone(),
                plan: None,
                rerun_from: None,
            },
        )
        .await
        .unwrap_err();
    assert_eq!(stale.code, ErrorCode::RevisionConflict);
    // Real elapsed time: old fences fail while unreconciled worktrees are
    // retained, then an actual independent STOPPED decision allows cleanup.
    tokio::time::sleep(std::time::Duration::from_secs(61)).await;
    d.reap_expired().await.unwrap();
    for (i, (path, cmd, a)) in expiring.iter().enumerate() {
        assert!(path.exists());
        assert!(d.work_item_claim(&principal, cmd.clone()).await.is_err());
        let ex = d
            .execution_get(
                &auth(OWNER, false),
                ExecutionGet {
                    project_id: project.id.clone(),
                    execution_id: a.execution.id.clone(),
                },
            )
            .await
            .unwrap();
        assert_eq!(ex.execution.state, ExecutionState::Expired);
        assert_eq!(ex.reconciliation_state, "PENDING");
        reconcile(
            &d,
            a,
            attest(a, 9200 + i as u32 * 2, "STOPPED"),
            9201 + i as u32 * 2,
            ReconcileOutcome::Stopped,
        )
        .await;
    }
    d.reap_expired().await.unwrap();
    assert!(!expiring[0].0.exists());
    assert_eq!(
        std::fs::read_to_string(expiring[1].0.join("ignored.cache")).unwrap(),
        "do not discard ignored data"
    );
    assert_eq!(phase(expiring[0].2.execution.id.clone()).await, "RETIRED");
    assert_eq!(phase(expiring[1].2.execution.id.clone()).await, "RETAINED");
    assert!(noeffpath.exists());
}

#[tokio::test]
async fn revoked_native_admin_scope_cannot_cross_serialized_write() {
    use co_partner_contracts::identity::LocalNativeAccount;
    use co_partner_infrastructure::LocalIdentityStore;
    let (dir, store, d) = fixture().await;
    let manager = Arc::new(
        LocalIdentityStore::connect(store.clone(), "https://native-admin.example.invalid", true)
            .await
            .unwrap(),
    );
    manager.initialize().await.unwrap();
    let who = manager
        .enroll(LocalNativeAccount {
            login: "nativeadmin".into(),
            display: "Actual synthetic admin".into(),
            password: "disposable-fixture-password".into(),
            bind_owner: None,
            admin: true,
        })
        .await
        .unwrap()
        .principal_id;
    assert!(std::process::Command::new("git")
        .args(["init", "-q"])
        .arg(dir.path())
        .status()
        .unwrap()
        .success());
    let catalogue = co_partner_infrastructure::LocalGitManager::new(
        project_command(9700).repository_url,
        dir.path().into(),
    )
    .unwrap();
    let d = d
        .with_identity(manager)
        .with_trusted_git(Arc::new(catalogue));
    let stale = auth(&who, true);
    let mut first = project_command(9700);
    first.owner_principal_id = who.clone();
    d.project_register(&stale, first).await.unwrap();
    // Isolated fixture: simulate the precise point after a concurrent verified
    // administrator demotion committed while a previous request waited for DB.
    let pool = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new().filename(dir.path().join("test.db")),
    )
    .await
    .unwrap();
    sqlx::query("UPDATE identity_accounts SET is_admin=0 WHERE principal_id=?")
        .bind(&who)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        d.project_register(&stale, project_command(9701))
            .await
            .unwrap_err()
            .code,
        ErrorCode::Forbidden
    );
    // No local or federated claim asserted by a request is an admin in the new instance.
    assert_eq!(
        d.project_register(&auth(ADMIN, true), project_command(9702))
            .await
            .unwrap_err()
            .code,
        ErrorCode::Forbidden
    );
}

#[tokio::test]
async fn redesigned_observer_board_inbox_detail_and_executors() {
    use co_partner_contracts::observer::{Observation, Topic};
    use co_partner_infrastructure::ControlStore;
    let (_dir, store, domain) = fixture().await;
    let exec_id = "00000000-0000-4000-8000-000000000099";
    store
        .provision_executor(exec_id, "test-issuer", "exec-99", "Dev Bot")
        .await
        .unwrap();
    let project = domain
        .project_register(&auth(ADMIN, true), project_command(9800))
        .await
        .unwrap()
        .result
        .project;
    domain
        .project_member_set(
            &auth(OWNER, false),
            serde_json::from_value(json!({
                "project_id": project.id,
                "expected_revision": project.revision,
                "idempotency_key": key(9801),
                "principal_id": exec_id,
                "roles": ["DEVELOPER"],
                "enabled": true,
                "reason": "assign dev bot"
            }))
            .unwrap(),
        )
        .await
        .unwrap();

    // Create high-priority draft, archived draft, and an activated requirement.
    let mut r_draft = requirement_command(&project.id, 9802);
    r_draft.title = "High priority draft".into();
    r_draft.priority = Some(85);
    let draft = domain
        .requirement_create(&auth(OWNER, false), r_draft)
        .await
        .unwrap()
        .result
        .requirement;

    let mut r_arch = requirement_command(&project.id, 9803);
    r_arch.title = "Archived low draft".into();
    r_arch.priority = Some(15);
    let archived = domain
        .requirement_create(&auth(OWNER, false), r_arch)
        .await
        .unwrap()
        .result
        .requirement;
    domain
        .web_requirement_archive(
            &auth(OWNER, false),
            co_partner_contracts::web_admin::ArchiveRequirement {
                project_id: project.id.clone(),
                requirement_id: archived.id.clone(),
                expected_revision: archived.revision.clone(),
                idempotency_key: key(9804),
                archived: true,
                reason: "archive test".into(),
            },
        )
        .await
        .unwrap();

    let mut r_active = requirement_command(&project.id, 9805);
    r_active.title = "Active paused run".into();
    r_active.priority = Some(55);
    let active = domain
        .requirement_create(&auth(OWNER, false), r_active)
        .await
        .unwrap()
        .result
        .requirement;
    let activated = domain
        .requirement_activate(
            &auth(OWNER, false),
            serde_json::from_value(json!({
                "project_id": project.id,
                "requirement_id": active.id,
                "version": active.head_version,
                "expected_revision": active.revision,
                "idempotency_key": key(9806),
                "base_sha": "a".repeat(40),
                "plan": null,
                "rerun_from": null
            }))
            .unwrap(),
        )
        .await
        .unwrap()
        .result;
    let paused_run = domain
        .requirement_pause(
            &auth(OWNER, false),
            serde_json::from_value(json!({
                "project_id": project.id,
                "run_id": activated.run.id,
                "expected_revision": activated.run.revision,
                "idempotency_key": key(9807),
                "reason": "pause for inbox check"
            }))
            .unwrap(),
        )
        .await
        .unwrap()
        .result;

    // 1. Board projection hides archived by default, maps stages, and returns stageCounts.
    let board_q: Observation = serde_json::from_value(json!({
        "topic": "tasks",
        "board": true,
        "limit": 20
    }))
    .unwrap();
    let board = domain.observe(&auth(OWNER, false), &board_q).await.unwrap();
    assert_eq!(board.rows.len(), 2);
    assert_eq!(board.meta["board"], json!(true));
    assert_eq!(board.meta["stageCounts"]["TODO"], json!(1));
    assert_eq!(board.meta["stageCounts"]["DEVELOP"], json!(1));
    let active_row = board.rows.iter().find(|r| r["id"] == active.id).unwrap();
    assert_eq!(active_row["stage"], json!("DEVELOP"));
    assert_eq!(active_row["runRevision"], json!(paused_run.revision));
    assert_eq!(active_row["attention"], json!(1));

    // Exact page, facets, off-page active run and archive totals must agree
    // with the general path (a present empty keyword matches every current title).
    for actor in [OWNER, STRANGER] {
        for archived in [false, true] {
            for page in [0, 1, 2, 10] {
                let q: Observation = serde_json::from_value(json!({
                    "topic": "tasks", "includeArchived": archived, "limit": 1, "page": page
                }))
                .unwrap();
                let mut general = q.clone();
                general.keyword = Some(String::new());
                let who = auth(actor, false);
                assert_eq!(
                    domain.observe(&who, &q).await.unwrap(),
                    domain.observe(&who, &general).await.unwrap(),
                    "actor={actor} archive={archived} page={page}"
                );
            }
        }
    }

    // 2. includeArchived=true + priorityBand=LOW returns the archived draft.
    let arch_q: Observation = serde_json::from_value(json!({
        "topic": "tasks",
        "includeArchived": true,
        "priorityBand": "LOW",
        "limit": 20
    }))
    .unwrap();
    let arch_page = domain.observe(&auth(OWNER, false), &arch_q).await.unwrap();
    assert_eq!(arch_page.rows.len(), 1);
    assert_eq!(arch_page.rows[0]["id"], json!(archived.id));
    assert_eq!(arch_page.rows[0]["archived"], json!(1));

    // 3. Stage filter returns only TODO items.
    let stage_q: Observation = serde_json::from_value(json!({
        "topic": "tasks",
        "stage": "TODO",
        "limit": 20
    }))
    .unwrap();
    let stage_page = domain.observe(&auth(OWNER, false), &stage_q).await.unwrap();
    assert_eq!(stage_page.rows.len(), 1);
    assert_eq!(stage_page.rows[0]["id"], json!(draft.id));

    // 4. Inbox aggregates paused run across visible projects.
    let inbox_q: Observation = serde_json::from_value(json!({
        "topic": "inbox",
        "limit": 50
    }))
    .unwrap();
    let inbox = domain.observe(&auth(OWNER, false), &inbox_q).await.unwrap();
    assert_eq!(inbox.rows.len(), 1);
    assert_eq!(inbox.rows[0]["kind"], json!("paused"));
    assert_eq!(inbox.rows[0]["requirementId"], json!(active.id));
    assert_eq!(inbox.meta["counts"]["paused"], json!(1));

    // 5. Structured Detail exposes English keys, revisions, actorRoles, and allowedDeliveryModes.
    let detail_q: Observation = serde_json::from_value(json!({
        "topic": "detail",
        "project": project.id,
        "requirement": active.id,
        "limit": 50
    }))
    .unwrap();
    let detail = domain
        .observe(&auth(OWNER, false), &detail_q)
        .await
        .unwrap();
    assert_eq!(detail.meta["actorRoles"], json!(["OWNER"]));
    assert_eq!(
        detail.meta["allowedDeliveryModes"],
        json!(["MANUAL_ACCEPT"])
    );
    let req_fact = detail
        .rows
        .iter()
        .find(|r| r["kind"] == "requirement")
        .unwrap();
    assert_eq!(req_fact["data"]["title"], json!("Active paused run"));
    assert!(req_fact["data"]["revision"].as_str().is_some());
    let run_fact = detail.rows.iter().find(|r| r["kind"] == "run").unwrap();
    assert_eq!(run_fact["data"]["revision"], json!(paused_run.revision));
    let item_fact = detail.rows.iter().find(|r| r["kind"] == "item").unwrap();
    assert_eq!(item_fact["data"]["phase"], json!("DEVELOP"));
    assert!(item_fact["data"]["revision"].as_str().is_some());

    // 6. Executors topic exposes executor profile + participating projects.
    let exec_q: Observation = serde_json::from_value(json!({
        "topic": "executors",
        "limit": 50
    }))
    .unwrap();
    let execs = domain.observe(&auth(OWNER, false), &exec_q).await.unwrap();
    assert_eq!(execs.rows.len(), 1);
    assert_eq!(execs.rows[0]["id"], json!(exec_id));
    assert_eq!(execs.rows[0]["projects"][0]["projectId"], json!(project.id));
    assert_eq!(execs.rows[0]["projects"][0]["roles"], json!(["DEVELOPER"]));
    // Non-member cannot observe the executor.
    let stranger_execs = domain
        .observe(&auth(STRANGER, false), &exec_q)
        .await
        .unwrap();
    assert!(stranger_execs.rows.is_empty());
    // Admin sees all executors even without project membership.
    let admin_execs = domain.observe(&auth(ADMIN, true), &exec_q).await.unwrap();
    assert_eq!(admin_execs.rows.len(), 1);
    // A shared executor has a separate membership and a live lease in the private project.
    let mut private_cmd = project_command(9810);
    private_cmd.owner_principal_id = STRANGER.into();
    let private = domain
        .project_register(&auth(ADMIN, true), private_cmd)
        .await
        .unwrap()
        .result
        .project;
    domain.project_member_set(&auth(STRANGER,false),serde_json::from_value(json!({
        "project_id":private.id,"expected_revision":"1","idempotency_key":key(9811),
        "principal_id":exec_id,"roles":["DEVELOPER"],"enabled":true,"reason":"private assignment"
    })).unwrap()).await.unwrap();
    let second_req = domain
        .requirement_create(
            &auth(STRANGER, false),
            requirement_command(&private.id, 9812),
        )
        .await
        .unwrap()
        .result
        .requirement;
    let second = domain.requirement_activate(&auth(STRANGER,false),serde_json::from_value(json!({
        "project_id":private.id,"requirement_id":second_req.id,"version":"1","expected_revision":"1","idempotency_key":key(9813),"base_sha":"b".repeat(40)
    })).unwrap()).await.unwrap().result;
    let pool = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new()
            .filename(_dir.path().join("test.db"))
            .foreign_keys(true),
    )
    .await
    .unwrap();
    sqlx::query("INSERT INTO executions(id,project_id,work_item_id,phase,attempt_no,fence,principal_id,state,lease_duration_ms,leased_at_ms,lease_expires_at_ms,hard_deadline_ms,candidate_epoch,work_ref) VALUES ('observer-lease',?,?,'DEVELOP',1,1,?,'RUNNING',60000,100,4102444800000,4102444800000,0,'refs/heads/fixture')")
        .bind(&private.id).bind(&second.work_items[0].id).bind(exec_id).execute(&pool).await.unwrap();
    for filter in [None, Some(project.id.clone())] {
        let q = Observation {
            project: filter,
            ..exec_q.clone()
        };
        let page = domain.observe(&auth(OWNER, false), &q).await.unwrap();
        assert_eq!(page.rows.len(), 1);
        assert_eq!(page.rows[0]["projects"].as_array().unwrap().len(), 1);
        assert_eq!(page.rows[0]["projects"][0]["projectId"], project.id);
        assert_eq!(page.rows[0]["inflight"], 0);
    }
    let both = domain.observe(&auth(ADMIN, true), &exec_q).await.unwrap();
    assert_eq!(both.rows[0]["projects"].as_array().unwrap().len(), 2);
    assert_eq!(both.rows[0]["inflight"], 1);
    // A user in both projects still gets only the requested partition. Project B
    // has a lease but no inbox items; project A has one paused run.
    domain.project_member_set(&auth(STRANGER,false),serde_json::from_value(json!({
        "project_id":private.id,"expected_revision":"2","idempotency_key":key(9814),
        "principal_id":OWNER,"roles":["EDITOR"],"enabled":true,"reason":"temporary membership"
    })).unwrap()).await.unwrap();
    let filtered = Observation {
        project: Some(private.id.clone()),
        ..inbox_q.clone()
    };
    // An actor in both projects sees correct per-scope totals, including when the requested page is empty.
    for (scope, total) in [
        (None, 3),
        (Some(project.id.clone()), 2),
        (Some(private.id.clone()), 1),
    ] {
        for page in [0, 1, 10] {
            let q: Observation = serde_json::from_value(
                json!({"topic":"tasks","project":scope,"limit":1,"page":page}),
            )
            .unwrap();
            let g = Observation {
                keyword: Some(String::new()),
                ..q.clone()
            };
            let who = auth(OWNER, false);
            let got = domain.observe(&who, &q).await.unwrap();
            assert_eq!(got.meta["total"], total);
            assert_eq!(got, domain.observe(&who, &g).await.unwrap());
        }
    }
    let inbox_b = domain
        .observe(&auth(OWNER, false), &filtered)
        .await
        .unwrap();
    assert!(inbox_b.rows.is_empty());
    assert_eq!(inbox_b.meta["total"], 0);
    let filtered = Observation {
        project: Some(private.id.clone()),
        ..exec_q.clone()
    };
    let b = domain
        .observe(&auth(OWNER, false), &filtered)
        .await
        .unwrap();
    assert_eq!(b.rows[0]["projects"].as_array().unwrap().len(), 1);
    assert_eq!(b.rows[0]["projects"][0]["projectId"], private.id);
    assert_eq!(b.rows[0]["inflight"], 1);
    domain
        .project_member_set(
            &auth(STRANGER, false),
            serde_json::from_value(json!({
                "project_id":private.id,"expected_revision":"3","idempotency_key":key(9815),
                "principal_id":OWNER,"roles":[],"enabled":false,"reason":"end temporary assignment"
            }))
            .unwrap(),
        )
        .await
        .unwrap();
    let all_tasks: Observation =
        serde_json::from_value(json!({"topic":"tasks","limit":1})).unwrap();
    assert_eq!(
        domain
            .observe(&auth(OWNER, false), &all_tasks)
            .await
            .unwrap()
            .meta["total"],
        2
    );
    let private_tasks = Observation {
        project: Some(private.id.clone()),
        ..all_tasks
    };
    assert_eq!(
        domain
            .observe(&auth(OWNER, false), &private_tasks)
            .await
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );
    let after = domain.observe(&auth(OWNER, false), &exec_q).await.unwrap();
    assert_eq!(after.rows[0]["projects"].as_array().unwrap().len(), 1);
    assert_eq!(after.rows[0]["inflight"], 0);
    assert_eq!(
        domain
            .observe(&auth(OWNER, false), &filtered)
            .await
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );
    assert_eq!(Topic::Inbox, inbox_q.topic);
}
