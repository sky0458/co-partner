use super::*;
#[tokio::test]
async fn activate_freezes_real_plan_atomically_and_replays() {
    let (dir, store, domain) = fixture().await;
    let project = domain
        .project()
        .project_register(&auth(ADMIN, true), project_command(31))
        .await
        .unwrap()
        .result
        .project;
    let req = domain
        .requirement()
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
            .requirement()
            .requirement_activate(&auth(OWNER, false), cyclic)
            .await
            .unwrap_err()
            .code,
        ErrorCode::PlanCycle
    );
    let activated = domain
        .requirement()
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
    let domain = DomainConfig::new(Arc::new(reopened));
    assert_eq!(
        domain
            .requirement()
            .requirement_activate(&auth(OWNER, false), command.clone())
            .await
            .unwrap(),
        activated
    );
    let read = domain
        .requirement()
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
            .requirement()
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
        .project()
        .project_register(&auth(ADMIN, true), project_cmd)
        .await
        .unwrap()
        .result
        .project;
    let req = domain
        .requirement()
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
            .requirement()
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
            .requirement()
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
        .requirement()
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
        .requirement()
        .requirement_activate(&auth(OWNER, false), command)
        .await
        .is_ok());
    pool.close().await;
}

#[tokio::test]
async fn concurrent_activation_commits_one_run() {
    let (dir, _store, domain) = fixture().await;
    let project = domain
        .project()
        .project_register(&auth(ADMIN, true), project_command(51))
        .await
        .unwrap()
        .result
        .project;
    let req = domain
        .requirement()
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
                .requirement()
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
async fn work_page_retains_dependency_order_and_sparse_cursor() {
    let (_dir, _, config) = fixture().await;
    let owner = auth(OWNER, false);
    let project = config
        .project()
        .project_register(&auth(ADMIN, true), project_command(50))
        .await
        .unwrap()
        .result
        .project;
    let req = config
        .requirement()
        .requirement_create(&owner, requirement_command(&project.id, 51))
        .await
        .unwrap()
        .result
        .requirement;
    let mut cmd = lifecycle::activation(&req);
    let item = |key: &str, depends_on: Vec<String>| PlanItemInput {
        key: key.into(),
        title: key.into(),
        instructions: "implement".into(),
        criterion_ids: vec!["criterion-1".into()],
        depends_on,
        phase_required_capabilities: None,
        required_capabilities: vec!["develop".into()],
        allowed_paths: vec!["src".into()],
        resource_keys: vec![],
    };
    cmd.plan = Some(PlanInput {
        delivery_key: "merge".into(),
        items: vec![
            item("a", vec![]),
            item("b", vec![]),
            item("merge", vec!["a".into(), "b".into()]),
        ],
    });
    let result = config
        .requirement()
        .requirement_activate(&owner, cmd)
        .await
        .unwrap()
        .result;
    let mut query = WorkItemList {
        project_id: project.id,
        limit: Some(1),
        cursor: None,
        run_id: Some(result.run.id),
        requirement_id: None,
        phase: None,
        state: None,
        eligible_only: Some(true),
        capabilities: None,
    };
    let sparse = config
        .work()
        .work_item_list(&owner, query.clone())
        .await
        .unwrap();
    assert!(sparse.items.is_empty());
    assert!(sparse.next_cursor.is_some());
    query.limit = Some(100);
    query.eligible_only = None;
    let page = config.work().work_item_list(&owner, query).await.unwrap();
    assert_eq!(page.items.len(), 3);
    let mut prerequisites: Vec<_> = page
        .items
        .iter()
        .filter(|r| r.plan_key != "merge")
        .map(|r| r.id.clone())
        .collect();
    prerequisites.sort();
    let merge = page.items.iter().find(|r| r.plan_key == "merge").unwrap();
    assert_eq!(merge.dependency_ids, prerequisites);
    assert!(page.next_cursor.is_none());
}
