//! Native SQLite connection settings, migration and integrity checks.

use std::{path::Path, time::Duration};

use sha2::{Digest, Sha256};
use sqlx::{
    migrate::Migrator,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous},
    SqlitePool,
};

static MIGRATIONS: Migrator = sqlx::migrate!("../../migrations/sqlite");
const SCHEMA_SHA256: &str = include_str!("../../../migrations/sqlite/schema.sha256");

/// Database startup and diagnostic errors; no SQL or credentials are returned to an API client.
#[derive(Debug)]
pub enum SqliteOpenError {
    /// A non-file/invalid database path.
    InvalidPath,
    /// Unsafe storage directory, file, link, permissions, or unsupported OS ACL profile.
    UnsafeStorage,
    /// Native connection/settings failure.
    Database(sqlx::Error),
    /// SQLx versioned schema migration failure.
    Migration(sqlx::migrate::MigrateError),
    /// SQLite version, schema, durability or integrity check failed.
    Unhealthy,
}

impl From<sqlx::Error> for SqliteOpenError {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

/// Observed database configuration and integrity, sampled on a reserved connection.
#[derive(Debug, PartialEq, Eq)]
pub struct SqliteHealth {
    /// Native engine version used by SQLx.
    pub version: String,
    /// Application tables, excluding SQLx metadata and SQLite internal tables.
    pub table_count: i64,
    /// Native journal mode (must be WAL).
    pub journal_mode: String,
    /// Native synchronous level (2 = FULL).
    pub synchronous: i64,
    /// Native foreign key enforcement.
    pub foreign_keys: bool,
    /// Busy timeout in milliseconds.
    pub busy_timeout_ms: i64,
    /// Actual schema structure matches the migration-chain fingerprint.
    pub schema_matches: bool,
    /// Native JSON/FK/integrity checks.
    pub checks_passed: bool,
}

/// Owns the production SQLite pool. No database handle crosses business-layer boundaries.
#[derive(Clone)]
pub struct SqliteRepository {
    pub(crate) pool: SqlitePool,
    pub(crate) observer_wake: tokio::sync::watch::Sender<u64>,
    pub(crate) resource_registry: Option<(i64, String)>,
}

// Trust boundary for the local process profile; an administrator must create a private
// directory. SQLite can create WAL/SHM sidecars only inside that owned directory.
#[cfg(target_os = "linux")]
fn private_database_path(path: &Path) -> Result<std::path::PathBuf, SqliteOpenError> {
    use std::{
        fs::{self, OpenOptions},
        io::ErrorKind,
        os::unix::fs::{MetadataExt, OpenOptionsExt},
    };
    let reject = |_| SqliteOpenError::UnsafeStorage;
    if !path.is_absolute() {
        return Err(SqliteOpenError::UnsafeStorage);
    }
    let supplied_parent = path.parent().ok_or(SqliteOpenError::UnsafeStorage)?;
    let parent = supplied_parent.canonicalize().map_err(reject)?;
    // Refuse link aliases and relative traversal. Open only the canonical path we inspected.
    if parent != supplied_parent
        || supplied_parent.components().any(|c| {
            matches!(
                c,
                std::path::Component::ParentDir | std::path::Component::CurDir
            )
        })
    {
        return Err(SqliteOpenError::UnsafeStorage);
    }
    let name = path.file_name().ok_or(SqliteOpenError::UnsafeStorage)?;
    let path = parent.join(name);
    let uid = rustix::process::geteuid().as_raw();
    // Every directory has a trusted owner and must not be replaceable by another UID.
    // A sticky ancestor such as /tmp is allowed when its owner and every contained
    // path component have trusted owners; the private leaf itself cannot be shared.
    // Linux POSIX ACL effective group mask is reflected in the group mode bits.
    for ancestor in parent.ancestors() {
        let metadata = fs::symlink_metadata(ancestor).map_err(reject)?;
        if !metadata.is_dir() || !matches!(metadata.uid(), 0) && metadata.uid() != uid {
            return Err(SqliteOpenError::UnsafeStorage);
        }
        let mode = metadata.mode();
        if ancestor == parent {
            if metadata.uid() != uid || mode & 0o077 != 0 {
                return Err(SqliteOpenError::UnsafeStorage);
            }
        } else if mode & 0o022 != 0 && mode & 0o1000 == 0 {
            return Err(SqliteOpenError::UnsafeStorage);
        }
    }
    let check = |file: &Path, required: bool| -> Result<(), SqliteOpenError> {
        match fs::symlink_metadata(file) {
            Ok(m) if m.is_file() && m.uid() == uid && m.mode() & 0o077 == 0 && m.nlink() == 1 => {
                Ok(())
            }
            Err(e) if e.kind() == ErrorKind::NotFound && !required => Ok(()),
            _ => Err(SqliteOpenError::UnsafeStorage),
        }
    };
    for suffix in ["-wal", "-shm", "-journal"] {
        let mut sidecar = path.as_os_str().to_os_string();
        sidecar.push(suffix);
        check(Path::new(&sidecar), false)?;
    }
    match fs::symlink_metadata(&path) {
        Ok(_) => {}
        Err(e) if e.kind() == ErrorKind::NotFound => {
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&path)
            {
                Ok(_) => {}
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
                Err(_) => return Err(SqliteOpenError::UnsafeStorage),
            }
        }
        Err(_) => return Err(SqliteOpenError::UnsafeStorage),
    }
    check(&path, true)?;
    Ok(path)
}

#[cfg(not(target_os = "linux"))]
fn private_database_path(_: &Path) -> Result<std::path::PathBuf, SqliteOpenError> {
    // Until this platform has an equivalent owner/ACL check, do not silently run insecurely.
    Err(SqliteOpenError::UnsafeStorage)
}

impl SqliteRepository {
    /// Open a real local database file, run versioned migrations and refuse unhealthy settings.
    pub async fn open(path: &Path) -> Result<Self, SqliteOpenError> {
        if path.as_os_str().is_empty() || path == Path::new(":memory:") {
            return Err(SqliteOpenError::InvalidPath);
        }
        let path = private_database_path(path)?;
        let options = SqliteConnectOptions::new()
            .filename(&path)
            .create_if_missing(false)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Full)
            .foreign_keys(true)
            .busy_timeout(Duration::from_secs(5));
        // SQLite serializes writers; this modest pool permits independent readers without
        // implying multiple concurrent write transactions.
        let pool = SqlitePoolOptions::new()
            .max_connections(8)
            .acquire_timeout(Duration::from_secs(10))
            .connect_with(options)
            .await?;
        let repository = Self {
            pool,
            observer_wake: tokio::sync::watch::channel(0).0,
            resource_registry: None,
        };
        // SQLite STRICT requires 3.37+. Check before migration to give a stable startup failure.
        let version = sqlx::query_scalar::<_, String>("SELECT sqlite_version()")
            .fetch_one(&repository.pool)
            .await?;
        if !supported_version(&version) {
            repository.close().await;
            return Err(SqliteOpenError::Unhealthy);
        }
        if let Err(error) = MIGRATIONS.run(&repository.pool).await {
            repository.close().await;
            return Err(SqliteOpenError::Migration(error));
        }
        let health = repository.health().await?;
        if health.table_count != 37
            || health.journal_mode != "wal"
            || health.synchronous != 2
            || !health.foreign_keys
            || health.busy_timeout_ms != 5_000
            || !health.schema_matches
            || !health.checks_passed
        {
            repository.close().await;
            return Err(SqliteOpenError::Unhealthy);
        }
        let mut secret = [0u8; 32];
        secret[..16].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
        secret[16..].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
        sqlx::query("INSERT INTO cursor_signing(singleton,signing_key) VALUES(1,?) ON CONFLICT(singleton) DO NOTHING").bind(secret.as_slice()).execute(&repository.pool).await?;
        let id = co_partner_contracts::v1::LEASE_REAPER_PRINCIPAL;
        sqlx::query("INSERT INTO principals(id,issuer,subject,kind,display_name,enabled,created_at_ms) VALUES(?,'co-partner-internal','lease-reaper','SYSTEM','Lease Reaper',1,0) ON CONFLICT(id) DO NOTHING").bind(id).execute(&repository.pool).await?;
        let valid:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM principals WHERE id=? AND issuer='co-partner-internal' AND subject='lease-reaper' AND kind='SYSTEM' AND enabled=1)").bind(id).fetch_one(&repository.pool).await?;
        if !valid {
            repository.close().await;
            return Err(SqliteOpenError::Unhealthy);
        }
        Ok(repository)
    }

    /// Inspect actual native settings and validate schema integrity without changing records.
    pub async fn health(&self) -> Result<SqliteHealth, SqliteOpenError> {
        let mut conn = self.pool.acquire().await?;
        let version = sqlx::query_scalar("SELECT sqlite_version()")
            .fetch_one(&mut *conn)
            .await?;
        let table_count = sqlx::query_scalar(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name NOT IN ('_sqlx_migrations','sqlite_sequence','sqlite_stat1','sqlite_stat4')",
        ).fetch_one(&mut *conn).await?;
        let journal_mode = sqlx::query_scalar("PRAGMA journal_mode")
            .fetch_one(&mut *conn)
            .await?;
        let synchronous = sqlx::query_scalar("PRAGMA synchronous")
            .fetch_one(&mut *conn)
            .await?;
        let foreign_keys: i64 = sqlx::query_scalar("PRAGMA foreign_keys")
            .fetch_one(&mut *conn)
            .await?;
        let busy_timeout_ms = sqlx::query_scalar("PRAGMA busy_timeout")
            .fetch_one(&mut *conn)
            .await?;
        let valid_json: i64 = sqlx::query_scalar("SELECT json_valid('{}')")
            .fetch_one(&mut *conn)
            .await?;
        let foreign_key_violation = sqlx::query("PRAGMA foreign_key_check")
            .fetch_optional(&mut *conn)
            .await?
            .is_some();
        let integrity = sqlx::query_scalar::<_, String>("PRAGMA quick_check")
            .fetch_all(&mut *conn)
            .await?;
        // Migration checksums prove historical script, not currently installed constraints.
        // Hash actual schema catalog to detect missing or changed UNIQUE indexes, predicates,
        // foreign keys, table checks, or unexpected triggers/views.
        let rows = sqlx::query_as::<_, (String, String, String, String)>(
            "SELECT type,name,tbl_name,COALESCE(sql,'') FROM sqlite_schema
            WHERE NOT (type='table' AND name=tbl_name AND name IN ('_sqlx_migrations','sqlite_sequence','sqlite_stat1','sqlite_stat4'))
            AND NOT (type='index' AND name='sqlite_autoindex__sqlx_migrations_1' AND tbl_name='_sqlx_migrations' AND sql IS NULL)
            ORDER BY type COLLATE BINARY,name COLLATE BINARY",
        )
        .fetch_all(&mut *conn)
        .await?;
        let mut digest = Sha256::new();
        for (kind, name, table, sql) in rows {
            for field in [kind, name, table, sql] {
                digest.update((field.len() as u64).to_be_bytes());
                digest.update(field.as_bytes());
            }
        }
        let schema_matches = hex::encode(digest.finalize()) == SCHEMA_SHA256.trim();
        Ok(SqliteHealth {
            version,
            table_count,
            journal_mode,
            synchronous,
            foreign_keys: foreign_keys == 1,
            busy_timeout_ms,
            schema_matches,
            checks_passed: valid_json == 1
                && !foreign_key_violation
                && integrity.as_slice() == ["ok"],
        })
    }

    /// Close the pool and wait for its connections to return.
    pub async fn close(&self) {
        self.pool.close().await;
    }
}

fn supported_version(version: &str) -> bool {
    let components: Vec<_> = version.split('.').map(str::parse::<u32>).collect();
    matches!(components.as_slice(), [Ok(major), Ok(minor), ..] if (*major, *minor) >= (3, 37))
}
