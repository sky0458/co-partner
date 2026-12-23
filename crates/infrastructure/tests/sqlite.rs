//! A real, isolated SQLite file, never a production database or an in-memory substitute.
use co_partner_infrastructure::SqliteRepository;
use sqlx::Row;
use tempfile::tempdir;

#[tokio::test]
async fn migrates_file_and_reopens() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("co-partner.db");
    let store = SqliteRepository::open(&path).await.unwrap();
    let health = store.health().await.unwrap();
    assert_eq!(health.table_count, 24);
    assert_eq!(health.journal_mode, "wal");
    assert_eq!(health.synchronous, 2);
    assert!(health.foreign_keys);
    assert_eq!(health.busy_timeout_ms, 5_000);
    assert!(health.checks_passed);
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
    let dir = tempdir().unwrap();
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
