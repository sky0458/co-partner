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

#[tokio::test]
async fn task_projection_respects_frozen_native_and_legacy_mixed_dag_phases() {
    use co_partner::contracts::observer::Observation;
    use sha2::Digest;
    let (dir, _store, domain) = fixture().await;
    let pool = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new().filename(dir.path().join("test.db")),
    )
    .await
    .unwrap();
    let mut fixtures = Vec::new();
    for (number, legacy) in [(9910_u32, false), (9920, true)] {
        let registered = domain
            .project()
            .project_register(&auth(ADMIN, true), project_command(number))
            .await
            .unwrap()
            .result;
        let project = registered.project;
        assert!(registered.policy.policy.workflow.is_some());
        if legacy {
            // Isolated fixture: reproduce the persisted pre-workflow policy row
            // before activating the DAG; no migration or receipt is fabricated.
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
            let digest = hex::encode(sha2::Sha256::digest(raw.as_bytes()));
            sqlx::query("UPDATE project_policies SET policy_json=?,digest=? WHERE project_id=? AND version=1")
                .bind(raw)
                .bind(digest)
                .bind(&project.id)
                .execute(&pool)
                .await
                .unwrap();
        }
        let requirement = domain
            .requirement()
            .requirement_create(
                &auth(OWNER, false),
                requirement_command(&project.id, number + 1),
            )
            .await
            .unwrap()
            .result
            .requirement;
        let node = |name: &str, deps: Vec<&str>| {
            json!({
                "key":name,"title":name,"instructions":"Projection fixture",
                "criterion_ids":["criterion-1"],"depends_on":deps,
                "required_capabilities":[],"allowed_paths":["**"],"resource_keys":[]
            })
        };
        let run = domain
            .requirement()
            .requirement_activate(
                &auth(OWNER, false),
                serde_json::from_value(json!({
                    "project_id":project.id,"requirement_id":requirement.id,"version":"1",
                    "expected_revision":"1","idempotency_key":key(number+2),"base_sha":"a".repeat(40),
                    "plan":{"delivery_key":"anchor","items":[node("a",vec![]),node("b",vec![]),node("anchor",vec!["a","b"])]}
                })).unwrap(),
            )
            .await
            .unwrap()
            .result;
        assert_eq!(run.work_items.len(), 3);
        assert_eq!(run.run.policy_version, "1");
        // Projection-only mixed-phase fixture, no pretend execution/evidence.
        // The genuine workflow transitions themselves are covered by MCP DAG E2E.
        let result = sqlx::query(
            "UPDATE work_items SET phase=CASE plan_key WHEN 'a' THEN 'REVIEW' WHEN 'b' THEN 'VALIDATE' ELSE 'DELIVER' END WHERE project_id=? AND run_id=?",
        )
        .bind(&project.id)
        .bind(&run.run.id)
        .execute(&pool)
        .await
        .unwrap();
        assert_eq!(result.rows_affected(), 3);
        if legacy {
            // Current project policy is native, but the immutable run is still
            // legacy. A projection must not consult the mutable current policy.
            let updated = domain
                .project()
                .project_policy_update(
                    &auth(OWNER, false),
                    ProjectPolicyUpdate {
                        project_id: project.id.clone(),
                        expected_revision: project.revision.clone(),
                        idempotency_key: key(number + 3),
                        policy: registered.policy.policy,
                        migrate_run: None,
                        reason: "upgrade current policy without migrating run".into(),
                    },
                )
                .await
                .unwrap()
                .result;
            assert_eq!(updated.policy.version, "2");
            domain
                .project()
                .project_member_set(
                    &auth(OWNER, false),
                    ProjectMemberSet {
                        project_id: project.id.clone(),
                        expected_revision: updated.project.revision,
                        idempotency_key: key(number + 4),
                        principal_id: STRANGER.into(),
                        roles: vec![ProjectRole::Reader],
                        enabled: true,
                        reason: "legacy reader only".into(),
                    },
                )
                .await
                .unwrap();
        }
        fixtures.push((project.id, requirement.id, legacy));
    }
    pool.close().await;

    for board in [false, true] {
        let q: Observation = serde_json::from_value(json!({
            "topic":"tasks","board":board,"limit":20
        }))
        .unwrap();
        let visible = domain
            .observer()
            .observe(&auth(OWNER, false), &q)
            .await
            .unwrap();
        assert_eq!(visible.rows.len(), 2);
        assert_eq!(visible.meta["total"], 2);
        assert_eq!(
            visible.meta["stageCounts"],
            json!({"REVIEW":1,"VALIDATE":1})
        );
        for (project, req, legacy) in &fixtures {
            let (stage, phases) = if *legacy {
                ("VALIDATE", "VALIDATE / REVIEW / DELIVER")
            } else {
                ("REVIEW", "REVIEW / VALIDATE / DELIVER")
            };
            let row = visible.rows.iter().find(|row| row["id"] == *req).unwrap();
            assert_eq!(row["stage"], stage);
            assert_eq!(row["phases"], phases);
            assert_eq!(row["workState"], "QUEUED");
            let mut filter = q.clone();
            filter.project = Some(project.clone());
            if !board {
                filter.stage = Some(stage.into());
            }
            let filtered = domain
                .observer()
                .observe(&auth(OWNER, false), &filter)
                .await
                .unwrap();
            assert_eq!(filtered.rows, vec![row.clone()]);
            assert_eq!(filtered.meta["total"], 1);
            assert_eq!(filtered.meta["stageCounts"][stage], 1);
            if !legacy {
                assert_eq!(
                    domain
                        .observer()
                        .observe(&auth(STRANGER, false), &filter)
                        .await
                        .unwrap_err()
                        .code,
                    ErrorCode::NotFound
                );
            }
        }
        let only_legacy = domain
            .observer()
            .observe(&auth(STRANGER, false), &q)
            .await
            .unwrap();
        assert_eq!(only_legacy.rows.len(), 1);
        assert_eq!(only_legacy.rows[0]["id"], fixtures[1].1);
        assert_eq!(only_legacy.rows[0]["phases"], "VALIDATE / REVIEW / DELIVER");
        assert_eq!(only_legacy.meta["stageCounts"], json!({"VALIDATE":1}));
        assert_eq!(only_legacy.meta["total"], 1);
        let mut general = q;
        general.keyword = Some(String::new());
        let full = domain
            .observer()
            .observe(&auth(OWNER, false), &general)
            .await
            .unwrap();
        assert_eq!(full, visible, "optimized list/board vs general projection");
    }
}

#[tokio::test]
async fn external_closure_observer_fast_facets_history_and_scope() {
    use co_partner::contracts::observer::Observation;
    let (_dir, _store, domain) = fixture().await;
    let project = domain
        .project()
        .project_register(&auth(ADMIN, true), project_command(9930))
        .await
        .unwrap()
        .result
        .project;
    let mut private = project_command(9931);
    private.owner_principal_id = STRANGER.into();
    let other = domain
        .project()
        .project_register(&auth(ADMIN, true), private)
        .await
        .unwrap()
        .result
        .project;
    let mut closed = Vec::new();
    for (index, disposition) in [
        (0, "EXTERNAL_COMPLETED"),
        (1, "SUPERSEDED"),
        (2, "EXTERNAL_COMPLETED"),
        (3, "SUPERSEDED"),
    ] {
        let req = domain
            .requirement()
            .requirement_create(
                &auth(OWNER, false),
                requirement_command(&project.id, 9940 + index),
            )
            .await
            .unwrap()
            .result
            .requirement;
        let result=domain.requirement().requirement_close_external(&auth(OWNER,false),
            serde_json::from_value(json!({"project_id":project.id,"requirement_id":req.id,
                "expected_version":"1","expected_revision":"1","idempotency_key":key(9950+index),
                "disposition":disposition,"reason":"External Owner source",
                "evidence_refs":[{"label":"External result","uri":"https://example.invalid/result","sha256":null}]})).unwrap()
        ).await.unwrap().result;
        assert!(result.run.is_none());
        closed.push(result);
    }
    // Archive one closed head and edit another closed version. Only the first
    // two remain on the current, unarchived board and project counters.
    domain
        .requirement()
        .web_requirement_archive(
            &auth(OWNER, false),
            co_partner::contracts::web_admin::ArchiveRequirement {
                project_id: project.id.clone(),
                requirement_id: closed[2].requirement.id.clone(),
                expected_revision: closed[2].requirement.revision.clone(),
                idempotency_key: key(9960),
                archived: true,
                reason: "Archive fixture".into(),
            },
        )
        .await
        .unwrap();
    let newer=domain.requirement().requirement_update(&auth(OWNER,false),
        serde_json::from_value(json!({"project_id":project.id,"requirement_id":closed[3].requirement.id,
                "expected_revision":closed[3].requirement.revision,"idempotency_key":key(9961),
                "title":"New version","body_markdown":"New content","acceptance_criteria":[{"id":"criterion-1","text":"New criterion"}],
                "reason":"New version"})).unwrap()
    ).await.unwrap().result;
    assert_eq!(newer.requirement.derived_status, RequirementStatus::Draft);
    let private_req = domain
        .requirement()
        .requirement_create(&auth(STRANGER, false), requirement_command(&other.id, 9962))
        .await
        .unwrap()
        .result
        .requirement;
    domain.requirement().requirement_close_external(&auth(STRANGER,false),
        serde_json::from_value(json!({"project_id":other.id,"requirement_id":private_req.id,"expected_version":"1",
            "expected_revision":"1","idempotency_key":key(9963),"disposition":"EXTERNAL_COMPLETED",
            "reason":"Private result","evidence_refs":[{"label":"Private","uri":"https://example.invalid/private","sha256":null}]})).unwrap()
    ).await.unwrap();
    // At least one current closure is off-page under a single-row page,
    // regardless of wall clock ties (no sleeps or synthetic data mutations).
    for index in 0..4 {
        domain
            .requirement()
            .requirement_create(
                &auth(OWNER, false),
                requirement_command(&project.id, 9970 + index),
            )
            .await
            .unwrap();
    }
    for page in [0, 1, 2, 3, 6, 10] {
        let q: Observation =
            serde_json::from_value(json!({"topic":"tasks","limit":1,"page":page})).unwrap();
        let mut general = q.clone();
        general.keyword = Some(String::new());
        let fast = domain
            .observer()
            .observe(&auth(OWNER, false), &q)
            .await
            .unwrap();
        let full = domain
            .observer()
            .observe(&auth(OWNER, false), &general)
            .await
            .unwrap();
        assert_eq!(fast, full, "page={page}");
        assert_eq!(fast.meta["total"], 7);
        assert_eq!(
            fast.meta["counts"],
            json!({"DRAFT":5,"EXTERNAL_COMPLETED":1,"SUPERSEDED":1})
        );
        assert_eq!(fast.meta["stageCounts"], json!({"TODO":5,"DONE":2}));
    }
    let board: Observation =
        serde_json::from_value(json!({"topic":"tasks","board":true,"limit":20})).unwrap();
    let all = domain
        .observer()
        .observe(&auth(OWNER, false), &board)
        .await
        .unwrap();
    assert_eq!(all.meta["stageCounts"]["DONE"], 2);
    for r in closed.iter().take(2) {
        let row = all
            .rows
            .iter()
            .find(|x| x["id"] == r.requirement.id)
            .unwrap();
        assert_eq!(row["stage"], "DONE");
        assert_eq!(
            row["status"],
            serde_json::to_value(r.requirement.derived_status).unwrap()
        );
        assert!(row["run"].is_null());
        assert_eq!(row["attention"], 0);
    }
    let status_q: Observation =
        serde_json::from_value(json!({"topic":"tasks","status":"SUPERSEDED","limit":20})).unwrap();
    let filtered = domain
        .observer()
        .observe(&auth(OWNER, false), &status_q)
        .await
        .unwrap();
    assert_eq!(filtered.rows.len(), 1);
    assert_eq!(filtered.rows[0]["id"], closed[1].requirement.id);
    assert_eq!(filtered.meta["stageCounts"], json!({"DONE":1}));
    let projects: Observation =
        serde_json::from_value(json!({"topic":"projects","limit":20})).unwrap();
    let counts = domain
        .observer()
        .observe(&auth(OWNER, false), &projects)
        .await
        .unwrap();
    assert_eq!(counts.rows.len(), 1);
    assert_eq!(counts.rows[0]["externalCompleted"], 1);
    assert_eq!(counts.rows[0]["superseded"], 1);
    assert_eq!(counts.rows[0]["done"], 0);
    let summary = domain
        .project()
        .project_get(&auth(OWNER, false), &project.id)
        .await
        .unwrap();
    assert_eq!(
        summary
            .status_summary
            .requirements_by_status
            .get("EXTERNAL_COMPLETED"),
        Some(&2)
    ); // includes archived as before
    assert_eq!(
        summary
            .status_summary
            .requirements_by_status
            .get("SUPERSEDED"),
        Some(&1)
    );
    assert!(!summary
        .status_summary
        .requirements_by_status
        .contains_key("DONE"));
    let detail: Observation = serde_json::from_value(json!({"topic":"detail","project":project.id,
        "requirement":closed[3].requirement.id,"limit":100}))
    .unwrap();
    let history = domain
        .observer()
        .observe(&auth(OWNER, false), &detail)
        .await
        .unwrap();
    assert_eq!(history.meta["currentHeadStatus"], "DRAFT");
    assert_eq!(history.meta["externalClosureEligible"], true);
    assert!(history.meta["currentRunRevision"].is_null());
    let old = history
        .rows
        .iter()
        .find(|r| r["kind"] == "externalClosure")
        .unwrap();
    assert_eq!(old["data"]["version"], 1);
    assert_eq!(old["data"]["disposition"], "SUPERSEDED");
    assert_eq!(old["data"]["recordedBy"], OWNER);
    assert_eq!(old["data"]["reason"], "External Owner source");
    assert_eq!(old["data"]["evidenceRefs"][0]["label"], "External result");
    assert!(old["data"]["cancelledRunId"].is_null());
    let unauthorized = domain
        .observer()
        .observe(&auth(STRANGER, false), &detail)
        .await
        .unwrap_err();
    assert_eq!(unauthorized.code, ErrorCode::NotFound);
    let their_board = domain
        .observer()
        .observe(&auth(STRANGER, false), &board)
        .await
        .unwrap();
    assert_eq!(their_board.rows.len(), 1);
    assert_eq!(their_board.rows[0]["id"], private_req.id);
    // An actual READY, not merely UI guess, provides authoritative exact CAS.
    let ready=domain.requirement().requirement_activate(&auth(OWNER,false),
        serde_json::from_value(json!({"project_id":project.id,"requirement_id":newer.requirement.id,
            "version":"2","expected_revision":newer.requirement.revision,"idempotency_key":key(9980),"base_sha":"a".repeat(40)})).unwrap()
    ).await.unwrap().result;
    let ready_detail = domain
        .observer()
        .observe(&auth(OWNER, false), &detail)
        .await
        .unwrap();
    assert_eq!(ready_detail.meta["currentHeadStatus"], "READY");
    assert_eq!(ready_detail.meta["externalClosureEligible"], true);
    assert_eq!(ready_detail.meta["currentRunRevision"], ready.run.revision);
}
