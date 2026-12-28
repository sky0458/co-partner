use super::*;
#[tokio::test]
async fn phase_capability_map_is_frozen_and_survives_reopen_without_touching_legacy_plans() {
    let (dir, store, domain) = fixture().await;
    let project = domain
        .project()
        .project_register(&auth(ADMIN, true), project_command(8901))
        .await
        .unwrap()
        .result
        .project;
    let req = domain
        .requirement()
        .requirement_create(&auth(OWNER, false), requirement_command(&project.id, 8902))
        .await
        .unwrap()
        .result;
    let caps =
        json!({"DEVELOP":["develop"],"VALIDATE":["validate"],"REVIEW":["review"],"DELIVER":[]});
    let cmd:RequirementActivate=serde_json::from_value(json!({"project_id":project.id,"idempotency_key":key(8903),"expected_revision":"1","requirement_id":req.requirement.id,"version":"1","base_sha":"a".repeat(40),"plan":{"delivery_key":"anchor","items":[{"key":"anchor","title":"anchor","instructions":"implement","criterion_ids":["criterion-1"],"depends_on":[],"required_capabilities":[],"phase_required_capabilities":caps,"allowed_paths":["src"],"resource_keys":[]}]}})).unwrap();
    let result = domain
        .requirement()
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
        .project()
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
    assert!(d
        .project()
        .executor_register(&owner, reg.clone())
        .await
        .is_err());
    assert!(d
        .project()
        .executor_register(
            &admin,
            ExecutorRegister {
                principal_id: ADMIN.into(),
                ..reg.clone()
            }
        )
        .await
        .is_err());
    let stored = d
        .project()
        .executor_register(&admin, reg)
        .await
        .unwrap()
        .result;
    assert_eq!(stored.kind, "HUMAN");
    assert!(d
        .review()
        .check_human_reviewer(&owner, &project.id)
        .await
        .is_err()); // OWNER is not REVIEWER.
}
