#![cfg(target_os = "linux")]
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
    assert_eq!(health.table_count, 47);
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

#[cfg(target_os = "linux")]
#[tokio::test]
async fn unsafe_ancestor_hardlink_and_sidecars_rejected() {
    use std::{
        fs,
        os::unix::fs::{symlink, PermissionsExt},
    };
    let dir = private_test_dir();
    let parent = dir.path().join("unsafe-ancestor");
    let nested = parent.join("private");
    fs::create_dir(&parent).unwrap();
    fs::set_permissions(&parent, fs::Permissions::from_mode(0o777)).unwrap();
    fs::create_dir(&nested).unwrap();
    fs::set_permissions(&nested, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(SqliteRepository::open(&nested.join("test.db"))
        .await
        .is_err());
    let path = dir.path().join("safe.db");
    let store = SqliteRepository::open(&path).await.unwrap();
    store.close().await;
    let link = dir.path().join("hardlink");
    fs::hard_link(&path, &link).unwrap();
    assert!(SqliteRepository::open(&path).await.is_err());
    fs::remove_file(&link).unwrap();
    for suffix in ["-wal", "-shm", "-journal"] {
        let target = dir.path().join("sidecar-negative.db");
        let sidecar = dir.path().join(format!("sidecar-negative.db{suffix}"));
        symlink(&path, &sidecar).unwrap();
        assert!(SqliteRepository::open(&target).await.is_err());
        assert!(!target.exists());
        fs::remove_file(&sidecar).unwrap();
    }
    let safe = dir.path().join("private");
    fs::create_dir(&safe).unwrap();
    fs::set_permissions(&safe, fs::Permissions::from_mode(0o700)).unwrap();
    let alias = dir.path().join("alias");
    symlink(&safe, &alias).unwrap();
    assert!(SqliteRepository::open(&alias.join("test.db"))
        .await
        .is_err());
}

#[tokio::test]
async fn upgrades_initial_migration_without_rewriting_history() {
    let dir = private_test_dir();
    let migrations = dir.path().join("historical");
    std::fs::create_dir(&migrations).unwrap();
    std::fs::write(
        migrations.join("0001_initial_schema.sql"),
        include_str!("../../../migrations/sqlite/0001_initial_schema.sql"),
    )
    .unwrap();
    let path = dir.path().join("upgrade.db");
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
        .unwrap();
    let old =
        sqlx::SqlitePool::connect_with(sqlx::sqlite::SqliteConnectOptions::new().filename(&path))
            .await
            .unwrap();
    sqlx::migrate::Migrator::new(migrations)
        .await
        .unwrap()
        .run(&old)
        .await
        .unwrap();
    let count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM sqlite_schema WHERE name='run_base_proofs'")
            .fetch_one(&old)
            .await
            .unwrap();
    assert_eq!(count, 0);
    old.close().await;
    let upgraded = SqliteRepository::open(&path).await.unwrap();
    assert_eq!(upgraded.health().await.unwrap().table_count, 47);
    upgraded.close().await;
}

#[tokio::test]
async fn resource_registry_generation_is_durable_and_fences_stale_instances() {
    use co_partner_infrastructure::ControlStore;
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::Builder::new()
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap();
    let db = dir.path().join("registry.sqlite");
    let mut old = SqliteRepository::open(&db).await.unwrap();
    let first = (1, "a".repeat(64));
    old.configure_resource_registry(Some(first.clone()))
        .await
        .unwrap();
    let tx = old.begin_read().await.unwrap();
    tx.commit().await.unwrap();
    let mut new = SqliteRepository::open(&db).await.unwrap();
    assert!(new.configure_resource_registry(None).await.is_err());
    assert!(new
        .configure_resource_registry(Some((1, "b".repeat(64))))
        .await
        .is_err());
    assert!(new
        .configure_resource_registry(Some((3, "b".repeat(64))))
        .await
        .is_err());
    new.configure_resource_registry(Some((2, "b".repeat(64))))
        .await
        .unwrap();
    assert!(old.begin_read().await.is_err());
    assert!(old.begin_write().await.is_err());
    assert!(old
        .provision_human("stale-human", "fixture", "stale-human", "stale")
        .await
        .is_err());
    assert!(old
        .provision_executor("stale-worker", "fixture", "stale-worker", "stale")
        .await
        .is_err());
    assert!(old.configure_resource_registry(Some(first)).await.is_err());
    let tx = new.begin_write().await.unwrap();
    tx.commit().await.unwrap();
    new.close().await;
    old.close().await;
    let mut reopened = SqliteRepository::open(&db).await.unwrap();
    reopened
        .configure_resource_registry(Some((2, "b".repeat(64))))
        .await
        .unwrap();
    let tx = reopened.begin_read().await.unwrap();
    tx.commit().await.unwrap();
}

/// The production SQLite library (not the host's sqlite3 CLI) must pick the
/// project-scoped index for title substring scans and avoid opening Markdown body pages.
#[tokio::test]
async fn title_search_uses_the_project_cover() {
    use sqlx::{sqlite::SqliteConnectOptions, Connection, SqliteConnection};
    let dir = private_test_dir();
    let path = dir.path().join("title-index.db");
    SqliteRepository::open(&path).await.unwrap().close().await;
    let mut c = SqliteConnection::connect_with(&SqliteConnectOptions::new().filename(&path))
        .await
        .unwrap();
    let plan = sqlx::query(
        "EXPLAIN QUERY PLAN SELECT requirement_id, version FROM requirement_versions
         WHERE project_id=?1 AND instr(lower(title),lower(?2))>0",
    )
    .bind("visible-project")
    .bind("TITLE")
    .fetch_all(&mut c)
    .await
    .unwrap();
    assert!(plan.iter().any(|r| {
        r.get::<String, _>("detail")
            .contains("ix_requirement_title_search_cover")
    }));
    c.close().await.unwrap();
}
