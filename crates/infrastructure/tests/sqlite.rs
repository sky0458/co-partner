//! A real, isolated SQLite file, never a production database or an in-memory substitute.
use co_partner_infrastructure::SqliteRepository;
use sqlx::Row;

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

#[tokio::test]
async fn migrates_file_and_reopens() {
    let dir = private_test_dir();
    let path = dir.path().join("co-partner.db");
    let store = SqliteRepository::open(&path).await.unwrap();
    let health = store.health().await.unwrap();
    assert_eq!(health.table_count, 24);
    assert_eq!(health.journal_mode, "wal");
    assert_eq!(health.synchronous, 2);
    assert!(health.foreign_keys);
    assert_eq!(health.busy_timeout_ms, 5_000);
    assert!(health.checks_passed);
    assert!(health.schema_matches);
    store.close().await;
    let reopened = SqliteRepository::open(&path).await.unwrap();
    assert_eq!(reopened.health().await.unwrap(), health);
    reopened.close().await;
    assert!(path.is_file());
}

// A real independent SQLx connection checks the committed migration, not the repository's own DTO.
#[tokio::test]
async fn schema_rejects_orphan_rows() {
    use sqlx::{
        sqlite::{SqliteConnectOptions, SqliteConnection},
        Connection,
    };
    let dir = private_test_dir();
    let path = dir.path().join("co-partner.db");
    let store = SqliteRepository::open(&path).await.unwrap();
    let mut other = SqliteConnection::connect_with(
        &SqliteConnectOptions::new()
            .filename(&path)
            .foreign_keys(true),
    )
    .await
    .unwrap();
    let count = sqlx::query(
        "SELECT COUNT(*) AS n FROM sqlite_master WHERE type='table' AND name='requirements'",
    )
    .fetch_one(&mut other)
    .await
    .unwrap()
    .get::<i64, _>("n");
    assert_eq!(count, 1);
    let orphan =
        sqlx::query("INSERT INTO requirements VALUES ('orphan','missing',NULL,1,1,'unknown',0,0)")
            .execute(&mut other)
            .await;
    assert!(orphan.is_err());
    let integrity = sqlx::query_scalar::<_, String>("PRAGMA integrity_check")
        .fetch_one(&mut other)
        .await
        .unwrap();
    assert_eq!(integrity, "ok");
    other.close().await.unwrap();
    store.close().await;
}

#[tokio::test]
async fn reopened_file_rejects_missing_unique_index() {
    use sqlx::{
        sqlite::{SqliteConnectOptions, SqliteConnection},
        Connection,
    };
    let dir = private_test_dir();
    let path = dir.path().join("co-partner.db");
    let store = SqliteRepository::open(&path).await.unwrap();
    store.close().await;
    let mut external = SqliteConnection::connect_with(&SqliteConnectOptions::new().filename(&path))
        .await
        .unwrap();
    sqlx::query("DROP INDEX uq_live_attempt")
        .execute(&mut external)
        .await
        .unwrap();
    external.close().await.unwrap();
    assert!(matches!(
        SqliteRepository::open(&path).await,
        Err(co_partner_infrastructure::SqliteOpenError::Unhealthy)
    ));
}

#[tokio::test]
async fn reopened_file_rejects_changed_index_predicate() {
    use sqlx::{
        sqlite::{SqliteConnectOptions, SqliteConnection},
        Connection,
    };
    let dir = private_test_dir();
    let path = dir.path().join("co-partner.db");
    let store = SqliteRepository::open(&path).await.unwrap();
    store.close().await;
    let mut external = SqliteConnection::connect_with(&SqliteConnectOptions::new().filename(&path))
        .await
        .unwrap();
    sqlx::query("DROP INDEX uq_active_resource")
        .execute(&mut external)
        .await
        .unwrap();
    sqlx::query("CREATE INDEX uq_active_resource ON resource_reservations(resource_key) WHERE released_at_ms IS NOT NULL").execute(&mut external).await.unwrap();
    external.close().await.unwrap();
    assert!(matches!(
        SqliteRepository::open(&path).await,
        Err(co_partner_infrastructure::SqliteOpenError::Unhealthy)
    ));
}

#[tokio::test]
async fn reopened_file_rejects_lookalike_system_trigger() {
    use sqlx::{
        sqlite::{SqliteConnectOptions, SqliteConnection},
        Connection,
    };
    let dir = private_test_dir();
    let path = dir.path().join("co-partner.db");
    let store = SqliteRepository::open(&path).await.unwrap();
    store.close().await;
    let mut external = SqliteConnection::connect_with(&SqliteConnectOptions::new().filename(&path))
        .await
        .unwrap();
    sqlx::query("CREATE TRIGGER sqliteX_audit AFTER INSERT ON audit_events BEGIN SELECT RAISE(ABORT,'synthetic drift'); END")
        .execute(&mut external).await.unwrap();
    external.close().await.unwrap();
    assert!(matches!(
        SqliteRepository::open(&path).await,
        Err(co_partner_infrastructure::SqliteOpenError::Unhealthy)
    ));
}

#[cfg(unix)]
#[tokio::test]
async fn database_requires_private_directory_and_file() {
    use std::{
        fs,
        os::unix::fs::{symlink, PermissionsExt},
    };
    let dir = private_test_dir();
    let unsafe_dir = dir.path().join("shared");
    fs::create_dir(&unsafe_dir).unwrap();
    fs::set_permissions(&unsafe_dir, fs::Permissions::from_mode(0o777)).unwrap();
    let shared_path = unsafe_dir.join("co-partner.db");
    assert!(SqliteRepository::open(&shared_path).await.is_err());
    assert!(!shared_path.exists());
    let path = dir.path().join("co-partner.db");
    let store = SqliteRepository::open(&path).await.unwrap();
    store.close().await;
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let alias = dir.path().join("alias.db");
    symlink(&path, &alias).unwrap();
    assert!(SqliteRepository::open(&alias).await.is_err());
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(SqliteRepository::open(&path).await.is_err());
}
