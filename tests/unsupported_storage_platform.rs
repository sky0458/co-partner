//! Non-Linux does not silently start an unsecured local profile.
#![cfg(not(target_os = "linux"))]
#[tokio::test]
async fn local_storage_refuses_unvalidated_acl_profile() {
    let dir = tempfile::tempdir().unwrap();
    assert!(matches!(
        co_partner::repository::SqliteRepository::open(&dir.path().join("db.sqlite")).await,
        Err(co_partner::repository::SqliteOpenError::UnsafeStorage)
    ));
}
