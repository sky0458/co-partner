use super::*;
#[tokio::test]
async fn revoked_native_admin_scope_cannot_cross_serialized_write() {
    use co_partner::contracts::identity::LocalNativeAccount;
    use co_partner::repository::LocalIdentityStore;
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
    let catalogue = co_partner::manager::LocalGitManager::new(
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
    d.project().project_register(&stale, first).await.unwrap();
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
        d.project()
            .project_register(&stale, project_command(9701))
            .await
            .unwrap_err()
            .code,
        ErrorCode::Forbidden
    );
    // No local or federated claim asserted by a request is an admin in the new instance.
    assert_eq!(
        d.project()
            .project_register(&auth(ADMIN, true), project_command(9702))
            .await
            .unwrap_err()
            .code,
        ErrorCode::Forbidden
    );
}

#[tokio::test]
async fn redesigned_observer_board_inbox_detail_and_executors() {
    use co_partner::contracts::observer::{Observation, Topic};

    let (_dir, store, domain) = fixture().await;
    let exec_id = "00000000-0000-4000-8000-000000000099";
    store
        .provision_executor(exec_id, "test-issuer", "exec-99", "Dev Bot")
        .await
        .unwrap();
    let project = domain
        .project()
        .project_register(&auth(ADMIN, true), project_command(9800))
        .await
        .unwrap()
        .result
        .project;
    domain
        .project()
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
        .requirement()
        .requirement_create(&auth(OWNER, false), r_draft)
        .await
        .unwrap()
        .result
        .requirement;

    let mut r_arch = requirement_command(&project.id, 9803);
    r_arch.title = "Archived low draft".into();
    r_arch.priority = Some(15);
    let archived = domain
        .requirement()
        .requirement_create(&auth(OWNER, false), r_arch)
        .await
        .unwrap()
        .result
        .requirement;
    domain
        .requirement()
        .web_requirement_archive(
            &auth(OWNER, false),
            co_partner::contracts::web_admin::ArchiveRequirement {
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
        .requirement()
        .requirement_create(&auth(OWNER, false), r_active)
        .await
        .unwrap()
        .result
        .requirement;
    let activated = domain
        .requirement()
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
        .run()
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
    let board = domain
        .observer()
        .observe(&auth(OWNER, false), &board_q)
        .await
        .unwrap();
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
                    domain.observer().observe(&who, &q).await.unwrap(),
                    domain.observer().observe(&who, &general).await.unwrap(),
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
    let arch_page = domain
        .observer()
        .observe(&auth(OWNER, false), &arch_q)
        .await
        .unwrap();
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
    let stage_page = domain
        .observer()
        .observe(&auth(OWNER, false), &stage_q)
        .await
        .unwrap();
    assert_eq!(stage_page.rows.len(), 1);
    assert_eq!(stage_page.rows[0]["id"], json!(draft.id));

    // 4. Inbox aggregates paused run across visible projects.
    let inbox_q: Observation = serde_json::from_value(json!({
        "topic": "inbox",
        "limit": 50
    }))
    .unwrap();
    let inbox = domain
        .observer()
        .observe(&auth(OWNER, false), &inbox_q)
        .await
        .unwrap();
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
        .observer()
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
    let execs = domain
        .observer()
        .observe(&auth(OWNER, false), &exec_q)
        .await
        .unwrap();
    assert_eq!(execs.rows.len(), 1);
    assert_eq!(execs.rows[0]["id"], json!(exec_id));
    assert_eq!(execs.rows[0]["projects"][0]["projectId"], json!(project.id));
    assert_eq!(execs.rows[0]["projects"][0]["roles"], json!(["DEVELOPER"]));
    // Non-member cannot observe the executor.
    let stranger_execs = domain
        .observer()
        .observe(&auth(STRANGER, false), &exec_q)
        .await
        .unwrap();
    assert!(stranger_execs.rows.is_empty());
    // Admin sees all executors even without project membership.
    let admin_execs = domain
        .observer()
        .observe(&auth(ADMIN, true), &exec_q)
        .await
        .unwrap();
    assert_eq!(admin_execs.rows.len(), 1);
    // A shared executor has a separate membership and a live lease in the private project.
    let mut private_cmd = project_command(9810);
    private_cmd.owner_principal_id = STRANGER.into();
    let private = domain
        .project()
        .project_register(&auth(ADMIN, true), private_cmd)
        .await
        .unwrap()
        .result
        .project;
    domain.project().project_member_set(&auth(STRANGER,false),serde_json::from_value(json!({
        "project_id":private.id,"expected_revision":"1","idempotency_key":key(9811),
        "principal_id":exec_id,"roles":["DEVELOPER"],"enabled":true,"reason":"private assignment"
    })).unwrap()).await.unwrap();
    let second_req = domain
        .requirement()
        .requirement_create(
            &auth(STRANGER, false),
            requirement_command(&private.id, 9812),
        )
        .await
        .unwrap()
        .result
        .requirement;
    let second = domain.requirement().requirement_activate(&auth(STRANGER,false),serde_json::from_value(json!({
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
        let page = domain
            .observer()
            .observe(&auth(OWNER, false), &q)
            .await
            .unwrap();
        assert_eq!(page.rows.len(), 1);
        assert_eq!(page.rows[0]["projects"].as_array().unwrap().len(), 1);
        assert_eq!(page.rows[0]["projects"][0]["projectId"], project.id);
        assert_eq!(page.rows[0]["inflight"], 0);
    }
    let both = domain
        .observer()
        .observe(&auth(ADMIN, true), &exec_q)
        .await
        .unwrap();
    assert_eq!(both.rows[0]["projects"].as_array().unwrap().len(), 2);
    assert_eq!(both.rows[0]["inflight"], 1);
    // A user in both projects still gets only the requested partition. Project B
    // has a lease but no inbox items; project A has one paused run.
    domain.project().project_member_set(&auth(STRANGER,false),serde_json::from_value(json!({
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
            let got = domain.observer().observe(&who, &q).await.unwrap();
            assert_eq!(got.meta["total"], total);
            assert_eq!(got, domain.observer().observe(&who, &g).await.unwrap());
        }
    }
    let inbox_b = domain
        .observer()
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
        .observer()
        .observe(&auth(OWNER, false), &filtered)
        .await
        .unwrap();
    assert_eq!(b.rows[0]["projects"].as_array().unwrap().len(), 1);
    assert_eq!(b.rows[0]["projects"][0]["projectId"], private.id);
    assert_eq!(b.rows[0]["inflight"], 1);
    domain
        .project()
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
            .observer()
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
            .observer()
            .observe(&auth(OWNER, false), &private_tasks)
            .await
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );
    let after = domain
        .observer()
        .observe(&auth(OWNER, false), &exec_q)
        .await
        .unwrap();
    assert_eq!(after.rows[0]["projects"].as_array().unwrap().len(), 1);
    assert_eq!(after.rows[0]["inflight"], 0);
    assert_eq!(
        domain
            .observer()
            .observe(&auth(OWNER, false), &filtered)
            .await
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );
    assert_eq!(Topic::Inbox, inbox_q.topic);
}
