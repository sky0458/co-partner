use super::*;
#[tokio::test]
async fn migrated_account_recovery_is_personal_atomic_and_one_time() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let db = SqliteRepository::open(&dir.path().join("recovery.db"))
        .await
        .unwrap();
    let srv = LocalIdentityStore::connect(db.clone(), "https://recovery-unit.example", true)
        .await
        .unwrap();
    srv.initialize().await.unwrap();
    let password = "unit-initial-valid-password";
    let receipt = srv
        .enroll(LocalNativeAccount {
            login: "theadmin".into(),
            display: "Fixture admin".into(),
            password: password.into(),
            bind_owner: None,
            admin: true,
        })
        .await
        .unwrap();
    let id = receipt.principal_id;
    // Isolated fixture models a pre-0013 account with no recovery material, not production.
    sqlx::query("UPDATE identity_accounts SET recovery_digest=NULL,credential_checkpoint=NULL WHERE principal_id=?").bind(&id).execute(&db.pool).await.unwrap();
    assert!(srv.account_preview("theadmin", true).await.is_err());
    let preview = srv.account_preview("theadmin", false).await.unwrap();
    assert!(!preview.recovery_configured);
    let changed = srv
        .rotate_local(LocalPasswordChange {
            expected: preview,
            proof: password.into(),
            new_password: "unit-normal-change-password".into(),
            recovering: false,
            restore_checkpoint: None,
        })
        .await
        .unwrap();
    let code = changed.recovery_code.unwrap();
    let expected = srv.account_preview("theadmin", true).await.unwrap();
    let change = |p: &str| LocalPasswordChange {
        expected: expected.clone(),
        proof: code.clone(),
        new_password: p.into(),
        recovering: true,
        restore_checkpoint: None,
    };
    let (a, b) = tokio::join!(
        srv.rotate_local(change("unit-a-recovered-password")),
        srv.rotate_local(change("unit-b-recovered-password"))
    );
    assert_ne!(a.is_ok(), b.is_ok());
    let winner = a.or(b).unwrap();
    assert_eq!(winner.principal_id, id);
    assert_ne!(winner.recovery_code.unwrap(), code);
    let latest = srv.account_preview("theadmin", true).await.unwrap();
    assert!(srv
        .rotate_local(LocalPasswordChange {
            expected: latest,
            proof: code,
            new_password: "unit-must-not-replay".into(),
            recovering: true,
            restore_checkpoint: None
        })
        .await
        .is_err());
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM identity_accounts WHERE principal_id=? AND is_admin=1",
    )
    .bind(&id)
    .fetch_one(&db.pool)
    .await
    .unwrap();
    assert_eq!(count, 1);
    db.close().await;
}
