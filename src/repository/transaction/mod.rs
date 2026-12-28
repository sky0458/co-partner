//! Transaction-scoped, storage-neutral persistence ports for durable control-plane commands.
//! The SQLite implementation executes SQL and technical constraints; all business decisions
//! (authorization, versioning, lifecycle and idempotency) are made in Domain.

use crate::contracts::history::*;
use crate::contracts::v1::{ControlError, ControlResult, ErrorCode, WorkItem};
use async_trait::async_trait;
use sqlx::{sqlite::SqliteRow, Row, Sqlite, Transaction};

use crate::repository::{records::*, SqliteRepository};
mod observer;
use crate::contracts::observer::{Observation, ObservationPage};

/// Aggregated database facts; interpretation of lifecycle labels is a domain responsibility.
#[derive(Default)]
pub struct SummaryFacts {
    pub requirements: Vec<(String, bool, i64)>,
    pub work_items: Vec<(String, String, i64)>,
    pub live_executions: i64,
    pub open_decisions: i64,
    pub open_deliveries: i64,
}

/// Open a transaction on the configured SQLite store. Dropping it rolls back uncommitted work.
#[async_trait]
pub trait ControlStore: Send + Sync {
    /// A coalesced change hint, never an authorization or an event payload.
    async fn wait_observation(&self, seen: u64) -> u64;
    /// Provision a trusted deployment identity, separate from tool authorization.
    async fn provision_human(
        &self,
        id: &str,
        issuer: &str,
        subject: &str,
        display: &str,
    ) -> ControlResult<()>;
    async fn provision_executor(
        &self,
        id: &str,
        issuer: &str,
        subject: &str,
        display: &str,
    ) -> ControlResult<()>;
    async fn begin_read(&self) -> ControlResult<SqliteTransaction>;
    async fn begin_write(&self) -> ControlResult<SqliteTransaction>;
}

pub struct SqliteTransaction {
    after_commit: Option<tokio::sync::watch::Sender<u64>>,
    tx: Transaction<'static, Sqlite>,
}

fn storage(error: sqlx::Error) -> ControlError {
    // SQLite extended result codes retain the primary code in their low 8 bits.
    let (code, message, retryable) = if let sqlx::Error::Database(db) = &error {
        let number = db.code().and_then(|c| c.parse::<i32>().ok()).unwrap_or(0);
        if matches!(number & 0xff, 5 | 6) {
            (
                ErrorCode::DbBusy,
                "Database is busy; retry the same operation.",
                true,
            )
        } else if db.is_unique_violation() {
            (
                ErrorCode::AlreadyExists,
                "A record with that identity already exists.",
                false,
            )
        } else {
            (
                ErrorCode::InternalError,
                "Persistent storage rejected the operation.",
                false,
            )
        }
    } else if matches!(error, sqlx::Error::PoolTimedOut | sqlx::Error::PoolClosed) {
        (
            ErrorCode::ServiceUnavailable,
            "Storage temporarily unavailable.",
            true,
        )
    } else {
        (
            ErrorCode::InternalError,
            "Persistent storage operation failed.",
            false,
        )
    };
    ControlError {
        code,
        message: message.into(),
        retryable,
        details: Default::default(),
    }
}

#[async_trait]
impl ControlStore for SqliteRepository {
    async fn wait_observation(&self, seen: u64) -> u64 {
        let mut watch = self.observer_wake.subscribe();
        let current = *watch.borrow_and_update();
        if current != seen {
            return current;
        }
        let _ = watch.changed().await;
        let next = *watch.borrow();
        next
    }
    async fn provision_human(
        &self,
        id: &str,
        issuer: &str,
        subject: &str,
        display: &str,
    ) -> ControlResult<()> {
        SqliteRepository::provision_human(self, id, issuer, subject, display).await
    }

    async fn provision_executor(
        &self,
        id: &str,
        issuer: &str,
        subject: &str,
        display: &str,
    ) -> ControlResult<()> {
        self.provision_principal(id, issuer, subject, display, "EXECUTOR")
            .await
    }
    async fn begin_read(&self) -> ControlResult<SqliteTransaction> {
        let mut tx = self.pool.begin().await.map_err(storage)?;
        self.verify_registry(&mut tx).await?;
        Ok(SqliteTransaction {
            tx,
            after_commit: None,
        })
    }

    async fn begin_write(&self) -> ControlResult<SqliteTransaction> {
        // SQLite write ownership must precede reading permissions, receipts and CAS facts.
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(storage)?;
        self.verify_registry(&mut tx).await?;
        Ok(SqliteTransaction {
            tx,
            after_commit: Some(self.observer_wake.clone()),
        })
    }
}

impl SqliteRepository {
    fn registry_error() -> ControlError {
        ControlError{code:ErrorCode::ServiceUnavailable,message:"Trusted resource registry generation changed; restart with current deployment configuration.".into(),retryable:false,details:Default::default()}
    }
    async fn verify_registry(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    ) -> ControlResult<()> {
        let current: Option<(i64, String)> = sqlx::query_as(
            "SELECT generation,registry_digest FROM resource_registry WHERE singleton=1",
        )
        .fetch_optional(&mut **tx)
        .await
        .map_err(storage)?;
        if current != self.resource_registry {
            return Err(Self::registry_error());
        }
        Ok(())
    }
    /// Trusted deployment startup only. Serialize generation changes with business writes.
    pub async fn configure_resource_registry(
        &mut self,
        identity: Option<(i64, String)>,
    ) -> ControlResult<()> {
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(storage)?;
        let current: Option<(i64, String)> = sqlx::query_as(
            "SELECT generation,registry_digest FROM resource_registry WHERE singleton=1",
        )
        .fetch_optional(&mut *tx)
        .await
        .map_err(storage)?;
        if current == identity {
            tx.commit().await.map_err(storage)?;
            self.resource_registry = identity;
            return Ok(());
        }
        let Some((generation, digest)) = identity.as_ref() else {
            return Err(Self::registry_error());
        };
        if *generation <= 0
            || digest.len() != 64
            || !digest
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        {
            return Err(Self::registry_error());
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .and_then(|d| i64::try_from(d.as_millis()).ok())
            .ok_or_else(Self::registry_error)?;
        match current {
            None => {
                if *generation != 1 {
                    return Err(Self::registry_error());
                }
                sqlx::query("INSERT INTO resource_registry(singleton,generation,registry_digest,updated_at_ms) VALUES(1,?,?,?)").bind(generation).bind(digest).bind(now).execute(&mut *tx).await.map_err(storage)?;
            }
            Some((old, old_digest)) => {
                if old.checked_add(1) != Some(*generation) {
                    return Err(Self::registry_error());
                }
                if sqlx::query("UPDATE resource_registry SET generation=?,registry_digest=?,updated_at_ms=? WHERE singleton=1 AND generation=? AND registry_digest=?").bind(generation).bind(digest).bind(now).bind(old).bind(old_digest).execute(&mut *tx).await.map_err(storage)?.rows_affected()!=1{return Err(Self::registry_error());}
            }
        }
        tx.commit().await.map_err(storage)?;
        self.resource_registry = identity;
        Ok(())
    }
    /// Provision an explicit human identity through a trusted local bootstrap boundary.
    /// Never exposed as an MCP tool; a preexisting issuer/subject cannot be silently replaced.
    pub async fn provision_human(
        &self,
        id: &str,
        issuer: &str,
        subject: &str,
        display: &str,
    ) -> ControlResult<()> {
        self.provision_principal(id, issuer, subject, display, "HUMAN")
            .await
    }
    async fn provision_principal(
        &self,
        id: &str,
        issuer: &str,
        subject: &str,
        display: &str,
        kind: &str,
    ) -> ControlResult<()> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .and_then(|d| i64::try_from(d.as_millis()).ok())
            .ok_or_else(|| ControlError {
                code: ErrorCode::InternalError,
                message: "System UTC clock is invalid.".into(),
                retryable: false,
                details: Default::default(),
            })?;
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(storage)?;
        self.verify_registry(&mut tx).await?;
        sqlx::query("INSERT INTO principals(id,issuer,subject,kind,display_name,enabled,created_at_ms) VALUES (?,?,?,?,?,1,?)")
            .bind(id).bind(issuer).bind(subject).bind(kind).bind(display).bind(now)
            .execute(&mut *tx).await.map_err(storage)?;
        tx.commit().await.map_err(storage)?;
        Ok(())
    }
}

#[macro_use]
mod mapping;
use mapping::*;
const RUN_SELECT: &str = "SELECT r.*, p.digest AS policy_digest, EXISTS(SELECT 1 FROM work_items w JOIN executions e ON e.project_id=w.project_id AND e.work_item_id=w.id WHERE w.project_id=r.project_id AND w.run_id=r.id) AS has_execution, EXISTS(SELECT 1 FROM run_base_proofs b WHERE b.project_id=r.project_id AND b.run_id=r.id AND b.base_sha=r.base_sha) AS base_verified FROM requirement_runs r JOIN project_policies p ON p.project_id=r.project_id AND p.version=r.policy_version";
// No directory is eligible merely because a fence expired or was revoked. Only
// explicitly settled normal execution or independently attested cessation may
// authorize non-force retirement. NO_EFFECT alone does not prove a worker stopped.
const WORKSPACE_RETIREMENT: &str = "e.workspace_cleanup_after_ms<=? AND e.workspace_phase IN ('PENDING','ACTIVE') AND e.ended_at_ms IS NOT NULL AND ((e.reconciliation_state='NOT_REQUIRED' AND e.state='SUCCEEDED') OR (e.reconciliation_state='RESOLVED' AND e.reconciliation_outcome='STOPPED' AND e.reconciled_by IS NOT NULL AND e.reconciled_by<>e.principal_id AND e.reconciled_at_ms>=e.ended_at_ms)) AND NOT EXISTS(SELECT 1 FROM external_operations o WHERE o.project_id=e.project_id AND o.execution_id=e.id AND o.state IN ('INTENDED','SENT','UNKNOWN')) AND r.repository_base_json IS NOT NULL";
const WORKSPACE_JOINS: &str = " FROM executions e JOIN work_items i ON i.project_id=e.project_id AND i.id=e.work_item_id JOIN requirement_runs r ON r.id=i.run_id AND r.project_id=i.project_id WHERE ";
mod session;
pub use session::SessionRepository;
mod history;
pub use history::HistoryRepository;
mod workspace;
pub use workspace::WorkspaceRepository;
mod observation;
pub use observation::ObservationRepository;
mod membership;
pub use membership::MembershipRepository;
mod execution;
pub use execution::ExecutionRepository;
mod requirement;
pub use requirement::RequirementRepository;
mod work;
pub use work::WorkRepository;
mod review;
pub use review::ReviewRepository;
mod audit;
pub use audit::AuditRepository;
mod decision;
pub use decision::DecisionRepository;
mod run;
pub use run::RunRepository;
mod project;
pub use project::ProjectRepository;
mod delivery;
pub use delivery::DeliveryRepository;
mod evidence;
pub use evidence::EvidenceRepository;
impl SqliteTransaction {
    pub async fn commit(self) -> ControlResult<()> {
        self.tx.commit().await.map_err(storage)?;
        if let Some(wake) = self.after_commit {
            wake.send_modify(|n| *n = n.wrapping_add(1));
        }
        Ok(())
    }
}
mod page_facts;
pub use page_facts::{WorkFacts, WorkPageFacts};
