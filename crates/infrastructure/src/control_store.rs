//! Transaction-scoped, storage-neutral persistence ports for durable control-plane commands.
//! The SQLite implementation executes SQL and technical constraints; all business decisions
//! (authorization, versioning, lifecycle and idempotency) are made in Domain.

use async_trait::async_trait;
use co_partner_contracts::history::*;
use co_partner_contracts::v1::{records::*, ControlError, ControlResult, ErrorCode, WorkItem};
use sqlx::{sqlite::SqliteRow, Row, Sqlite, Transaction};

use crate::SqliteRepository;
#[path = "observer.rs"]
mod observer;
use co_partner_contracts::observer::{Observation, ObservationPage};

/// Aggregated database facts; interpretation of lifecycle labels is a domain responsibility.
#[derive(Default)]
pub struct SummaryFacts {
    pub requirements: Vec<(String, bool, i64)>,
    pub work_items: Vec<(String, String, i64)>,
    pub live_executions: i64,
    pub open_decisions: i64,
    pub open_deliveries: i64,
}

/// A connection and explicit transaction shared by one domain command.
/// Dropping an uncommitted transaction rolls back all data, audit and receipt writes.
#[async_trait]
pub trait ControlTransaction: Send {
    async fn web_session_current(
        &mut self,
        sid: &str,
        principal: &str,
        admin: bool,
        now: i64,
    ) -> ControlResult<bool>;
    async fn revoke_web_sessions(
        &mut self,
        target: &str,
        actor: &str,
        reason: &str,
        now: i64,
    ) -> ControlResult<()>;

    async fn history_preview(&mut self, id: &str) -> ControlResult<Option<HistoryPreviewRow>>;
    async fn history_add_preview(&mut self, r: &HistoryPreviewRow, now: i64) -> ControlResult<()>;
    async fn history_consume_preview(&mut self, id: &str, now: i64) -> ControlResult<bool>;
    async fn history_batch(&mut self, id: &str) -> ControlResult<Option<HistoryBatchRow>>;
    async fn history_add_batch(&mut self, r: &HistoryBatchRow) -> ControlResult<()>;
    async fn history_delegated_creation_receipt(
        &mut self,
        project: &str,
        batch: &str,
        actor: &str,
    ) -> ControlResult<bool>;
    async fn history_project_key(
        &mut self,
        key: &str,
    ) -> ControlResult<Option<HistoricalProjectRow>>;
    async fn history_project_id(&mut self, id: &str)
        -> ControlResult<Option<HistoricalProjectRow>>;
    async fn history_project_link(
        &mut self,
        id: &str,
    ) -> ControlResult<Option<HistoricalProjectRow>>;
    async fn history_add_project(&mut self, r: &HistoricalProjectRow) -> ControlResult<()>;
    async fn history_attach_project(
        &mut self,
        id: &str,
        project: &str,
        batch: &str,
    ) -> ControlResult<bool>;
    async fn history_task_key(
        &mut self,
        project: &str,
        key: &str,
    ) -> ControlResult<Option<HistoricalTaskRow>>;
    async fn history_task_id(&mut self, id: &str) -> ControlResult<Option<HistoricalTaskRow>>;
    async fn history_add_task(&mut self, r: &HistoricalTaskRow) -> ControlResult<()>;
    async fn history_archive_event(&mut self, id: &str)
        -> ControlResult<Option<HistoryArchiveRow>>;
    async fn history_archive_task(
        &mut self,
        r: &HistoryArchiveRow,
        expected: i64,
    ) -> ControlResult<bool>;
    async fn history_project_slug(&mut self, key: &str) -> ControlResult<Option<ProjectRow>>;
    async fn history_observe(
        &mut self,
        actor: &str,
        admin: bool,
        q: &Observation,
    ) -> ControlResult<ObservationPage>;

    async fn native_admin_current(
        &mut self,
        principal: &str,
        issuer: &str,
    ) -> ControlResult<Option<bool>>;
    async fn web_principal_disable_allowed(
        &mut self,
        administrator: &str,
        target: &str,
    ) -> ControlResult<bool>;
    async fn web_principal_disable(&mut self, target: &str, now: i64) -> ControlResult<bool>;
    async fn web_project_rename(
        &mut self,
        p: &str,
        name: &str,
        expected: i64,
        now: i64,
    ) -> ControlResult<bool>;
    async fn requirement_archived(&mut self, p: &str, id: &str) -> ControlResult<bool>;
    async fn web_requirement_archive(
        &mut self,
        p: &str,
        id: &str,
        actor: &str,
        archived: bool,
        expected: i64,
        now: i64,
    ) -> ControlResult<bool>;

    async fn workspace_phase(
        &mut self,
        p: &str,
        e: &str,
        phase: &str,
        path: Option<&str>,
    ) -> ControlResult<()>;
    async fn workspace_cleanup_defer(
        &mut self,
        p: &str,
        id: &str,
        observed: i64,
        now: i64,
    ) -> ControlResult<()>;
    async fn workspace_retirements(&mut self, now: i64) -> ControlResult<Vec<(String, String)>>;
    async fn workspace_retirement(
        &mut self,
        project: &str,
        id: &str,
        now: i64,
    ) -> ControlResult<Option<(String, String, i64)>>;
    async fn observation_stamp(&mut self, principal: &str) -> ControlResult<(i64, i64)>;
    async fn observe(
        &mut self,
        actor: &str,
        q: &Observation,
        now: i64,
    ) -> ControlResult<ObservationPage>;
    async fn principal_by_subject(
        &mut self,
        issuer: &str,
        subject: &str,
    ) -> ControlResult<Option<Principal>>;
    async fn expired_executions(
        &mut self,
        now: i64,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<ExecutionRow>>;
    async fn executor_page(
        &mut self,
        f: &co_partner_contracts::v1::ExecutorList,
        role: Option<&str>,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<ExecutorListRow>>;
    async fn requirements_page(
        &mut self,
        f: &co_partner_contracts::v1::RequirementList,
        updated_since: Option<i64>,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<RequirementRow>>;
    async fn versions_page(
        &mut self,
        project: &str,
        requirement: &str,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<VersionRow>>;
    async fn runs_page(
        &mut self,
        project: &str,
        requirement: &str,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<RunRow>>;
    async fn work_page(
        &mut self,
        f: &co_partner_contracts::v1::WorkItemList,
        phase: Option<&str>,
        state: Option<&str>,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<WorkRow>>;
    async fn latest_execution(
        &mut self,
        project: &str,
        item: &str,
    ) -> ControlResult<Option<ExecutionRow>>;
    async fn execution_evidence_summary(
        &mut self,
        project: &str,
        id: &str,
    ) -> ControlResult<Vec<(String, i64)>>;
    async fn reviews_page(
        &mut self,
        f: &co_partner_contracts::v1::ReviewList,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<ReviewRow>>;
    async fn review_finding_ids(
        &mut self,
        project: &str,
        review: &str,
        relation: &str,
    ) -> ControlResult<Vec<String>>;
    async fn findings_page(
        &mut self,
        f: &co_partner_contracts::v1::FindingList,
        state: Option<&str>,
        severity: Option<&str>,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<FindingRow>>;
    async fn audit_page(
        &mut self,
        f: &co_partner_contracts::v1::AuditList,
        after: i64,
        limit: i64,
    ) -> ControlResult<Vec<AuditRow>>;
    async fn insert_decision(&mut self, d: &DecisionRow) -> ControlResult<()>;
    async fn decision(&mut self, project: &str, id: &str) -> ControlResult<Option<DecisionRow>>;
    async fn resolve_decision(&mut self, d: &DecisionRow, expected: i64) -> ControlResult<bool>;
    async fn resolved_decisions(
        &mut self,
        project: &str,
        item: &str,
    ) -> ControlResult<Vec<DecisionRow>>;
    async fn decisions_page(
        &mut self,
        f: &co_partner_contracts::v1::DecisionList,
        state: Option<&str>,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<DecisionRow>>;
    async fn mark_execution_reconciled(
        &mut self,
        project: &str,
        id: &str,
        outcome: &str,
        actor: &str,
        now: i64,
    ) -> ControlResult<bool>;
    async fn run_items(&mut self, project: &str, run: &str) -> ControlResult<Vec<WorkRow>>;
    async fn set_run_control(
        &mut self,
        run: &RunRow,
        expected: i64,
        now: i64,
    ) -> ControlResult<bool>;
    async fn set_work_control(
        &mut self,
        row: &WorkRow,
        expected: i64,
        now: i64,
        ended: Option<i64>,
    ) -> ControlResult<bool>;
    async fn pending_run_reconciliation(
        &mut self,
        project: &str,
        run: &str,
    ) -> ControlResult<Vec<String>>;
    async fn pending_item_reconciliation(
        &mut self,
        project: &str,
        item: &str,
    ) -> ControlResult<Vec<String>>;
    async fn count_open_item_decisions(&mut self, project: &str, item: &str) -> ControlResult<i64>;
    async fn cancel_item_decisions(
        &mut self,
        project: &str,
        item: &str,
        now: i64,
    ) -> ControlResult<()>;
    async fn cursor_key(&mut self) -> ControlResult<Vec<u8>>;
    async fn projects_page(
        &mut self,
        actor: &str,
        enabled: Option<bool>,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<ProjectRow>>;
    async fn deliveries_page(
        &mut self,
        project: &str,
        run: &str,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<DeliveryRow>>;
    async fn evidence_page(
        &mut self,
        filter: &co_partner_contracts::v1::EvidenceList,
        kind: Option<&str>,
        verification: Option<&str>,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<EvidenceRow>>;
    async fn executions_page(
        &mut self,
        filter: &co_partner_contracts::v1::ExecutionList,
        state: Option<&str>,
        phase: Option<&str>,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<ExecutionRow>>;
    async fn principal(&mut self, id: &str) -> ControlResult<Option<Principal>>;
    async fn roles(&mut self, project: &str, principal: &str) -> ControlResult<Vec<String>>;
    async fn executor_profile(
        &mut self,
        principal: &str,
    ) -> ControlResult<Option<ExecutorProfileRow>>;
    async fn insert_executor_profile(&mut self, row: &ExecutorProfileRow) -> ControlResult<()>;
    async fn replace_executor_profile(
        &mut self,
        row: &ExecutorProfileRow,
        expected: i64,
    ) -> ControlResult<bool>;
    async fn count_enabled_owners(&mut self, project: &str) -> ControlResult<i64>;
    async fn web_native_initialized(&mut self) -> ControlResult<bool>;
    async fn native_login_active(&mut self, principal: &str) -> ControlResult<bool>;
    async fn count_enabled_native_owners(&mut self, project: &str) -> ControlResult<i64>;
    async fn set_member_roles(
        &mut self,
        project: &str,
        principal: &str,
        removed: &[String],
        added: &[String],
        now: i64,
    ) -> ControlResult<()>;
    async fn live_executions(
        &mut self,
        principal: Option<&str>,
        project: Option<&str>,
    ) -> ControlResult<Vec<LiveExecutionRow>>;
    async fn mark_execution_revoked(
        &mut self,
        project: &str,
        execution: &str,
        now: i64,
    ) -> ControlResult<bool>;
    async fn mark_item_reconciliation_blocked(
        &mut self,
        project: &str,
        item: &str,
        now: i64,
    ) -> ControlResult<bool>;
    async fn project(&mut self, id: &str) -> ControlResult<Option<ProjectRow>>;
    async fn policy(&mut self, project: &str, version: i64) -> ControlResult<Option<PolicyRow>>;
    async fn replace_project_state(
        &mut self,
        row: &ProjectRow,
        expected_revision: i64,
    ) -> ControlResult<bool>;
    async fn insert_project(&mut self, row: &ProjectRow) -> ControlResult<()>;
    async fn insert_policy(&mut self, row: &PolicyRow) -> ControlResult<()>;
    async fn insert_owner(
        &mut self,
        project: &str,
        principal: &str,
        time_ms: i64,
    ) -> ControlResult<()>;
    async fn requirement(
        &mut self,
        project: &str,
        id: &str,
    ) -> ControlResult<Option<RequirementRow>>;
    async fn version(
        &mut self,
        project: &str,
        id: &str,
        version: i64,
    ) -> ControlResult<Option<VersionRow>>;
    async fn latest_run(
        &mut self,
        project: &str,
        requirement: &str,
        version: Option<i64>,
    ) -> ControlResult<Option<RunRow>>;
    async fn run(
        &mut self,
        project: &str,
        requirement: &str,
        id: &str,
    ) -> ControlResult<Option<RunRow>>;
    async fn invalidate_manual_authorizations(
        &mut self,
        project: Option<&str>,
        principal: Option<&str>,
        now: i64,
    ) -> ControlResult<Vec<(String, String)>>;
    async fn reopen_approved_review(
        &mut self,
        project: &str,
        item: &str,
        revision: i64,
        now: i64,
    ) -> ControlResult<bool>;
    async fn delivery(&mut self, project: &str, id: &str) -> ControlResult<Option<DeliveryRow>>;
    async fn open_delivery(
        &mut self,
        project: &str,
        run: &str,
    ) -> ControlResult<Option<DeliveryRow>>;
    async fn insert_delivery(&mut self, row: &DeliveryRow) -> ControlResult<()>;
    async fn settle_delivery(&mut self, row: &DeliveryRow, expected: i64) -> ControlResult<bool>;
    async fn reauthorize_delivery(
        &mut self,
        row: &DeliveryRow,
        expected: i64,
    ) -> ControlResult<bool>;
    async fn insert_delivery_operation(
        &mut self,
        row: &DeliveryRow,
        digest: &str,
        summary: &str,
    ) -> ControlResult<()>;
    async fn delivery_operation(
        &mut self,
        project: &str,
        delivery: &str,
    ) -> ControlResult<Option<(String, String, Option<String>)>>;
    async fn record_delivery_operation(
        &mut self,
        row: &DeliveryRow,
        state: &str,
        provider_ref: Option<&str>,
        summary: &str,
    ) -> ControlResult<bool>;

    async fn link_delivery_evidence(&mut self, row: &DeliveryRow, id: &str) -> ControlResult<()>;
    async fn count_unfinished_dependencies(
        &mut self,
        project: &str,
        run: &str,
        anchor: &str,
    ) -> ControlResult<i64>;
    async fn finish_delivery_run(
        &mut self,
        run: &RunRow,
        item: &WorkRow,
        now: i64,
    ) -> ControlResult<bool>;
    async fn claim_candidates(
        &mut self,
        project: &str,
        item: Option<&str>,
        phase: Option<&str>,
        now: i64,
        after: Option<&ClaimPosition>,
    ) -> ControlResult<Vec<WorkRow>>;
    async fn work_row(&mut self, project: &str, item: &str) -> ControlResult<Option<WorkRow>>;
    async fn run_by_id(&mut self, project: &str, run: &str) -> ControlResult<Option<RunRow>>;
    async fn dependency_outputs(
        &mut self,
        project: &str,
        run: &str,
        item: &str,
    ) -> ControlResult<Vec<(String, Option<String>, String)>>;
    async fn attempt_facts(
        &mut self,
        project: &str,
        item: &str,
    ) -> ControlResult<Vec<(String, String, i64)>>;
    async fn live_count(&mut self, project: &str) -> ControlResult<i64>;
    async fn resource_occupied(&mut self, key: &str) -> ControlResult<bool>;
    async fn observe_provider_head(&mut self, row: &ProviderHeadRow) -> ControlResult<bool>;
    async fn provider_heads(
        &mut self,
        project: &str,
        item: &str,
        epoch: i64,
        sha: &str,
    ) -> ControlResult<Vec<ProviderHeadRow>>;
    async fn insert_evidence(&mut self, row: &EvidenceRow) -> ControlResult<()>;
    async fn evidence_row(&mut self, project: &str, id: &str)
        -> ControlResult<Option<EvidenceRow>>;
    async fn update_evidence_verification(&mut self, row: &EvidenceRow) -> ControlResult<bool>;
    async fn candidate_evidence(
        &mut self,
        project: &str,
        item: &str,
        epoch: i64,
        sha: &str,
    ) -> ControlResult<Vec<EvidenceRow>>;
    async fn insert_review(&mut self, row: &ReviewRow) -> ControlResult<()>;
    async fn open_findings(&mut self, project: &str, item: &str) -> ControlResult<Vec<FindingRow>>;
    async fn insert_finding(&mut self, row: &FindingRow) -> ControlResult<()>;
    async fn update_finding_severity(
        &mut self,
        project: &str,
        id: &str,
        severity: &str,
    ) -> ControlResult<()>;
    async fn resolve_finding(&mut self, row: &FindingRow) -> ControlResult<bool>;
    async fn link_review_finding(
        &mut self,
        project: &str,
        item: &str,
        review: &str,
        finding: &str,
        relation: &str,
    ) -> ControlResult<()>;
    async fn link_review_evidence(
        &mut self,
        project: &str,
        item: &str,
        review: &str,
        evidence: &str,
    ) -> ControlResult<()>;
    async fn approved_reviewers(
        &mut self,
        project: &str,
        item: &str,
        epoch: i64,
        sha: &str,
    ) -> ControlResult<Vec<String>>;
    async fn settle_review_work(
        &mut self,
        row: &WorkRow,
        expected: i64,
        now: i64,
        ended: Option<i64>,
    ) -> ControlResult<bool>;
    async fn candidate_source(
        &mut self,
        project: &str,
        item: &str,
        epoch: i64,
    ) -> ControlResult<Option<CandidateSource>>;
    async fn contributor_ids(
        &mut self,
        project: &str,
        run: &str,
        item: &str,
    ) -> ControlResult<Vec<String>>;
    async fn reviewer_already_approved(
        &mut self,
        project: &str,
        item: &str,
        epoch: i64,
        reviewer: &str,
    ) -> ControlResult<bool>;
    async fn insert_candidate(&mut self, row: &CandidateRow) -> ControlResult<()>;
    async fn end_execution(&mut self, row: &ExecutionRow) -> ControlResult<bool>;
    async fn update_reported_work(
        &mut self,
        row: &WorkRow,
        expected: i64,
        now: i64,
    ) -> ControlResult<bool>;
    async fn release_execution_resources(
        &mut self,
        project: &str,
        execution: &str,
        now: i64,
        reason: &str,
    ) -> ControlResult<()>;
    async fn pending_external_operations(
        &mut self,
        project: &str,
        execution: &str,
    ) -> ControlResult<i64>;
    async fn renew_execution(
        &mut self,
        row: &ExecutionRow,
        previous_seq: i64,
    ) -> ControlResult<bool>;
    async fn mark_execution_expired(
        &mut self,
        project: &str,
        execution: &str,
        now: i64,
    ) -> ControlResult<bool>;
    async fn active_resources(
        &mut self,
        project: &str,
        execution: &str,
    ) -> ControlResult<Vec<String>>;
    async fn insert_execution(&mut self, row: &ExecutionRow) -> ControlResult<()>;
    async fn execution_row(
        &mut self,
        project: &str,
        id: &str,
    ) -> ControlResult<Option<ExecutionRow>>;
    async fn claim_work(&mut self, row: &WorkRow, expected: i64, now: i64) -> ControlResult<bool>;
    async fn reserve_resource(
        &mut self,
        id: &str,
        project: &str,
        execution: &str,
        key: &str,
        now: i64,
    ) -> ControlResult<()>;
    async fn record_run_base_proof(
        &mut self,
        project: &str,
        run: &str,
        base: &str,
        target: &str,
        now: i64,
    ) -> ControlResult<()>;
    async fn insert_run(
        &mut self,
        row: &RunRow,
        actor: &str,
        rerun_from: Option<&str>,
    ) -> ControlResult<()>;
    async fn insert_plan_item(&mut self, item: &WorkItem, now: i64) -> ControlResult<()>;
    async fn insert_plan_dependency(
        &mut self,
        project: &str,
        run: &str,
        item: &str,
        predecessor: &str,
    ) -> ControlResult<()>;
    async fn insert_requirement(&mut self, row: &RequirementRow) -> ControlResult<()>;
    async fn insert_version(&mut self, row: &VersionRow) -> ControlResult<()>;
    async fn replace_requirement_head(
        &mut self,
        row: &RequirementRow,
        expected_revision: i64,
    ) -> ControlResult<bool>;
    async fn receipt(
        &mut self,
        principal: &str,
        scope: &str,
        tool: &str,
        key: &str,
    ) -> ControlResult<Option<ReceiptRow>>;
    async fn insert_receipt(&mut self, row: &ReceiptRow) -> ControlResult<()>;
    async fn insert_event(&mut self, row: &EventRow) -> ControlResult<()>;
    async fn summary(&mut self, project: &str) -> ControlResult<SummaryFacts>;
    async fn commit(self: Box<Self>) -> ControlResult<()>;
}

/// Backend-neutral transaction factory; later PostgreSQL implements the same boundary.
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
    async fn begin_read(&self) -> ControlResult<Box<dyn ControlTransaction>>;
    async fn begin_write(&self) -> ControlResult<Box<dyn ControlTransaction>>;
}

struct SqliteControlTransaction {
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
    async fn begin_read(&self) -> ControlResult<Box<dyn ControlTransaction>> {
        let mut tx = self.pool.begin().await.map_err(storage)?;
        self.verify_registry(&mut tx).await?;
        Ok(Box::new(SqliteControlTransaction {
            tx,
            after_commit: None,
        }))
    }

    async fn begin_write(&self) -> ControlResult<Box<dyn ControlTransaction>> {
        // SQLite write ownership must precede reading permissions, receipts and CAS facts.
        let mut tx = self
            .pool
            .begin_with("BEGIN IMMEDIATE")
            .await
            .map_err(storage)?;
        self.verify_registry(&mut tx).await?;
        Ok(Box::new(SqliteControlTransaction {
            tx,
            after_commit: Some(self.observer_wake.clone()),
        }))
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

// Reading row fields is intentionally fallible; corrupted values do not panic.
macro_rules! record {
    ($row:expr, $typ:ident, $($field:ident),+ $(,)?) => {
        Ok($typ { $($field: $row.try_get(stringify!($field)).map_err(storage)?),+ })
    };
}
fn principal_row(row: SqliteRow) -> ControlResult<Principal> {
    record!(row, Principal, id, kind, display_name, enabled)
}
fn history_project_row(row: SqliteRow) -> ControlResult<HistoricalProjectRow> {
    record!(
        row,
        HistoricalProjectRow,
        id,
        key,
        name,
        repository_url,
        owner_principal_id,
        linked_project_id,
        linked_batch_id,
        created_by,
        batch_id,
        imported_at_ms
    )
}
fn history_task_row(row: SqliteRow) -> ControlResult<HistoricalTaskRow> {
    record!(
        row,
        HistoricalTaskRow,
        id,
        history_project_id,
        key,
        external_status,
        payload_json,
        batch_id,
        imported_by,
        imported_at_ms,
        revision,
        archived_at_ms
    )
}
fn project_row(row: SqliteRow) -> ControlResult<ProjectRow> {
    record!(
        row,
        ProjectRow,
        id,
        slug,
        name,
        repository_url,
        target_ref,
        enabled,
        policy_version,
        revision,
        created_at_ms,
        updated_at_ms
    )
}
fn policy_row(row: SqliteRow) -> ControlResult<PolicyRow> {
    record!(
        row,
        PolicyRow,
        project_id,
        version,
        policy_json,
        digest,
        created_by,
        created_at_ms
    )
}
fn requirement_row(row: SqliteRow) -> ControlResult<RequirementRow> {
    record!(
        row,
        RequirementRow,
        id,
        project_id,
        external_ref,
        head_version,
        revision,
        created_by,
        created_at_ms,
        updated_at_ms
    )
}
fn version_row(row: SqliteRow) -> ControlResult<VersionRow> {
    record!(
        row,
        VersionRow,
        repository_base_json,
        project_id,
        requirement_id,
        version,
        title,
        body_markdown,
        acceptance_json,
        references_json,
        priority,
        content_sha256,
        created_by,
        created_at_ms
    )
}
fn run_row(row: SqliteRow) -> ControlResult<RunRow> {
    record!(
        row,
        RunRow,
        repository_base_json,
        id,
        project_id,
        requirement_id,
        requirement_version,
        policy_version,
        run_no,
        base_sha,
        delivery_item_id,
        state,
        revision,
        created_at_ms,
        ended_at_ms,
        has_execution,
        base_verified,
        policy_digest
    )
}
fn decision_record(row: SqliteRow) -> ControlResult<DecisionRow> {
    record!(
        row,
        DecisionRow,
        id,
        project_id,
        run_id,
        work_item_id,
        execution_id,
        question,
        options_json,
        allow_free_text,
        state,
        response_json,
        requested_by,
        resolved_by,
        revision,
        created_at_ms,
        resolved_at_ms
    )
}
fn delivery_record(row: SqliteRow) -> ControlResult<DeliveryRow> {
    record!(
        row,
        DeliveryRow,
        id,
        project_id,
        run_id,
        work_item_id,
        candidate_epoch,
        candidate_sha,
        target_ref,
        expected_target_sha,
        mode,
        state,
        authorized_by,
        confirmed_by,
        external_ref,
        observed_sha,
        reason,
        revision,
        created_at_ms,
        updated_at_ms,
        ended_at_ms
    )
}
fn internal_storage_encoding() -> ControlError {
    ControlError {
        code: ErrorCode::InternalError,
        message: "Encoding frozen stage matrix failed.".into(),
        retryable: false,
        details: Default::default(),
    }
}
fn work_record(row: SqliteRow) -> ControlResult<WorkRow> {
    record!(
        row,
        WorkRow,
        id,
        project_id,
        run_id,
        plan_key,
        role,
        title,
        instructions,
        criterion_ids_json,
        allowed_paths_json,
        required_capabilities_json,
        phase_required_capabilities_json,
        resource_keys_json,
        priority,
        phase,
        state,
        block_reason,
        paused_from,
        candidate_epoch,
        candidate_sha,
        fence_seq,
        revision,
        available_at_ms,
        created_at_ms
    )
}
fn execution_record(row: SqliteRow) -> ControlResult<ExecutionRow> {
    record!(
        row,
        ExecutionRow,
        id,
        project_id,
        work_item_id,
        phase,
        attempt_no,
        fence,
        principal_id,
        engine,
        model_label,
        state,
        lease_duration_ms,
        leased_at_ms,
        lease_expires_at_ms,
        hard_deadline_ms,
        heartbeat_seq,
        last_heartbeat_at_ms,
        candidate_epoch,
        candidate_sha,
        work_ref,
        external_ref,
        outcome_code,
        summary,
        ended_at_ms,
        reconciliation_state
    )
}
fn evidence_record(row: SqliteRow) -> ControlResult<EvidenceRow> {
    record!(
        row,
        EvidenceRow,
        id,
        project_id,
        work_item_id,
        execution_id,
        candidate_epoch,
        candidate_sha,
        kind,
        source,
        check_key,
        external_ref,
        uri,
        sha256,
        conclusion,
        metadata_json,
        verification,
        source_check_ref,
        provider_subject,
        provider_revision,
        verified_by,
        verified_at_ms,
        created_by,
        created_at_ms
    )
}
fn finding_record(row: SqliteRow) -> ControlResult<FindingRow> {
    record!(
        row,
        FindingRow,
        id,
        project_id,
        work_item_id,
        origin_review_id,
        origin_epoch,
        severity,
        fingerprint,
        location,
        description,
        reproduction,
        status,
        resolution_review_id,
        resolution_sha,
        created_at_ms,
        resolved_at_ms
    )
}
fn receipt_row(row: SqliteRow) -> ControlResult<ReceiptRow> {
    record!(
        row,
        ReceiptRow,
        principal_id,
        scope_key,
        project_id,
        tool_name,
        idempotency_key,
        request_sha256,
        result_json,
        created_at_ms
    )
}

const REQUIREMENT_UPDATED: &str = "MAX(r.updated_at_ms,COALESCE((SELECT MAX(MAX(x.updated_at_ms,COALESCE((SELECT MAX(w.updated_at_ms) FROM work_items w WHERE w.project_id=x.project_id AND w.run_id=x.id),0))) FROM requirement_runs x WHERE x.project_id=r.project_id AND x.requirement_id=r.id AND x.requirement_version=r.head_version),0))";
const REQUIREMENT_COLUMNS: &str =
    "r.id,r.project_id,r.external_ref,r.head_version,r.revision,r.created_by,r.created_at_ms";
const RUN_SELECT: &str = "SELECT r.*, p.digest AS policy_digest, EXISTS(SELECT 1 FROM work_items w JOIN executions e ON e.project_id=w.project_id AND e.work_item_id=w.id WHERE w.project_id=r.project_id AND w.run_id=r.id) AS has_execution, EXISTS(SELECT 1 FROM run_base_proofs b WHERE b.project_id=r.project_id AND b.run_id=r.id AND b.base_sha=r.base_sha) AS base_verified FROM requirement_runs r JOIN project_policies p ON p.project_id=r.project_id AND p.version=r.policy_version";
// No directory is eligible merely because a fence expired or was revoked. Only
// explicitly settled normal execution or independently attested cessation may
// authorize non-force retirement. NO_EFFECT alone does not prove a worker stopped.
const WORKSPACE_RETIREMENT: &str = "e.workspace_cleanup_after_ms<=? AND e.workspace_phase IN ('PENDING','ACTIVE') AND e.ended_at_ms IS NOT NULL AND ((e.reconciliation_state='NOT_REQUIRED' AND e.state='SUCCEEDED') OR (e.reconciliation_state='RESOLVED' AND e.reconciliation_outcome='STOPPED' AND e.reconciled_by IS NOT NULL AND e.reconciled_by<>e.principal_id AND e.reconciled_at_ms>=e.ended_at_ms)) AND NOT EXISTS(SELECT 1 FROM external_operations o WHERE o.project_id=e.project_id AND o.execution_id=e.id AND o.state IN ('INTENDED','SENT','UNKNOWN')) AND r.repository_base_json IS NOT NULL";
const WORKSPACE_JOINS: &str = " FROM executions e JOIN work_items i ON i.project_id=e.project_id AND i.id=e.work_item_id JOIN requirement_runs r ON r.id=i.run_id AND r.project_id=i.project_id WHERE ";

#[async_trait]
impl ControlTransaction for SqliteControlTransaction {
    async fn web_session_current(
        &mut self,
        sid: &str,
        principal: &str,
        admin: bool,
        now: i64,
    ) -> ControlResult<bool> {
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM web_jwt_sessions s JOIN oauth_accounts a ON a.principal_id=s.principal_id JOIN principals p ON p.id=a.principal_id JOIN web_jwt_signing k ON k.singleton=1 AND k.key_id=s.key_id WHERE s.id=? AND s.principal_id=? AND p.kind='HUMAN' AND p.enabled=1 AND a.enabled=1 AND a.restore_locked=0 AND (p.issuer=(SELECT issuer FROM oauth_configuration WHERE singleton=1) OR (a.is_admin=0 AND EXISTS(SELECT 1 FROM oauth_admin_events e WHERE e.principal_id=p.id AND e.event_name='OWNER_BIND') AND EXISTS(SELECT 1 FROM project_members m WHERE m.principal_id=p.id AND m.role='OWNER' AND m.revoked_at_ms IS NULL))) AND a.credential_revision=s.credential_revision AND a.is_admin=s.is_admin AND s.is_admin=? AND s.revoked_sec IS NULL AND s.created_sec<=? AND s.expires_sec>?)").bind(sid).bind(principal).bind(admin).bind(now).bind(now).fetch_one(&mut *self.tx).await.map_err(storage)
    }
    async fn revoke_web_sessions(
        &mut self,
        target: &str,
        actor: &str,
        reason: &str,
        now: i64,
    ) -> ControlResult<()> {
        let n=sqlx::query("UPDATE web_jwt_sessions SET revoked_sec=?,revoke_reason=? WHERE principal_id=? AND revoked_sec IS NULL").bind(now).bind(reason).bind(target).execute(&mut *self.tx).await.map_err(storage)?.rows_affected();
        if n > 0 {
            // SQLite randomblob is unnecessary for authentication; this is a unique audit id.
            sqlx::query("INSERT INTO web_jwt_events(id,actor_id,target_id,event_name,created_at_ms) VALUES(?,?,?,?,?)").bind(uuid::Uuid::new_v4().to_string()).bind(actor).bind(target).bind(reason).bind(now*1000).execute(&mut *self.tx).await.map_err(storage)?;
        }
        Ok(())
    }
    async fn history_preview(&mut self, id: &str) -> ControlResult<Option<HistoryPreviewRow>> {
        sqlx::query("SELECT * FROM historical_import_previews WHERE id=?")
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(storage)?
            .map(|r| {
                record!(
                    r,
                    HistoryPreviewRow,
                    id,
                    actor_id,
                    batch_id,
                    request_digest,
                    plan_digest,
                    expires_at_ms,
                    consumed_at_ms
                )
            })
            .transpose()
    }
    async fn history_add_preview(&mut self, r: &HistoryPreviewRow, now: i64) -> ControlResult<()> {
        sqlx::query("DELETE FROM historical_import_previews WHERE expires_at_ms<=? OR consumed_at_ms IS NOT NULL").bind(now).execute(&mut *self.tx).await.map_err(storage)?;
        let count: i64 =
            sqlx::query_scalar("SELECT count(*) FROM historical_import_previews WHERE actor_id=?")
                .bind(&r.actor_id)
                .fetch_one(&mut *self.tx)
                .await
                .map_err(storage)?;
        if count >= 16 {
            return Err(ControlError {
                code: ErrorCode::ServiceUnavailable,
                message: "Too many unconfirmed historical previews.".into(),
                retryable: true,
                details: Default::default(),
            });
        }
        sqlx::query("INSERT INTO historical_import_previews(id,actor_id,batch_id,request_digest,plan_digest,expires_at_ms) VALUES(?,?,?,?,?,?)").bind(&r.id).bind(&r.actor_id).bind(&r.batch_id).bind(&r.request_digest).bind(&r.plan_digest).bind(r.expires_at_ms).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn history_consume_preview(&mut self, id: &str, now: i64) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE historical_import_previews SET consumed_at_ms=? WHERE id=? AND expires_at_ms>? AND consumed_at_ms IS NULL").bind(now).bind(id).bind(now).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn history_batch(&mut self, id: &str) -> ControlResult<Option<HistoryBatchRow>> {
        sqlx::query("SELECT * FROM historical_import_batches WHERE id=?")
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(storage)?
            .map(|r| {
                record!(
                    r,
                    HistoryBatchRow,
                    id,
                    actor_id,
                    request_digest,
                    result_json,
                    created_at_ms
                )
            })
            .transpose()
    }
    async fn history_add_batch(&mut self, r: &HistoryBatchRow) -> ControlResult<()> {
        sqlx::query("INSERT INTO historical_import_batches(id,actor_id,request_digest,result_json,created_at_ms) VALUES(?,?,?,?,?)").bind(&r.id).bind(&r.actor_id).bind(&r.request_digest).bind(&r.result_json).bind(r.created_at_ms).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn history_delegated_creation_receipt(
        &mut self,
        project: &str,
        batch: &str,
        actor: &str,
    ) -> ControlResult<bool> {
        // Only an actual audit of this exact original creation, and no historical
        // membership whatsoever, can support the submitter's content-free receipt.
        // Revoked memberships retain rows and therefore never satisfy this test.
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM audit_events e WHERE e.project_id=?1 AND e.aggregate_id=?1 AND e.aggregate_type='PROJECT' AND e.event_type='PROJECT_REGISTERED' AND e.actor_id=?3 AND json_extract(e.payload_json,'$.history_import_batch')=?2) AND NOT EXISTS(SELECT 1 FROM project_members m WHERE m.project_id=?1 AND m.principal_id=?3)").bind(project).bind(batch).bind(actor).fetch_one(&mut *self.tx).await.map_err(storage)
    }
    async fn history_project_key(
        &mut self,
        key: &str,
    ) -> ControlResult<Option<HistoricalProjectRow>> {
        sqlx::query("SELECT *,external_key AS key FROM historical_projects WHERE external_key=?")
            .bind(key)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(storage)?
            .map(history_project_row)
            .transpose()
    }
    async fn history_project_id(
        &mut self,
        id: &str,
    ) -> ControlResult<Option<HistoricalProjectRow>> {
        sqlx::query("SELECT *,external_key AS key FROM historical_projects WHERE id=?")
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(storage)?
            .map(history_project_row)
            .transpose()
    }
    async fn history_project_link(
        &mut self,
        id: &str,
    ) -> ControlResult<Option<HistoricalProjectRow>> {
        sqlx::query(
            "SELECT *,external_key AS key FROM historical_projects WHERE linked_project_id=?",
        )
        .bind(id)
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(storage)?
        .map(history_project_row)
        .transpose()
    }
    async fn history_add_project(&mut self, r: &HistoricalProjectRow) -> ControlResult<()> {
        sqlx::query("INSERT INTO historical_projects(id,external_key,name,repository_url,owner_principal_id,linked_project_id,linked_batch_id,created_by,batch_id,imported_at_ms) VALUES(?,?,?,?,?,?,?,?,?,?)").bind(&r.id).bind(&r.key).bind(&r.name).bind(&r.repository_url).bind(&r.owner_principal_id).bind(&r.linked_project_id).bind(&r.linked_batch_id).bind(&r.created_by).bind(&r.batch_id).bind(r.imported_at_ms).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn history_attach_project(
        &mut self,
        id: &str,
        project: &str,
        batch: &str,
    ) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE historical_projects SET linked_project_id=?,linked_batch_id=? WHERE id=? AND linked_project_id IS NULL").bind(project).bind(batch).bind(id).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn history_task_key(
        &mut self,
        project: &str,
        key: &str,
    ) -> ControlResult<Option<HistoricalTaskRow>> {
        sqlx::query("SELECT *,external_key AS key FROM historical_tasks WHERE history_project_id=? AND external_key=?").bind(project).bind(key).fetch_optional(&mut *self.tx).await.map_err(storage)?.map(history_task_row).transpose()
    }
    async fn history_task_id(&mut self, id: &str) -> ControlResult<Option<HistoricalTaskRow>> {
        sqlx::query("SELECT *,external_key AS key FROM historical_tasks WHERE id=?")
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(storage)?
            .map(history_task_row)
            .transpose()
    }
    async fn history_add_task(&mut self, r: &HistoricalTaskRow) -> ControlResult<()> {
        sqlx::query("INSERT INTO historical_tasks(id,history_project_id,external_key,external_status,payload_json,batch_id,imported_by,imported_at_ms,revision,archived_at_ms) VALUES(?,?,?,?,?,?,?,?,?,?)").bind(&r.id).bind(&r.history_project_id).bind(&r.key).bind(&r.external_status).bind(&r.payload_json).bind(&r.batch_id).bind(&r.imported_by).bind(r.imported_at_ms).bind(r.revision).bind(r.archived_at_ms).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn history_archive_event(
        &mut self,
        id: &str,
    ) -> ControlResult<Option<HistoryArchiveRow>> {
        sqlx::query("SELECT * FROM historical_archive_events WHERE operation_id=?")
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(storage)?
            .map(|r| {
                record!(
                    r,
                    HistoryArchiveRow,
                    operation_id,
                    task_id,
                    actor_id,
                    request_digest,
                    reason,
                    archived,
                    revision,
                    created_at_ms
                )
            })
            .transpose()
    }
    async fn history_archive_task(
        &mut self,
        r: &HistoryArchiveRow,
        expected: i64,
    ) -> ControlResult<bool> {
        if sqlx::query(
            "UPDATE historical_tasks SET revision=?,archived_at_ms=? WHERE id=? AND revision=?",
        )
        .bind(r.revision)
        .bind(r.archived.then_some(r.created_at_ms))
        .bind(&r.task_id)
        .bind(expected)
        .execute(&mut *self.tx)
        .await
        .map_err(storage)?
        .rows_affected()
            != 1
        {
            return Ok(false);
        }
        sqlx::query("INSERT INTO historical_archive_events(operation_id,task_id,actor_id,request_digest,reason,archived,revision,created_at_ms) VALUES(?,?,?,?,?,?,?,?)").bind(&r.operation_id).bind(&r.task_id).bind(&r.actor_id).bind(&r.request_digest).bind(&r.reason).bind(r.archived).bind(r.revision).bind(r.created_at_ms).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(true)
    }
    async fn history_project_slug(&mut self, key: &str) -> ControlResult<Option<ProjectRow>> {
        sqlx::query("SELECT * FROM projects WHERE slug=?")
            .bind(key)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(storage)?
            .map(project_row)
            .transpose()
    }
    async fn history_observe(
        &mut self,
        actor: &str,
        admin: bool,
        q: &Observation,
    ) -> ControlResult<ObservationPage> {
        use co_partner_contracts::observer::Topic;
        use serde_json::json;
        let visible="((p.linked_project_id IS NULL AND (p.owner_principal_id=?1 OR (p.created_by=?1 AND ?2))) OR (p.linked_project_id IS NOT NULL AND EXISTS(SELECT 1 FROM project_members m WHERE m.project_id=p.linked_project_id AND m.principal_id=?1 AND m.revoked_at_ms IS NULL)))";
        let rel=match q.topic {
            Topic::HistoryProjects=>format!("SELECT json_object('id',p.id,'label',p.name,'key',p.external_key,'owner',p.owner_principal_id,'repository',p.repository_url,'linkedProjectId',p.linked_project_id,'linkedBatchId',p.linked_batch_id,'importedBy',p.created_by,'importedAt',p.imported_at_ms,'kind','HISTORICAL_IMPORTED','count',(SELECT count(*) FROM historical_tasks t WHERE t.history_project_id=p.id AND t.archived_at_ms IS NULL),'archivedCount',(SELECT count(*) FROM historical_tasks t WHERE t.history_project_id=p.id AND t.archived_at_ms IS NOT NULL)) AS row FROM historical_projects p WHERE {visible} AND (?3 IS NULL OR p.id=?3) AND ?4 IS NULL AND ?5 IS NULL AND (?6 IS NULL OR instr(lower(p.name),lower(?6))>0 OR instr(lower(p.external_key),lower(?6))>0) ORDER BY p.name,p.id"),
            Topic::HistoryTasks=>format!("SELECT json_object('id',t.id,'label',json_extract(t.payload_json,'$.title'),'key',t.external_key,'status',t.external_status,'kind','HISTORICAL_IMPORTED','completedAt',json_extract(t.payload_json,'$.completed_at'),'evidenceAt',json_extract(t.payload_json,'$.evidence_at'),'revision',CAST(t.revision AS TEXT),'archived',t.archived_at_ms IS NOT NULL,'importedAt',t.imported_at_ms,'importedBy',t.imported_by) AS row FROM historical_tasks t JOIN historical_projects p ON p.id=t.history_project_id WHERE {visible} AND p.id=?3 AND ?4 IS NULL AND (?5='ALL' OR (?5='ARCHIVED' AND t.archived_at_ms IS NOT NULL) OR (t.archived_at_ms IS NULL AND (?5 IS NULL OR ?5=t.external_status))) AND (?6 IS NULL OR instr(lower(json_extract(t.payload_json,'$.title')),lower(?6))>0 OR instr(lower(t.external_key),lower(?6))>0) ORDER BY t.imported_at_ms DESC,t.id"),
            Topic::HistoryDetail=>format!("SELECT json_object('id',t.id,'label',json_extract(t.payload_json,'$.title'),'key',t.external_key,'status',t.external_status,'kind','HISTORICAL_IMPORTED','payload',json(t.payload_json),'revision',CAST(t.revision AS TEXT),'archived',t.archived_at_ms IS NOT NULL,'importedAt',t.imported_at_ms,'importedBy',t.imported_by,'batch',t.batch_id,'canArchive',(?2 AND ((p.linked_project_id IS NULL AND (p.owner_principal_id=?1 OR p.created_by=?1)) OR (p.linked_project_id IS NOT NULL AND EXISTS(SELECT 1 FROM project_members a WHERE a.project_id=p.linked_project_id AND a.principal_id=?1 AND a.role='OWNER' AND a.revoked_at_ms IS NULL)))),'archiveEvents',json(coalesce((SELECT json_group_array(json_object('operation',a.operation_id,'actor',a.actor_id,'at',a.created_at_ms,'reason',a.reason,'archived',a.archived,'revision',a.revision)) FROM (SELECT * FROM historical_archive_events e WHERE e.task_id=t.id ORDER BY revision DESC LIMIT 32) a),'[]'))) AS row FROM historical_tasks t JOIN historical_projects p ON p.id=t.history_project_id WHERE {visible} AND p.id=?3 AND t.id=?4 AND ?5 IS NULL AND ?6 IS NULL"),
            _=>return Err(ControlError{code:ErrorCode::InvalidArgument,message:"Unsupported history observation.".into(),retryable:false,details:Default::default()})
        };
        let n = i64::from(q.limit);
        let offset = n * i64::from(q.page);
        let rows: Vec<String> =
            sqlx::query_scalar(&format!("SELECT row FROM ({rel}) LIMIT ?7 OFFSET ?8"))
                .bind(actor)
                .bind(admin)
                .bind(&q.project)
                .bind(&q.requirement)
                .bind(&q.status)
                .bind(&q.keyword)
                .bind(n)
                .bind(offset)
                .fetch_all(&mut *self.tx)
                .await
                .map_err(storage)?;
        let count: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM ({rel})"))
            .bind(actor)
            .bind(admin)
            .bind(&q.project)
            .bind(&q.requirement)
            .bind(&q.status)
            .bind(&q.keyword)
            .fetch_one(&mut *self.tx)
            .await
            .map_err(storage)?;
        let rows = rows
            .into_iter()
            .map(|s| {
                serde_json::from_str(&s).map_err(|_| ControlError {
                    code: ErrorCode::InternalError,
                    message: "Invalid persisted history.".into(),
                    retryable: false,
                    details: Default::default(),
                })
            })
            .collect::<ControlResult<Vec<_>>>()?;
        Ok(ObservationPage {
            rows,
            meta: json!({"total":count,"history":true}),
        })
    }

    async fn native_admin_current(
        &mut self,
        principal: &str,
        issuer: &str,
    ) -> ControlResult<Option<bool>> {
        let state:Option<Option<bool>>=sqlx::query_scalar("SELECT CASE WHEN p.issuer=? THEN EXISTS(SELECT 1 FROM oauth_accounts a WHERE a.principal_id=p.id AND a.enabled=1 AND a.is_admin=1 AND a.restore_locked=0) ELSE NULL END FROM principals p WHERE p.id=? AND p.kind='HUMAN' AND p.enabled=1").bind(issuer).bind(principal).fetch_optional(&mut *self.tx).await.map_err(storage)?;
        Ok(state.flatten())
    }

    async fn web_principal_disable_allowed(
        &mut self,
        administrator: &str,
        target: &str,
    ) -> ControlResult<bool> {
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM oauth_accounts a JOIN principals p ON p.id=a.principal_id WHERE a.principal_id=? AND a.is_admin=1 AND a.enabled=1 AND a.restore_locked=0 AND p.enabled=1 AND p.kind='HUMAN') AND EXISTS(SELECT 1 FROM principals p WHERE p.id=? AND p.kind IN ('HUMAN','EXECUTOR') AND p.enabled=1) AND NOT EXISTS(SELECT 1 FROM project_members m WHERE m.principal_id=? AND m.role='OWNER' AND m.revoked_at_ms IS NULL AND NOT EXISTS(SELECT 1 FROM project_members n JOIN principals u ON u.id=n.principal_id JOIN oauth_accounts oa ON oa.principal_id=u.id AND oa.enabled=1 AND oa.restore_locked=0 WHERE n.project_id=m.project_id AND n.role='OWNER' AND n.revoked_at_ms IS NULL AND u.enabled=1 AND u.kind='HUMAN' AND u.id<>?)) AND NOT EXISTS(SELECT 1 FROM oauth_accounts a WHERE a.principal_id=? AND a.is_admin=1 AND a.enabled=1 AND NOT EXISTS(SELECT 1 FROM oauth_accounts n JOIN principals p ON p.id=n.principal_id WHERE n.is_admin=1 AND n.enabled=1 AND n.restore_locked=0 AND p.enabled=1 AND p.kind='HUMAN' AND n.principal_id<>?))").bind(administrator).bind(target).bind(target).bind(target).bind(target).bind(target).fetch_one(&mut *self.tx).await.map_err(storage)
    }
    async fn web_principal_disable(&mut self, target: &str, now: i64) -> ControlResult<bool> {
        let n=sqlx::query("UPDATE principals SET enabled=0 WHERE id=? AND enabled=1 AND kind IN ('HUMAN','EXECUTOR')").bind(target).execute(&mut *self.tx).await.map_err(storage)?.rows_affected();
        if n != 1 {
            return Ok(false);
        }
        sqlx::query("UPDATE oauth_accounts SET enabled=0 WHERE principal_id=?")
            .bind(target)
            .execute(&mut *self.tx)
            .await
            .map_err(storage)?;
        sqlx::query("UPDATE oauth_clients SET enabled=0 WHERE actor_id=? OR grantor_id=?")
            .bind(target)
            .bind(target)
            .execute(&mut *self.tx)
            .await
            .map_err(storage)?;
        sqlx::query("UPDATE oauth_grants SET revoked_sec=? WHERE revoked_sec IS NULL AND (actor_id=? OR grantor_id=?)").bind(now/1000).bind(target).bind(target).execute(&mut *self.tx).await.map_err(storage)?;
        sqlx::query("DELETE FROM oauth_pending WHERE client_id IN (SELECT client_id FROM oauth_clients WHERE actor_id=? OR grantor_id=?)").bind(target).bind(target).execute(&mut *self.tx).await.map_err(storage)?;
        sqlx::query("UPDATE oauth_web_invites SET revoked_sec=? WHERE invited_by=? AND revoked_sec IS NULL AND consumed_sec IS NULL").bind(now/1000).bind(target).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(true)
    }
    async fn web_project_rename(
        &mut self,
        p: &str,
        name: &str,
        expected: i64,
        now: i64,
    ) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE projects SET name=?,revision=revision+1,updated_at_ms=? WHERE id=? AND revision=?").bind(name).bind(now).bind(p).bind(expected).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn requirement_archived(&mut self, p: &str, id: &str) -> ControlResult<bool> {
        sqlx::query_scalar(
            "SELECT archived_at_ms IS NOT NULL FROM requirements WHERE project_id=? AND id=?",
        )
        .bind(p)
        .bind(id)
        .fetch_one(&mut *self.tx)
        .await
        .map_err(storage)
    }
    async fn web_requirement_archive(
        &mut self,
        p: &str,
        id: &str,
        actor: &str,
        archived: bool,
        expected: i64,
        now: i64,
    ) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE requirements SET archived_at_ms=?,archived_by=?,revision=revision+1,updated_at_ms=? WHERE project_id=? AND id=? AND revision=?").bind(archived.then_some(now)).bind(archived.then_some(actor)).bind(now).bind(p).bind(id).bind(expected).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }

    async fn workspace_phase(
        &mut self,
        p: &str,
        e: &str,
        phase: &str,
        path: Option<&str>,
    ) -> ControlResult<()> {
        let row=sqlx::query("UPDATE executions SET workspace_phase=?,workspace_path=coalesce(?,workspace_path) WHERE project_id=? AND id=? AND (workspace_phase IS NULL OR workspace_phase IN ('PENDING','ACTIVE') OR workspace_phase=?)").bind(phase).bind(path).bind(p).bind(e).bind(phase).execute(&mut *self.tx).await.map_err(storage)?;
        if row.rows_affected() != 1 {
            return Err(storage(sqlx::Error::RowNotFound));
        }
        Ok(())
    }
    async fn workspace_cleanup_defer(
        &mut self,
        p: &str,
        id: &str,
        observed: i64,
        now: i64,
    ) -> ControlResult<()> {
        // Multiple processes can observe the same row; count each retry once.
        let delay = 1000i64 << observed.clamp(0, 5);
        sqlx::query("UPDATE executions SET workspace_cleanup_attempts=workspace_cleanup_attempts+1, workspace_cleanup_after_ms=?,workspace_phase=CASE WHEN workspace_cleanup_attempts>=5 THEN 'RETAINED' ELSE workspace_phase END WHERE project_id=? AND id=? AND workspace_cleanup_attempts=? AND workspace_phase IN ('PENDING','ACTIVE') AND state NOT IN ('LEASED','RUNNING')")
         .bind(now.saturating_add(delay)).bind(p).bind(id).bind(observed).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn workspace_retirements(&mut self, now: i64) -> ControlResult<Vec<(String, String)>> {
        let sql = format!("SELECT e.project_id,e.id{WORKSPACE_JOINS}{WORKSPACE_RETIREMENT} ORDER BY e.workspace_cleanup_after_ms,e.id LIMIT 32");
        sqlx::query_as(&sql)
            .bind(now)
            .fetch_all(&mut *self.tx)
            .await
            .map_err(storage)
    }
    async fn workspace_retirement(
        &mut self,
        project: &str,
        id: &str,
        now: i64,
    ) -> ControlResult<Option<(String, String, i64)>> {
        let sql = format!("SELECT json_extract(r.repository_base_json,'$.repository_url'),e.work_ref,e.workspace_cleanup_attempts{WORKSPACE_JOINS}{WORKSPACE_RETIREMENT} AND e.project_id=? AND e.id=?");
        sqlx::query_as(&sql)
            .bind(now)
            .bind(project)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(storage)
    }
    async fn observation_stamp(&mut self, principal: &str) -> ControlResult<(i64, i64)> {
        sqlx::query_as("SELECT coalesce((SELECT max(seq) FROM audit_events),0)+(SELECT count(*) FROM oauth_admin_events)+(SELECT count(*) FROM historical_import_batches)+(SELECT count(*) FROM historical_archive_events)+(SELECT count(*) FROM web_jwt_events),coalesce((SELECT min(min(e.lease_expires_at_ms,e.hard_deadline_ms)) FROM executions e WHERE e.state IN ('LEASED','RUNNING') AND min(e.lease_expires_at_ms,e.hard_deadline_ms)>CAST(unixepoch('subsec')*1000 AS INTEGER) AND EXISTS(SELECT 1 FROM project_members m WHERE m.principal_id=? AND m.project_id=e.project_id AND m.revoked_at_ms IS NULL)),0)").bind(principal).fetch_one(&mut *self.tx).await.map_err(storage)
    }
    async fn observe(
        &mut self,
        actor: &str,
        q: &Observation,
        now: i64,
    ) -> ControlResult<ObservationPage> {
        self.observer_read(actor, q, now).await
    }
    async fn principal_by_subject(
        &mut self,
        issuer: &str,
        subject: &str,
    ) -> ControlResult<Option<Principal>> {
        sqlx::query(
            "SELECT id,kind,display_name,enabled FROM principals WHERE issuer=? AND subject=?",
        )
        .bind(issuer)
        .bind(subject)
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(storage)?
        .map(principal_row)
        .transpose()
    }
    async fn expired_executions(
        &mut self,
        now: i64,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<ExecutionRow>> {
        sqlx::query("SELECT * FROM executions WHERE state IN ('LEASED','RUNNING') AND lease_expires_at_ms<=? AND (lease_expires_at_ms,id)>(?,?) ORDER BY lease_expires_at_ms,id LIMIT ?").bind(now).bind(after.time).bind(&after.id).bind(limit).fetch_all(&mut *self.tx).await.map_err(storage)?.into_iter().map(execution_record).collect()
    }
    async fn executor_page(
        &mut self,
        f: &co_partner_contracts::v1::ExecutorList,
        role: Option<&str>,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<ExecutorListRow>> {
        sqlx::query("SELECT p.id AS principal_id,p.display_name,e.engine,e.model_label,e.capabilities_json,(p.enabled AND e.enabled) AS enabled,e.revision,p.created_at_ms FROM principals p JOIN executor_profiles e ON e.principal_id=p.id WHERE p.kind='EXECUTOR' AND EXISTS(SELECT 1 FROM project_members m WHERE m.project_id=? AND m.principal_id=p.id AND m.revoked_at_ms IS NULL AND m.role IN ('DEVELOPER','VALIDATOR','REVIEWER') AND (? IS NULL OR m.role=?)) AND (? IS NULL OR (p.enabled AND e.enabled)=?) AND (p.created_at_ms,p.id)>(?,?) ORDER BY p.created_at_ms,p.id LIMIT ?").bind(&f.project_id).bind(role).bind(role).bind(f.enabled).bind(f.enabled).bind(after.time).bind(&after.id).bind(limit).fetch_all(&mut *self.tx).await.map_err(storage)?.into_iter().map(|row|record!(row,ExecutorListRow,principal_id,display_name,engine,model_label,capabilities_json,enabled,revision,created_at_ms)).collect()
    }
    async fn requirements_page(
        &mut self,
        f: &co_partner_contracts::v1::RequirementList,
        updated_since: Option<i64>,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<RequirementRow>> {
        let status = f.status.map(|v| match v {
            co_partner_contracts::v1::RequirementStatus::Draft => "DRAFT",
            co_partner_contracts::v1::RequirementStatus::Ready => "READY",
            co_partner_contracts::v1::RequirementStatus::Active => "ACTIVE",
            co_partner_contracts::v1::RequirementStatus::Paused => "PAUSED",
            co_partner_contracts::v1::RequirementStatus::Cancelling => "CANCELLING",
            co_partner_contracts::v1::RequirementStatus::Cancelled => "CANCELLED",
            co_partner_contracts::v1::RequirementStatus::Done => "DONE",
        });
        sqlx::query(&format!("SELECT {REQUIREMENT_COLUMNS},{REQUIREMENT_UPDATED} AS updated_at_ms FROM requirements r JOIN requirement_versions v ON v.project_id=r.project_id AND v.requirement_id=r.id AND v.version=r.head_version LEFT JOIN requirement_runs rr ON rr.project_id=r.project_id AND rr.id=(SELECT x.id FROM requirement_runs x WHERE x.project_id=r.project_id AND x.requirement_id=r.id AND x.requirement_version=r.head_version ORDER BY x.run_no DESC LIMIT 1) WHERE r.project_id=? AND r.archived_at_ms IS NULL AND (? IS NULL OR r.external_ref=?) AND (? IS NULL OR v.priority=?) AND (? IS NULL OR {REQUIREMENT_UPDATED}>=?) AND (? IS NULL OR CASE WHEN rr.id IS NULL THEN 'DRAFT' WHEN rr.state='ACTIVE' AND NOT EXISTS(SELECT 1 FROM work_items w JOIN executions e ON e.project_id=w.project_id AND e.work_item_id=w.id WHERE w.project_id=rr.project_id AND w.run_id=rr.id) THEN 'READY' ELSE rr.state END=?) AND (r.created_at_ms,r.id)>(?,?) ORDER BY r.created_at_ms,r.id LIMIT ?")).bind(&f.project_id).bind(&f.external_ref).bind(&f.external_ref).bind(f.priority.map(i64::from)).bind(f.priority.map(i64::from)).bind(updated_since).bind(updated_since).bind(status).bind(status).bind(after.time).bind(&after.id).bind(limit).fetch_all(&mut *self.tx).await.map_err(storage)?.into_iter().map(requirement_row).collect()
    }
    async fn versions_page(
        &mut self,
        project: &str,
        requirement: &str,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<VersionRow>> {
        sqlx::query("SELECT * FROM requirement_versions WHERE project_id=? AND requirement_id=? AND version>? ORDER BY version LIMIT ?").bind(project).bind(requirement).bind(after.time).bind(limit).fetch_all(&mut *self.tx).await.map_err(storage)?.into_iter().map(version_row).collect()
    }
    async fn runs_page(
        &mut self,
        project: &str,
        requirement: &str,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<RunRow>> {
        sqlx::query(&format!("{RUN_SELECT} WHERE r.project_id=? AND r.requirement_id=? AND r.run_no>? ORDER BY r.run_no LIMIT ?")).bind(project).bind(requirement).bind(after.time).bind(limit).fetch_all(&mut *self.tx).await.map_err(storage)?.into_iter().map(run_row).collect()
    }
    async fn work_page(
        &mut self,
        f: &co_partner_contracts::v1::WorkItemList,
        phase: Option<&str>,
        state: Option<&str>,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<WorkRow>> {
        sqlx::query("SELECT w.* FROM work_items w JOIN requirement_runs r ON r.project_id=w.project_id AND r.id=w.run_id WHERE w.project_id=? AND (? IS NULL OR w.run_id=?) AND (? IS NULL OR r.requirement_id=?) AND (? IS NULL OR w.phase=?) AND (? IS NULL OR w.state=?) AND (w.created_at_ms,w.id)>(?,?) ORDER BY w.created_at_ms,w.id LIMIT ?").bind(&f.project_id).bind(&f.run_id).bind(&f.run_id).bind(&f.requirement_id).bind(&f.requirement_id).bind(phase).bind(phase).bind(state).bind(state).bind(after.time).bind(&after.id).bind(limit).fetch_all(&mut *self.tx).await.map_err(storage)?.into_iter().map(work_record).collect()
    }
    async fn latest_execution(
        &mut self,
        project: &str,
        item: &str,
    ) -> ControlResult<Option<ExecutionRow>> {
        sqlx::query("SELECT * FROM executions WHERE project_id=? AND work_item_id=? ORDER BY leased_at_ms DESC,fence DESC LIMIT 1").bind(project).bind(item).fetch_optional(&mut *self.tx).await.map_err(storage)?.map(execution_record).transpose()
    }
    async fn execution_evidence_summary(
        &mut self,
        project: &str,
        id: &str,
    ) -> ControlResult<Vec<(String, i64)>> {
        sqlx::query_as("SELECT verification,COUNT(*) FROM evidence WHERE project_id=? AND execution_id=? GROUP BY verification").bind(project).bind(id).fetch_all(&mut *self.tx).await.map_err(storage)
    }
    async fn reviews_page(
        &mut self,
        f: &co_partner_contracts::v1::ReviewList,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<ReviewRow>> {
        sqlx::query("SELECT * FROM reviews WHERE project_id=? AND (? IS NULL OR work_item_id=?) AND (? IS NULL OR target_sha=?) AND (created_at_ms,id)>(?,?) ORDER BY created_at_ms,id LIMIT ?").bind(&f.project_id).bind(&f.work_item_id).bind(&f.work_item_id).bind(&f.target_sha).bind(&f.target_sha).bind(after.time).bind(&after.id).bind(limit).fetch_all(&mut *self.tx).await.map_err(storage)?.into_iter().map(|row|record!(row,ReviewRow,id,project_id,work_item_id,execution_id,candidate_epoch,target_sha,reviewer_id,verdict,summary,criterion_results_json,created_at_ms)).collect()
    }
    async fn review_finding_ids(
        &mut self,
        project: &str,
        review: &str,
        relation: &str,
    ) -> ControlResult<Vec<String>> {
        sqlx::query_scalar("SELECT finding_id FROM review_finding_links WHERE project_id=? AND review_id=? AND relation=? ORDER BY finding_id").bind(project).bind(review).bind(relation).fetch_all(&mut *self.tx).await.map_err(storage)
    }
    async fn findings_page(
        &mut self,
        f: &co_partner_contracts::v1::FindingList,
        state: Option<&str>,
        severity: Option<&str>,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<FindingRow>> {
        sqlx::query("SELECT f.*,r.candidate_epoch AS origin_epoch FROM findings f JOIN reviews r ON r.project_id=f.project_id AND r.id=f.origin_review_id WHERE f.project_id=? AND (? IS NULL OR f.work_item_id=?) AND (? IS NULL OR f.status=?) AND (? IS NULL OR f.severity=?) AND (f.created_at_ms,f.id)>(?,?) ORDER BY f.created_at_ms,f.id LIMIT ?").bind(&f.project_id).bind(&f.work_item_id).bind(&f.work_item_id).bind(state).bind(state).bind(severity).bind(severity).bind(after.time).bind(&after.id).bind(limit).fetch_all(&mut *self.tx).await.map_err(storage)?.into_iter().map(finding_record).collect()
    }
    async fn audit_page(
        &mut self,
        f: &co_partner_contracts::v1::AuditList,
        after: i64,
        limit: i64,
    ) -> ControlResult<Vec<AuditRow>> {
        sqlx::query("SELECT seq,project_id,aggregate_type,aggregate_id,event_type,actor_id,request_id,occurred_at_ms,payload_json FROM audit_events WHERE project_id=? AND (? IS NULL OR aggregate_type=?) AND (? IS NULL OR aggregate_id=?) AND seq>? ORDER BY seq LIMIT ?").bind(&f.project_id).bind(&f.aggregate_type).bind(&f.aggregate_type).bind(&f.aggregate_id).bind(&f.aggregate_id).bind(after).bind(limit).fetch_all(&mut *self.tx).await.map_err(storage)?.into_iter().map(|row|record!(row,AuditRow,seq,project_id,aggregate_type,aggregate_id,event_type,actor_id,request_id,occurred_at_ms,payload_json)).collect()
    }
    async fn insert_decision(&mut self, d: &DecisionRow) -> ControlResult<()> {
        sqlx::query("INSERT INTO decisions(id,project_id,run_id,work_item_id,execution_id,question,options_json,allow_free_text,state,response_json,requested_by,resolved_by,revision,created_at_ms,resolved_at_ms) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)").bind(&d.id).bind(&d.project_id).bind(&d.run_id).bind(&d.work_item_id).bind(&d.execution_id).bind(&d.question).bind(&d.options_json).bind(d.allow_free_text).bind(&d.state).bind(&d.response_json).bind(&d.requested_by).bind(&d.resolved_by).bind(d.revision).bind(d.created_at_ms).bind(d.resolved_at_ms).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn decision(&mut self, project: &str, id: &str) -> ControlResult<Option<DecisionRow>> {
        sqlx::query("SELECT * FROM decisions WHERE project_id=? AND id=?")
            .bind(project)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(storage)?
            .map(decision_record)
            .transpose()
    }
    async fn resolve_decision(&mut self, d: &DecisionRow, expected: i64) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE decisions SET state='RESOLVED',response_json=?,resolved_by=?,revision=?,resolved_at_ms=? WHERE project_id=? AND id=? AND revision=? AND state='OPEN'").bind(&d.response_json).bind(&d.resolved_by).bind(d.revision).bind(d.resolved_at_ms).bind(&d.project_id).bind(&d.id).bind(expected).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn resolved_decisions(
        &mut self,
        project: &str,
        item: &str,
    ) -> ControlResult<Vec<DecisionRow>> {
        sqlx::query("SELECT * FROM decisions WHERE project_id=? AND work_item_id=? AND state='RESOLVED' ORDER BY created_at_ms,id").bind(project).bind(item).fetch_all(&mut *self.tx).await.map_err(storage)?.into_iter().map(decision_record).collect()
    }
    async fn decisions_page(
        &mut self,
        f: &co_partner_contracts::v1::DecisionList,
        state: Option<&str>,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<DecisionRow>> {
        sqlx::query("SELECT * FROM decisions WHERE project_id=? AND (? IS NULL OR run_id=?) AND (? IS NULL OR work_item_id=?) AND (? IS NULL OR state=?) AND (created_at_ms,id)>(?,?) ORDER BY created_at_ms,id LIMIT ?").bind(&f.project_id).bind(&f.run_id).bind(&f.run_id).bind(&f.work_item_id).bind(&f.work_item_id).bind(state).bind(state).bind(after.time).bind(&after.id).bind(limit).fetch_all(&mut *self.tx).await.map_err(storage)?.into_iter().map(decision_record).collect()
    }
    async fn mark_execution_reconciled(
        &mut self,
        project: &str,
        id: &str,
        outcome: &str,
        actor: &str,
        now: i64,
    ) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE executions SET reconciliation_state='RESOLVED',reconciliation_outcome=?,reconciled_by=?,reconciled_at_ms=? WHERE project_id=? AND id=? AND reconciliation_state='PENDING' AND state NOT IN ('LEASED','RUNNING') AND ended_at_ms IS NOT NULL").bind(outcome).bind(actor).bind(now).bind(project).bind(id).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn run_items(&mut self, project: &str, run: &str) -> ControlResult<Vec<WorkRow>> {
        sqlx::query("SELECT * FROM work_items WHERE project_id=? AND run_id=? ORDER BY id")
            .bind(project)
            .bind(run)
            .fetch_all(&mut *self.tx)
            .await
            .map_err(storage)?
            .into_iter()
            .map(work_record)
            .collect()
    }
    async fn set_run_control(
        &mut self,
        r: &RunRow,
        expected: i64,
        now: i64,
    ) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE requirement_runs SET state=?,revision=?,updated_at_ms=?,ended_at_ms=? WHERE project_id=? AND id=? AND revision=?").bind(&r.state).bind(r.revision).bind(now).bind(r.ended_at_ms).bind(&r.project_id).bind(&r.id).bind(expected).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn set_work_control(
        &mut self,
        r: &WorkRow,
        expected: i64,
        now: i64,
        ended: Option<i64>,
    ) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE work_items SET state=?,phase=?,block_reason=?,paused_from=?,fence_seq=?,revision=?,available_at_ms=?,updated_at_ms=?,ended_at_ms=? WHERE project_id=? AND id=? AND revision=?").bind(&r.state).bind(&r.phase).bind(&r.block_reason).bind(&r.paused_from).bind(r.fence_seq).bind(r.revision).bind(r.available_at_ms).bind(now).bind(ended).bind(&r.project_id).bind(&r.id).bind(expected).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn pending_run_reconciliation(
        &mut self,
        project: &str,
        run: &str,
    ) -> ControlResult<Vec<String>> {
        sqlx::query_scalar("SELECT e.id FROM executions e JOIN work_items w ON w.project_id=e.project_id AND w.id=e.work_item_id WHERE e.project_id=? AND w.run_id=? AND (e.reconciliation_state='PENDING' OR EXISTS(SELECT 1 FROM external_operations x WHERE x.project_id=e.project_id AND x.execution_id=e.id AND x.state IN ('INTENDED','SENT','UNKNOWN'))) UNION SELECT d.id FROM deliveries d WHERE d.project_id=? AND d.run_id=? AND (d.state IN ('IN_FLIGHT','UNKNOWN') OR EXISTS(SELECT 1 FROM external_operations x WHERE x.project_id=d.project_id AND x.delivery_id=d.id AND x.state IN ('INTENDED','SENT','UNKNOWN'))) ORDER BY 1").bind(project).bind(run).bind(project).bind(run).fetch_all(&mut *self.tx).await.map_err(storage)
    }
    async fn pending_item_reconciliation(
        &mut self,
        project: &str,
        item: &str,
    ) -> ControlResult<Vec<String>> {
        sqlx::query_scalar("SELECT e.id FROM executions e WHERE e.project_id=? AND e.work_item_id=? AND (e.reconciliation_state='PENDING' OR EXISTS(SELECT 1 FROM external_operations x WHERE x.project_id=e.project_id AND x.execution_id=e.id AND x.state IN ('INTENDED','SENT','UNKNOWN'))) ORDER BY e.id").bind(project).bind(item).fetch_all(&mut *self.tx).await.map_err(storage)
    }
    async fn count_open_item_decisions(&mut self, project: &str, item: &str) -> ControlResult<i64> {
        sqlx::query_scalar(
            "SELECT COUNT(*) FROM decisions WHERE project_id=? AND work_item_id=? AND state='OPEN'",
        )
        .bind(project)
        .bind(item)
        .fetch_one(&mut *self.tx)
        .await
        .map_err(storage)
    }
    async fn cancel_item_decisions(
        &mut self,
        project: &str,
        item: &str,
        now: i64,
    ) -> ControlResult<()> {
        sqlx::query("UPDATE decisions SET state='CANCELLED',revision=revision+1,resolved_at_ms=? WHERE project_id=? AND work_item_id=? AND state='OPEN'").bind(now).bind(project).bind(item).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn cursor_key(&mut self) -> ControlResult<Vec<u8>> {
        sqlx::query_scalar("SELECT signing_key FROM cursor_signing WHERE singleton=1")
            .fetch_one(&mut *self.tx)
            .await
            .map_err(storage)
    }
    async fn projects_page(
        &mut self,
        actor: &str,
        enabled: Option<bool>,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<ProjectRow>> {
        sqlx::query("SELECT p.* FROM projects p WHERE EXISTS(SELECT 1 FROM project_members m WHERE m.project_id=p.id AND m.principal_id=? AND m.revoked_at_ms IS NULL) AND (? IS NULL OR p.enabled=?) AND (p.created_at_ms,p.id)>(?,?) ORDER BY p.created_at_ms,p.id LIMIT ?").bind(actor).bind(enabled).bind(enabled).bind(after.time).bind(&after.id).bind(limit).fetch_all(&mut *self.tx).await.map_err(storage)?.into_iter().map(project_row).collect()
    }
    async fn deliveries_page(
        &mut self,
        project: &str,
        run: &str,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<DeliveryRow>> {
        sqlx::query("SELECT * FROM deliveries WHERE project_id=? AND run_id=? AND (created_at_ms,id)>(?,?) ORDER BY created_at_ms,id LIMIT ?").bind(project).bind(run).bind(after.time).bind(&after.id).bind(limit).fetch_all(&mut *self.tx).await.map_err(storage)?.into_iter().map(delivery_record).collect()
    }
    async fn evidence_page(
        &mut self,
        f: &co_partner_contracts::v1::EvidenceList,
        kind: Option<&str>,
        verification: Option<&str>,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<EvidenceRow>> {
        sqlx::query("SELECT * FROM evidence WHERE project_id=? AND (? IS NULL OR work_item_id=?) AND (? IS NULL OR execution_id=?) AND (? IS NULL OR candidate_sha=?) AND (? IS NULL OR kind=?) AND (? IS NULL OR verification=?) AND (created_at_ms,id)>(?,?) ORDER BY created_at_ms,id LIMIT ?").bind(&f.project_id).bind(&f.work_item_id).bind(&f.work_item_id).bind(&f.execution_id).bind(&f.execution_id).bind(&f.candidate_sha).bind(&f.candidate_sha).bind(kind).bind(kind).bind(verification).bind(verification).bind(after.time).bind(&after.id).bind(limit).fetch_all(&mut *self.tx).await.map_err(storage)?.into_iter().map(evidence_record).collect()
    }
    async fn executions_page(
        &mut self,
        f: &co_partner_contracts::v1::ExecutionList,
        state: Option<&str>,
        phase: Option<&str>,
        after: &PagePosition,
        limit: i64,
    ) -> ControlResult<Vec<ExecutionRow>> {
        sqlx::query("SELECT e.* FROM executions e JOIN work_items w ON w.project_id=e.project_id AND w.id=e.work_item_id WHERE e.project_id=? AND (? IS NULL OR e.work_item_id=?) AND (? IS NULL OR w.run_id=?) AND (? IS NULL OR e.state=?) AND (? IS NULL OR e.phase=?) AND (e.leased_at_ms,e.id)>(?,?) ORDER BY e.leased_at_ms,e.id LIMIT ?").bind(&f.project_id).bind(&f.work_item_id).bind(&f.work_item_id).bind(&f.run_id).bind(&f.run_id).bind(state).bind(state).bind(phase).bind(phase).bind(after.time).bind(&after.id).bind(limit).fetch_all(&mut *self.tx).await.map_err(storage)?.into_iter().map(execution_record).collect()
    }
    async fn principal(&mut self, id: &str) -> ControlResult<Option<Principal>> {
        sqlx::query("SELECT id,kind,display_name,enabled FROM principals WHERE id=?")
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(storage)?
            .map(principal_row)
            .transpose()
    }
    async fn roles(&mut self, project: &str, principal: &str) -> ControlResult<Vec<String>> {
        sqlx::query_scalar("SELECT role FROM project_members WHERE project_id=? AND principal_id=? AND revoked_at_ms IS NULL ORDER BY role")
            .bind(project).bind(principal).fetch_all(&mut *self.tx).await.map_err(storage)
    }
    async fn executor_profile(
        &mut self,
        principal: &str,
    ) -> ControlResult<Option<ExecutorProfileRow>> {
        sqlx::query("SELECT * FROM executor_profiles WHERE principal_id=?")
            .bind(principal)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(storage)?
            .map(|row| {
                record!(
                    row,
                    ExecutorProfileRow,
                    principal_id,
                    engine,
                    model_label,
                    capabilities_json,
                    enabled,
                    revision,
                    updated_at_ms
                )
            })
            .transpose()
    }
    async fn insert_executor_profile(&mut self, r: &ExecutorProfileRow) -> ControlResult<()> {
        sqlx::query("INSERT INTO executor_profiles(principal_id,engine,model_label,capabilities_json,enabled,revision,updated_at_ms) VALUES (?,?,?,?,?,?,?)").bind(&r.principal_id).bind(&r.engine).bind(&r.model_label).bind(&r.capabilities_json).bind(r.enabled).bind(r.revision).bind(r.updated_at_ms).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn replace_executor_profile(
        &mut self,
        r: &ExecutorProfileRow,
        expected: i64,
    ) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE executor_profiles SET engine=?,model_label=?,capabilities_json=?,enabled=?,revision=?,updated_at_ms=? WHERE principal_id=? AND revision=?").bind(&r.engine).bind(&r.model_label).bind(&r.capabilities_json).bind(r.enabled).bind(r.revision).bind(r.updated_at_ms).bind(&r.principal_id).bind(expected).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn web_native_initialized(&mut self) -> ControlResult<bool> {
        sqlx::query_scalar("SELECT consumed_sec IS NOT NULL FROM oauth_web_setup WHERE singleton=1")
            .fetch_one(&mut *self.tx)
            .await
            .map_err(storage)
    }
    async fn native_login_active(&mut self, principal: &str) -> ControlResult<bool> {
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM principals p JOIN oauth_accounts a ON a.principal_id=p.id WHERE p.id=? AND p.enabled=1 AND p.kind='HUMAN' AND a.enabled=1 AND a.restore_locked=0)").bind(principal).fetch_one(&mut *self.tx).await.map_err(storage)
    }
    async fn count_enabled_native_owners(&mut self, project: &str) -> ControlResult<i64> {
        sqlx::query_scalar("SELECT COUNT(*) FROM project_members m JOIN principals p ON m.principal_id=p.id JOIN oauth_accounts a ON a.principal_id=p.id WHERE m.project_id=? AND m.role='OWNER' AND m.revoked_at_ms IS NULL AND p.enabled=1 AND p.kind='HUMAN' AND a.enabled=1 AND a.restore_locked=0").bind(project).fetch_one(&mut *self.tx).await.map_err(storage)
    }
    async fn count_enabled_owners(&mut self, project: &str) -> ControlResult<i64> {
        sqlx::query_scalar("SELECT COUNT(*) FROM project_members m JOIN principals p ON m.principal_id=p.id WHERE m.project_id=? AND m.role='OWNER' AND m.revoked_at_ms IS NULL AND p.enabled=1 AND p.kind='HUMAN'").bind(project).fetch_one(&mut *self.tx).await.map_err(storage)
    }
    async fn set_member_roles(
        &mut self,
        project: &str,
        principal: &str,
        removed: &[String],
        added: &[String],
        now: i64,
    ) -> ControlResult<()> {
        for role in removed {
            sqlx::query("UPDATE project_members SET revoked_at_ms=? WHERE project_id=? AND principal_id=? AND role=? AND revoked_at_ms IS NULL").bind(now).bind(project).bind(principal).bind(role).execute(&mut *self.tx).await.map_err(storage)?;
        }
        for role in added {
            sqlx::query("INSERT INTO project_members(project_id,principal_id,role,created_at_ms) VALUES (?,?,?,?) ON CONFLICT(project_id,principal_id,role) DO UPDATE SET revoked_at_ms=NULL").bind(project).bind(principal).bind(role).bind(now).execute(&mut *self.tx).await.map_err(storage)?;
        }
        Ok(())
    }
    async fn live_executions(
        &mut self,
        principal: Option<&str>,
        project: Option<&str>,
    ) -> ControlResult<Vec<LiveExecutionRow>> {
        sqlx::query("SELECT id,project_id,work_item_id,phase FROM executions WHERE (? IS NULL OR principal_id=?) AND (? IS NULL OR project_id=?) AND state IN ('LEASED','RUNNING')").bind(principal).bind(principal).bind(project).bind(project).fetch_all(&mut *self.tx).await.map_err(storage)?.into_iter().map(|row|record!(row,LiveExecutionRow,id,project_id,work_item_id,phase)).collect()
    }
    async fn mark_execution_revoked(
        &mut self,
        project: &str,
        execution: &str,
        now: i64,
    ) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE executions SET state='REVOKED',ended_at_ms=?,reconciliation_state='PENDING',outcome_code='AUTHORIZATION_REVOKED' WHERE project_id=? AND id=? AND state IN ('LEASED','RUNNING')").bind(now).bind(project).bind(execution).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn mark_item_reconciliation_blocked(
        &mut self,
        project: &str,
        item: &str,
        now: i64,
    ) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE work_items SET state='BLOCKED',block_reason='RECONCILIATION_REQUIRED',paused_from=NULL,fence_seq=fence_seq+1,revision=revision+1,updated_at_ms=? WHERE project_id=? AND id=? AND state='RUNNING'").bind(now).bind(project).bind(item).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn project(&mut self, id: &str) -> ControlResult<Option<ProjectRow>> {
        sqlx::query("SELECT * FROM projects WHERE id=?")
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(storage)?
            .map(project_row)
            .transpose()
    }
    async fn policy(&mut self, project: &str, version: i64) -> ControlResult<Option<PolicyRow>> {
        sqlx::query("SELECT * FROM project_policies WHERE project_id=? AND version=?")
            .bind(project)
            .bind(version)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(storage)?
            .map(policy_row)
            .transpose()
    }
    async fn replace_project_state(
        &mut self,
        r: &ProjectRow,
        expected_revision: i64,
    ) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE projects SET enabled=?,policy_version=?,revision=?,updated_at_ms=? WHERE id=? AND revision=?")
            .bind(r.enabled).bind(r.policy_version).bind(r.revision).bind(r.updated_at_ms).bind(&r.id).bind(expected_revision)
            .execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn insert_project(&mut self, r: &ProjectRow) -> ControlResult<()> {
        sqlx::query("INSERT INTO projects(id,slug,name,repository_url,target_ref,enabled,policy_version,revision,created_at_ms,updated_at_ms) VALUES (?,?,?,?,?,?,?,?,?,?)")
            .bind(&r.id).bind(&r.slug).bind(&r.name).bind(&r.repository_url).bind(&r.target_ref).bind(r.enabled)
            .bind(r.policy_version).bind(r.revision).bind(r.created_at_ms).bind(r.updated_at_ms)
            .execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn insert_policy(&mut self, r: &PolicyRow) -> ControlResult<()> {
        sqlx::query("INSERT INTO project_policies(project_id,version,policy_json,digest,created_by,created_at_ms) VALUES (?,?,?,?,?,?)")
            .bind(&r.project_id).bind(r.version).bind(&r.policy_json).bind(&r.digest).bind(&r.created_by).bind(r.created_at_ms)
            .execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn insert_owner(
        &mut self,
        project: &str,
        principal: &str,
        time_ms: i64,
    ) -> ControlResult<()> {
        sqlx::query("INSERT INTO project_members(project_id,principal_id,role,created_at_ms) VALUES (?,?,'OWNER',?)")
            .bind(project).bind(principal).bind(time_ms).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn requirement(
        &mut self,
        project: &str,
        id: &str,
    ) -> ControlResult<Option<RequirementRow>> {
        sqlx::query(&format!("SELECT {REQUIREMENT_COLUMNS},{REQUIREMENT_UPDATED} AS updated_at_ms FROM requirements r WHERE r.project_id=? AND r.id=?"))
            .bind(project)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(storage)?
            .map(requirement_row)
            .transpose()
    }
    async fn version(
        &mut self,
        project: &str,
        id: &str,
        version: i64,
    ) -> ControlResult<Option<VersionRow>> {
        sqlx::query("SELECT * FROM requirement_versions WHERE project_id=? AND requirement_id=? AND version=?")
            .bind(project).bind(id).bind(version)
            .fetch_optional(&mut *self.tx).await.map_err(storage)?.map(version_row).transpose()
    }
    async fn latest_run(
        &mut self,
        project: &str,
        requirement: &str,
        version: Option<i64>,
    ) -> ControlResult<Option<RunRow>> {
        let query = format!("{RUN_SELECT} WHERE r.project_id=? AND r.requirement_id=? AND (? IS NULL OR r.requirement_version=?) ORDER BY r.run_no DESC LIMIT 1");
        sqlx::query(&query)
            .bind(project)
            .bind(requirement)
            .bind(version)
            .bind(version)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(storage)?
            .map(run_row)
            .transpose()
    }
    async fn run(
        &mut self,
        project: &str,
        requirement: &str,
        id: &str,
    ) -> ControlResult<Option<RunRow>> {
        let query = format!("{RUN_SELECT} WHERE r.project_id=? AND r.requirement_id=? AND r.id=?");
        sqlx::query(&query)
            .bind(project)
            .bind(requirement)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(storage)?
            .map(run_row)
            .transpose()
    }
    async fn invalidate_manual_authorizations(
        &mut self,
        project: Option<&str>,
        principal: Option<&str>,
        now: i64,
    ) -> ControlResult<Vec<(String, String)>> {
        sqlx::query_as("UPDATE deliveries SET state=CASE WHEN mode='MANUAL_ACCEPT' THEN 'CANCELLED' ELSE 'UNKNOWN' END,revision=revision+1,updated_at_ms=?,ended_at_ms=CASE WHEN mode='MANUAL_ACCEPT' THEN ? ELSE NULL END WHERE state='AUTHORIZED' AND (? IS NULL OR project_id=?) AND (? IS NULL OR authorized_by=? OR EXISTS(SELECT 1 FROM reviews r WHERE r.project_id=deliveries.project_id AND r.work_item_id=deliveries.work_item_id AND r.candidate_epoch=deliveries.candidate_epoch AND r.reviewer_id=?) OR EXISTS(SELECT 1 FROM evidence e WHERE e.project_id=deliveries.project_id AND e.work_item_id=deliveries.work_item_id AND e.candidate_epoch=deliveries.candidate_epoch AND e.candidate_sha=deliveries.candidate_sha AND e.verified_by=?)) RETURNING project_id,id").bind(now).bind(now).bind(project).bind(project).bind(principal).bind(principal).bind(principal).bind(principal).fetch_all(&mut *self.tx).await.map_err(storage)
    }
    async fn reopen_approved_review(
        &mut self,
        project: &str,
        item: &str,
        revision: i64,
        now: i64,
    ) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE work_items SET phase='REVIEW',state='QUEUED',block_reason='EVIDENCE_REFRESH_REQUIRED',revision=revision+1,available_at_ms=?,updated_at_ms=? WHERE project_id=? AND id=? AND revision=? AND phase='DELIVER' AND state='APPROVED'").bind(now).bind(now).bind(project).bind(item).bind(revision).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn delivery(&mut self, project: &str, id: &str) -> ControlResult<Option<DeliveryRow>> {
        sqlx::query("SELECT * FROM deliveries WHERE project_id=? AND id=?")
            .bind(project)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(storage)?
            .map(delivery_record)
            .transpose()
    }
    async fn open_delivery(
        &mut self,
        project: &str,
        run: &str,
    ) -> ControlResult<Option<DeliveryRow>> {
        sqlx::query("SELECT * FROM deliveries WHERE project_id=? AND run_id=? AND state IN ('AUTHORIZED','IN_FLIGHT','UNKNOWN')").bind(project).bind(run).fetch_optional(&mut *self.tx).await.map_err(storage)?.map(delivery_record).transpose()
    }
    async fn insert_delivery(&mut self, r: &DeliveryRow) -> ControlResult<()> {
        sqlx::query("INSERT INTO deliveries(id,project_id,run_id,work_item_id,candidate_epoch,candidate_sha,target_ref,expected_target_sha,mode,state,authorized_by,confirmed_by,external_ref,observed_sha,reason,revision,created_at_ms,updated_at_ms,ended_at_ms) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)")
        .bind(&r.id).bind(&r.project_id).bind(&r.run_id).bind(&r.work_item_id).bind(r.candidate_epoch).bind(&r.candidate_sha).bind(&r.target_ref).bind(&r.expected_target_sha).bind(&r.mode).bind(&r.state).bind(&r.authorized_by).bind(&r.confirmed_by).bind(&r.external_ref).bind(&r.observed_sha).bind(&r.reason).bind(r.revision).bind(r.created_at_ms).bind(r.updated_at_ms).bind(r.ended_at_ms).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn settle_delivery(&mut self, r: &DeliveryRow, expected: i64) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE deliveries SET state=?,confirmed_by=?,external_ref=?,observed_sha=?,reason=?,revision=?,updated_at_ms=?,ended_at_ms=? WHERE project_id=? AND id=? AND revision=? AND state IN ('AUTHORIZED','UNKNOWN','IN_FLIGHT')").bind(&r.state).bind(&r.confirmed_by).bind(&r.external_ref).bind(&r.observed_sha).bind(&r.reason).bind(r.revision).bind(r.updated_at_ms).bind(r.ended_at_ms).bind(&r.project_id).bind(&r.id).bind(expected).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn reauthorize_delivery(
        &mut self,
        r: &DeliveryRow,
        expected: i64,
    ) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE deliveries SET state='AUTHORIZED',authorized_by=?,reason=?,revision=?,updated_at_ms=? WHERE project_id=? AND id=? AND revision=? AND state='UNKNOWN' AND mode<>'MANUAL_ACCEPT' AND observed_sha IS NOT NULL AND external_ref IS NOT NULL").bind(&r.authorized_by).bind(&r.reason).bind(r.revision).bind(r.updated_at_ms).bind(&r.project_id).bind(&r.id).bind(expected).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn insert_delivery_operation(
        &mut self,
        row: &DeliveryRow,
        digest: &str,
        summary: &str,
    ) -> ControlResult<()> {
        sqlx::query("INSERT INTO external_operations(id,project_id,delivery_id,operation_kind,operation_key,input_digest,state,outcome_summary,created_by,created_at_ms,updated_at_ms) VALUES(?,?,?,?,?,?,'INTENDED',?,?,?,?)")
        .bind(&row.id).bind(&row.project_id).bind(&row.id).bind(&row.mode).bind(&row.id).bind(digest).bind(summary).bind(&row.authorized_by).bind(row.created_at_ms).bind(row.created_at_ms).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn delivery_operation(
        &mut self,
        project: &str,
        delivery: &str,
    ) -> ControlResult<Option<(String, String, Option<String>)>> {
        sqlx::query_as("SELECT state,outcome_summary,provider_ref FROM external_operations WHERE project_id=? AND delivery_id=? AND id=delivery_id").bind(project).bind(delivery).fetch_optional(&mut *self.tx).await.map_err(storage)
    }
    async fn record_delivery_operation(
        &mut self,
        row: &DeliveryRow,
        state: &str,
        provider_ref: Option<&str>,
        summary: &str,
    ) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE external_operations SET state=?,provider_ref=?,outcome_summary=?,updated_at_ms=? WHERE project_id=? AND id=? AND delivery_id=? AND (provider_ref IS NULL OR provider_ref IS ?)").bind(state).bind(provider_ref).bind(summary).bind(row.updated_at_ms).bind(&row.project_id).bind(&row.id).bind(&row.id).bind(provider_ref).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn link_delivery_evidence(&mut self, r: &DeliveryRow, id: &str) -> ControlResult<()> {
        sqlx::query("INSERT INTO delivery_evidence(project_id,work_item_id,delivery_id,evidence_id) VALUES(?,?,?,?)").bind(&r.project_id).bind(&r.work_item_id).bind(&r.id).bind(id).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn count_unfinished_dependencies(
        &mut self,
        project: &str,
        run: &str,
        anchor: &str,
    ) -> ControlResult<i64> {
        sqlx::query_scalar("SELECT COUNT(*) FROM work_items WHERE project_id=? AND run_id=? AND id<>? AND state<>'DONE'").bind(project).bind(run).bind(anchor).fetch_one(&mut *self.tx).await.map_err(storage)
    }
    async fn finish_delivery_run(
        &mut self,
        run: &RunRow,
        item: &WorkRow,
        now: i64,
    ) -> ControlResult<bool> {
        let updated=sqlx::query("UPDATE work_items SET state='DONE',revision=revision+1,ended_at_ms=?,updated_at_ms=? WHERE project_id=? AND id=? AND revision=? AND phase='DELIVER' AND state='APPROVED'").bind(now).bind(now).bind(&item.project_id).bind(&item.id).bind(item.revision).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1;
        if !updated {
            return Ok(false);
        }
        Ok(sqlx::query("UPDATE requirement_runs SET state='DONE',revision=revision+1,ended_at_ms=?,updated_at_ms=? WHERE project_id=? AND id=? AND revision=? AND state='ACTIVE'").bind(now).bind(now).bind(&run.project_id).bind(&run.id).bind(run.revision).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn claim_candidates(
        &mut self,
        project: &str,
        item: Option<&str>,
        phase: Option<&str>,
        now: i64,
        after: Option<&ClaimPosition>,
    ) -> ControlResult<Vec<WorkRow>> {
        sqlx::query("SELECT w.* FROM work_items w JOIN requirement_runs r ON r.project_id=w.project_id AND r.id=w.run_id WHERE w.project_id=? AND (? IS NULL OR w.id=?) AND (? IS NULL OR w.phase=?) AND w.state IN ('QUEUED','RETRY_WAIT') AND w.available_at_ms<=? AND r.state='ACTIVE' AND (? IS NULL OR (-w.priority,w.available_at_ms,w.created_at_ms,w.id) > (?,?,?,?)) AND NOT EXISTS(SELECT 1 FROM work_item_dependencies d JOIN work_items p ON p.project_id=d.project_id AND p.run_id=d.run_id AND p.id=d.depends_on_id WHERE d.project_id=w.project_id AND d.run_id=w.run_id AND d.work_item_id=w.id AND p.state<>'DONE') AND NOT EXISTS(SELECT 1 FROM executions e WHERE e.project_id=w.project_id AND e.work_item_id=w.id AND (e.state IN ('LEASED','RUNNING') OR e.reconciliation_state='PENDING')) ORDER BY w.priority DESC,w.available_at_ms,w.created_at_ms,w.id LIMIT 100")
            .bind(project).bind(item).bind(item).bind(phase).bind(phase).bind(now).bind(after.map(|a|a.id.as_str())).bind(after.map(|a|-a.priority)).bind(after.map(|a|a.available_at_ms)).bind(after.map(|a|a.created_at_ms)).bind(after.map(|a|a.id.as_str())).fetch_all(&mut *self.tx).await.map_err(storage)?.into_iter().map(work_record).collect()
    }
    async fn work_row(&mut self, project: &str, item: &str) -> ControlResult<Option<WorkRow>> {
        sqlx::query("SELECT * FROM work_items WHERE project_id=? AND id=?")
            .bind(project)
            .bind(item)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(storage)?
            .map(work_record)
            .transpose()
    }
    async fn run_by_id(&mut self, project: &str, run: &str) -> ControlResult<Option<RunRow>> {
        sqlx::query(&format!("{RUN_SELECT} WHERE r.project_id=? AND r.id=?"))
            .bind(project)
            .bind(run)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(storage)?
            .map(run_row)
            .transpose()
    }
    async fn dependency_outputs(
        &mut self,
        project: &str,
        run: &str,
        item: &str,
    ) -> ControlResult<Vec<(String, Option<String>, String)>> {
        sqlx::query_as("SELECT p.id,p.candidate_sha,p.state FROM work_item_dependencies d JOIN work_items p ON p.project_id=d.project_id AND p.run_id=d.run_id AND p.id=d.depends_on_id WHERE d.project_id=? AND d.run_id=? AND d.work_item_id=? ORDER BY p.id").bind(project).bind(run).bind(item).fetch_all(&mut *self.tx).await.map_err(storage)
    }
    async fn attempt_facts(
        &mut self,
        project: &str,
        item: &str,
    ) -> ControlResult<Vec<(String, String, i64)>> {
        sqlx::query_as("SELECT phase,state,COUNT(*) FROM executions WHERE project_id=? AND work_item_id=? GROUP BY phase,state").bind(project).bind(item).fetch_all(&mut *self.tx).await.map_err(storage)
    }
    async fn live_count(&mut self, project: &str) -> ControlResult<i64> {
        sqlx::query_scalar(
            "SELECT COUNT(*) FROM executions WHERE project_id=? AND state IN ('LEASED','RUNNING')",
        )
        .bind(project)
        .fetch_one(&mut *self.tx)
        .await
        .map_err(storage)
    }
    async fn resource_occupied(&mut self, key: &str) -> ControlResult<bool> {
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM resource_reservations WHERE resource_key=? AND released_at_ms IS NULL)").bind(key).fetch_one(&mut *self.tx).await.map_err(storage)
    }
    async fn observe_provider_head(&mut self, r: &ProviderHeadRow) -> ControlResult<bool> {
        Ok(sqlx::query("INSERT INTO evidence_provider_heads(project_id,work_item_id,candidate_epoch,candidate_sha,kind,source,check_key,provider_subject,provider_revision,conclusion,sha256,verified_at_ms) VALUES (?,?,?,?,?,?,?,?,?,?,?,?) ON CONFLICT(project_id,work_item_id,candidate_epoch,candidate_sha,kind,source,check_key,provider_subject) DO UPDATE SET provider_revision=excluded.provider_revision,conclusion=CASE WHEN excluded.provider_revision=evidence_provider_heads.provider_revision THEN 'CONFLICT' ELSE excluded.conclusion END,sha256=excluded.sha256,verified_at_ms=excluded.verified_at_ms WHERE excluded.provider_revision>evidence_provider_heads.provider_revision OR (excluded.provider_revision=evidence_provider_heads.provider_revision AND evidence_provider_heads.conclusion<>'CONFLICT' AND (excluded.conclusion<>evidence_provider_heads.conclusion OR excluded.sha256 IS NOT evidence_provider_heads.sha256))")
        .bind(&r.project_id).bind(&r.work_item_id).bind(r.candidate_epoch).bind(&r.candidate_sha).bind(&r.kind).bind(&r.source).bind(&r.check_key).bind(&r.provider_subject).bind(r.provider_revision).bind(&r.conclusion).bind(&r.sha256).bind(r.verified_at_ms).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn provider_heads(
        &mut self,
        project: &str,
        item: &str,
        epoch: i64,
        sha: &str,
    ) -> ControlResult<Vec<ProviderHeadRow>> {
        sqlx::query("SELECT * FROM evidence_provider_heads WHERE project_id=? AND work_item_id=? AND candidate_epoch=? AND candidate_sha=? ORDER BY provider_subject").bind(project).bind(item).bind(epoch).bind(sha).fetch_all(&mut *self.tx).await.map_err(storage)?.into_iter().map(|row|record!(row,ProviderHeadRow,project_id,work_item_id,candidate_epoch,candidate_sha,kind,source,check_key,provider_subject,provider_revision,conclusion,sha256,verified_at_ms)).collect()
    }
    async fn insert_evidence(&mut self, r: &EvidenceRow) -> ControlResult<()> {
        sqlx::query("INSERT INTO evidence(id,project_id,work_item_id,execution_id,candidate_epoch,candidate_sha,kind,source,check_key,external_ref,uri,sha256,conclusion,metadata_json,verification,source_check_ref,provider_subject,provider_revision,verified_by,verified_at_ms,created_by,created_at_ms) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)")
        .bind(&r.id).bind(&r.project_id).bind(&r.work_item_id).bind(&r.execution_id).bind(r.candidate_epoch).bind(&r.candidate_sha).bind(&r.kind).bind(&r.source).bind(&r.check_key).bind(&r.external_ref).bind(&r.uri).bind(&r.sha256).bind(&r.conclusion).bind(&r.metadata_json).bind(&r.verification).bind(&r.source_check_ref).bind(&r.provider_subject).bind(r.provider_revision).bind(&r.verified_by).bind(r.verified_at_ms).bind(&r.created_by).bind(r.created_at_ms).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn evidence_row(
        &mut self,
        project: &str,
        id: &str,
    ) -> ControlResult<Option<EvidenceRow>> {
        sqlx::query("SELECT * FROM evidence WHERE project_id=? AND id=?")
            .bind(project)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(storage)?
            .map(evidence_record)
            .transpose()
    }
    async fn update_evidence_verification(&mut self, r: &EvidenceRow) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE evidence SET verification=?,source_check_ref=?,provider_subject=?,provider_revision=?,verified_by=?,verified_at_ms=? WHERE project_id=? AND id=? AND verification='REPORTED'").bind(&r.verification).bind(&r.source_check_ref).bind(&r.provider_subject).bind(r.provider_revision).bind(&r.verified_by).bind(r.verified_at_ms).bind(&r.project_id).bind(&r.id).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn candidate_evidence(
        &mut self,
        project: &str,
        item: &str,
        epoch: i64,
        sha: &str,
    ) -> ControlResult<Vec<EvidenceRow>> {
        sqlx::query("SELECT e.* FROM evidence e WHERE project_id=? AND work_item_id=? AND candidate_epoch=? AND candidate_sha=? AND (e.verification<>'VERIFIED' OR EXISTS(SELECT 1 FROM principals vp JOIN project_members vm ON vm.principal_id=vp.id AND vm.project_id=e.project_id AND vm.role='VERIFIER' AND vm.revoked_at_ms IS NULL WHERE vp.id=e.verified_by AND vp.enabled=1)) ORDER BY id").bind(project).bind(item).bind(epoch).bind(sha).fetch_all(&mut *self.tx).await.map_err(storage)?.into_iter().map(evidence_record).collect()
    }
    async fn insert_review(&mut self, r: &ReviewRow) -> ControlResult<()> {
        sqlx::query("INSERT INTO reviews(id,project_id,work_item_id,execution_id,candidate_epoch,target_sha,reviewer_id,verdict,summary,criterion_results_json,created_at_ms) VALUES (?,?,?,?,?,?,?,?,?,?,?)").bind(&r.id).bind(&r.project_id).bind(&r.work_item_id).bind(&r.execution_id).bind(r.candidate_epoch).bind(&r.target_sha).bind(&r.reviewer_id).bind(&r.verdict).bind(&r.summary).bind(&r.criterion_results_json).bind(r.created_at_ms).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn open_findings(&mut self, project: &str, item: &str) -> ControlResult<Vec<FindingRow>> {
        sqlx::query("SELECT f.*,r.candidate_epoch AS origin_epoch FROM findings f JOIN reviews r ON r.project_id=f.project_id AND r.id=f.origin_review_id WHERE f.project_id=? AND f.work_item_id=? AND f.status='OPEN' ORDER BY f.id").bind(project).bind(item).fetch_all(&mut *self.tx).await.map_err(storage)?.into_iter().map(finding_record).collect()
    }
    async fn insert_finding(&mut self, r: &FindingRow) -> ControlResult<()> {
        sqlx::query("INSERT INTO findings(id,project_id,work_item_id,origin_review_id,severity,fingerprint,location,description,reproduction,status,resolution_review_id,resolution_sha,created_at_ms,resolved_at_ms) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?)").bind(&r.id).bind(&r.project_id).bind(&r.work_item_id).bind(&r.origin_review_id).bind(&r.severity).bind(&r.fingerprint).bind(&r.location).bind(&r.description).bind(&r.reproduction).bind(&r.status).bind(&r.resolution_review_id).bind(&r.resolution_sha).bind(r.created_at_ms).bind(r.resolved_at_ms).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn update_finding_severity(
        &mut self,
        project: &str,
        id: &str,
        severity: &str,
    ) -> ControlResult<()> {
        sqlx::query("UPDATE findings SET severity=? WHERE project_id=? AND id=? AND status='OPEN'")
            .bind(severity)
            .bind(project)
            .bind(id)
            .execute(&mut *self.tx)
            .await
            .map_err(storage)?;
        Ok(())
    }
    async fn resolve_finding(&mut self, r: &FindingRow) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE findings SET status=?,resolution_review_id=?,resolution_sha=?,resolved_at_ms=? WHERE project_id=? AND id=? AND status='OPEN'").bind(&r.status).bind(&r.resolution_review_id).bind(&r.resolution_sha).bind(r.resolved_at_ms).bind(&r.project_id).bind(&r.id).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn link_review_finding(
        &mut self,
        project: &str,
        item: &str,
        review: &str,
        finding: &str,
        relation: &str,
    ) -> ControlResult<()> {
        sqlx::query("INSERT INTO review_finding_links(project_id,work_item_id,review_id,finding_id,relation) VALUES (?,?,?,?,?)").bind(project).bind(item).bind(review).bind(finding).bind(relation).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn link_review_evidence(
        &mut self,
        project: &str,
        item: &str,
        review: &str,
        evidence: &str,
    ) -> ControlResult<()> {
        sqlx::query("INSERT INTO review_evidence(project_id,work_item_id,review_id,evidence_id) VALUES (?,?,?,?)").bind(project).bind(item).bind(review).bind(evidence).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn approved_reviewers(
        &mut self,
        project: &str,
        item: &str,
        epoch: i64,
        sha: &str,
    ) -> ControlResult<Vec<String>> {
        sqlx::query_scalar("SELECT DISTINCT r.reviewer_id FROM reviews r WHERE r.project_id=? AND r.work_item_id=? AND r.candidate_epoch=? AND r.target_sha=? AND r.verdict='APPROVE'  AND NOT EXISTS (SELECT 1 FROM review_evidence re JOIN evidence e ON e.project_id=re.project_id AND e.id=re.evidence_id WHERE re.project_id=r.project_id AND re.review_id=r.id AND (e.verification<>'VERIFIED' OR e.conclusion<>'PASS' OR NOT EXISTS(SELECT 1 FROM principals vp JOIN project_members vm ON vm.principal_id=vp.id AND vm.project_id=e.project_id AND vm.role='VERIFIER' AND vm.revoked_at_ms IS NULL WHERE vp.id=e.verified_by AND vp.enabled=1) OR NOT EXISTS (SELECT 1 FROM evidence_provider_heads h WHERE h.project_id=e.project_id AND h.work_item_id=e.work_item_id AND h.candidate_epoch=e.candidate_epoch AND h.candidate_sha=e.candidate_sha AND h.kind=e.kind AND h.source=e.source AND h.check_key=e.check_key AND h.provider_subject=e.provider_subject AND h.provider_revision=e.provider_revision AND h.conclusion='PASS' AND h.sha256 IS e.sha256))) AND EXISTS (SELECT 1 FROM review_evidence re WHERE re.project_id=r.project_id AND re.review_id=r.id) AND NOT EXISTS (SELECT 1 FROM evidence_provider_heads h WHERE h.project_id=r.project_id AND h.work_item_id=r.work_item_id AND h.candidate_epoch=r.candidate_epoch AND h.candidate_sha=r.target_sha AND h.conclusion='PASS' AND NOT EXISTS (SELECT 1 FROM review_evidence re JOIN evidence e ON e.project_id=re.project_id AND e.id=re.evidence_id WHERE re.project_id=r.project_id AND re.review_id=r.id AND e.verification='VERIFIED' AND e.conclusion='PASS' AND EXISTS(SELECT 1 FROM principals vp JOIN project_members vm ON vm.principal_id=vp.id AND vm.project_id=e.project_id AND vm.role='VERIFIER' AND vm.revoked_at_ms IS NULL WHERE vp.id=e.verified_by AND vp.enabled=1) AND e.kind=h.kind AND e.source=h.source AND e.check_key=h.check_key AND e.provider_subject=h.provider_subject AND e.provider_revision=h.provider_revision AND e.sha256 IS h.sha256)) ORDER BY r.reviewer_id").bind(project).bind(item).bind(epoch).bind(sha).fetch_all(&mut *self.tx).await.map_err(storage)
    }
    async fn settle_review_work(
        &mut self,
        r: &WorkRow,
        expected: i64,
        now: i64,
        ended: Option<i64>,
    ) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE work_items SET phase=?,state=?,block_reason=?,fence_seq=?,revision=?,available_at_ms=?,updated_at_ms=?,ended_at_ms=? WHERE project_id=? AND id=? AND revision=? AND state='RUNNING'").bind(&r.phase).bind(&r.state).bind(&r.block_reason).bind(r.fence_seq).bind(r.revision).bind(r.available_at_ms).bind(now).bind(ended).bind(&r.project_id).bind(&r.id).bind(expected).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn candidate_source(
        &mut self,
        project: &str,
        item: &str,
        epoch: i64,
    ) -> ControlResult<Option<CandidateSource>> {
        sqlx::query("SELECT c.sha,c.epoch,c.development_execution_id,c.created_by,c.created_at_ms,e.work_ref FROM candidates c JOIN executions e ON e.project_id=c.project_id AND e.id=c.development_execution_id WHERE c.project_id=? AND c.work_item_id=? AND c.epoch=?").bind(project).bind(item).bind(epoch).fetch_optional(&mut *self.tx).await.map_err(storage)?.map(|row|record!(row,CandidateSource,sha,epoch,development_execution_id,created_by,created_at_ms,work_ref)).transpose()
    }
    async fn contributor_ids(
        &mut self,
        project: &str,
        run: &str,
        item: &str,
    ) -> ControlResult<Vec<String>> {
        sqlx::query_scalar("WITH RECURSIVE ancestors(id) AS (SELECT ? UNION SELECT d.depends_on_id FROM ancestors a JOIN work_item_dependencies d ON d.project_id=? AND d.run_id=? AND d.work_item_id=a.id) SELECT DISTINCT c.created_by FROM ancestors a JOIN candidates c ON c.project_id=? AND c.work_item_id=a.id ORDER BY c.created_by").bind(item).bind(project).bind(run).bind(project).fetch_all(&mut *self.tx).await.map_err(storage)
    }
    async fn reviewer_already_approved(
        &mut self,
        project: &str,
        item: &str,
        epoch: i64,
        reviewer: &str,
    ) -> ControlResult<bool> {
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM reviews r WHERE r.project_id=? AND r.work_item_id=? AND r.candidate_epoch=? AND r.reviewer_id=? AND r.verdict='APPROVE'  AND NOT EXISTS (SELECT 1 FROM review_evidence re JOIN evidence e ON e.project_id=re.project_id AND e.id=re.evidence_id WHERE re.project_id=r.project_id AND re.review_id=r.id AND (e.verification<>'VERIFIED' OR e.conclusion<>'PASS' OR NOT EXISTS(SELECT 1 FROM principals vp JOIN project_members vm ON vm.principal_id=vp.id AND vm.project_id=e.project_id AND vm.role='VERIFIER' AND vm.revoked_at_ms IS NULL WHERE vp.id=e.verified_by AND vp.enabled=1) OR NOT EXISTS (SELECT 1 FROM evidence_provider_heads h WHERE h.project_id=e.project_id AND h.work_item_id=e.work_item_id AND h.candidate_epoch=e.candidate_epoch AND h.candidate_sha=e.candidate_sha AND h.kind=e.kind AND h.source=e.source AND h.check_key=e.check_key AND h.provider_subject=e.provider_subject AND h.provider_revision=e.provider_revision AND h.conclusion='PASS' AND h.sha256 IS e.sha256))) AND EXISTS (SELECT 1 FROM review_evidence re WHERE re.project_id=r.project_id AND re.review_id=r.id) AND NOT EXISTS (SELECT 1 FROM evidence_provider_heads h WHERE h.project_id=r.project_id AND h.work_item_id=r.work_item_id AND h.candidate_epoch=r.candidate_epoch AND h.candidate_sha=r.target_sha AND h.conclusion='PASS' AND NOT EXISTS (SELECT 1 FROM review_evidence re JOIN evidence e ON e.project_id=re.project_id AND e.id=re.evidence_id WHERE re.project_id=r.project_id AND re.review_id=r.id AND e.verification='VERIFIED' AND e.conclusion='PASS' AND EXISTS(SELECT 1 FROM principals vp JOIN project_members vm ON vm.principal_id=vp.id AND vm.project_id=e.project_id AND vm.role='VERIFIER' AND vm.revoked_at_ms IS NULL WHERE vp.id=e.verified_by AND vp.enabled=1) AND e.kind=h.kind AND e.source=h.source AND e.check_key=h.check_key AND e.provider_subject=h.provider_subject AND e.provider_revision=h.provider_revision AND e.sha256 IS h.sha256)) )").bind(project).bind(item).bind(epoch).bind(reviewer).fetch_one(&mut *self.tx).await.map_err(storage)
    }
    async fn insert_candidate(&mut self, r: &CandidateRow) -> ControlResult<()> {
        sqlx::query("INSERT INTO candidates(project_id,work_item_id,epoch,sha,development_execution_id,created_by,created_at_ms) VALUES (?,?,?,?,?,?,?)").bind(&r.project_id).bind(&r.work_item_id).bind(r.epoch).bind(&r.sha).bind(&r.development_execution_id).bind(&r.created_by).bind(r.created_at_ms).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn end_execution(&mut self, r: &ExecutionRow) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE executions SET state=?,candidate_epoch=?,candidate_sha=?,external_ref=?,outcome_code=?,summary=?,ended_at_ms=?,reconciliation_state=? WHERE project_id=? AND id=? AND fence=? AND state IN ('LEASED','RUNNING')").bind(&r.state).bind(r.candidate_epoch).bind(&r.candidate_sha).bind(&r.external_ref).bind(&r.outcome_code).bind(&r.summary).bind(r.ended_at_ms).bind(&r.reconciliation_state).bind(&r.project_id).bind(&r.id).bind(r.fence).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn update_reported_work(
        &mut self,
        r: &WorkRow,
        expected: i64,
        now: i64,
    ) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE work_items SET phase=?,state=?,block_reason=?,candidate_epoch=?,candidate_sha=?,fence_seq=?,revision=?,available_at_ms=?,updated_at_ms=? WHERE project_id=? AND id=? AND revision=? AND state='RUNNING'").bind(&r.phase).bind(&r.state).bind(&r.block_reason).bind(r.candidate_epoch).bind(&r.candidate_sha).bind(r.fence_seq).bind(r.revision).bind(r.available_at_ms).bind(now).bind(&r.project_id).bind(&r.id).bind(expected).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn release_execution_resources(
        &mut self,
        project: &str,
        execution: &str,
        now: i64,
        reason: &str,
    ) -> ControlResult<()> {
        sqlx::query("UPDATE resource_reservations SET released_at_ms=?,release_reason=? WHERE project_id=? AND execution_id=? AND released_at_ms IS NULL").bind(now).bind(reason).bind(project).bind(execution).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn pending_external_operations(
        &mut self,
        project: &str,
        execution: &str,
    ) -> ControlResult<i64> {
        sqlx::query_scalar("SELECT COUNT(*) FROM external_operations WHERE project_id=? AND execution_id=? AND state IN ('INTENDED','SENT','UNKNOWN')").bind(project).bind(execution).fetch_one(&mut *self.tx).await.map_err(storage)
    }
    async fn renew_execution(
        &mut self,
        r: &ExecutionRow,
        previous_seq: i64,
    ) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE executions SET state=?,heartbeat_seq=?,last_heartbeat_at_ms=?,lease_expires_at_ms=? WHERE project_id=? AND id=? AND fence=? AND heartbeat_seq=? AND state IN ('LEASED','RUNNING')").bind(&r.state).bind(r.heartbeat_seq).bind(r.last_heartbeat_at_ms).bind(r.lease_expires_at_ms).bind(&r.project_id).bind(&r.id).bind(r.fence).bind(previous_seq).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn mark_execution_expired(
        &mut self,
        project: &str,
        execution: &str,
        now: i64,
    ) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE executions SET state='EXPIRED',ended_at_ms=?,reconciliation_state='PENDING',outcome_code='LEASE_EXPIRED' WHERE project_id=? AND id=? AND state IN ('LEASED','RUNNING')").bind(now).bind(project).bind(execution).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn active_resources(
        &mut self,
        project: &str,
        execution: &str,
    ) -> ControlResult<Vec<String>> {
        sqlx::query_scalar("SELECT resource_key FROM resource_reservations WHERE project_id=? AND execution_id=? AND released_at_ms IS NULL ORDER BY resource_key").bind(project).bind(execution).fetch_all(&mut *self.tx).await.map_err(storage)
    }
    async fn insert_execution(&mut self, r: &ExecutionRow) -> ControlResult<()> {
        sqlx::query("INSERT INTO executions(id,project_id,work_item_id,phase,attempt_no,fence,principal_id,engine,model_label,state,lease_duration_ms,leased_at_ms,lease_expires_at_ms,hard_deadline_ms,heartbeat_seq,last_heartbeat_at_ms,candidate_epoch,candidate_sha,work_ref,external_ref,outcome_code,summary,ended_at_ms,reconciliation_state) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)")
        .bind(&r.id).bind(&r.project_id).bind(&r.work_item_id).bind(&r.phase).bind(r.attempt_no).bind(r.fence).bind(&r.principal_id).bind(&r.engine).bind(&r.model_label).bind(&r.state).bind(r.lease_duration_ms).bind(r.leased_at_ms).bind(r.lease_expires_at_ms).bind(r.hard_deadline_ms).bind(r.heartbeat_seq).bind(r.last_heartbeat_at_ms).bind(r.candidate_epoch).bind(&r.candidate_sha).bind(&r.work_ref).bind(&r.external_ref).bind(&r.outcome_code).bind(&r.summary).bind(r.ended_at_ms).bind(&r.reconciliation_state).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn execution_row(
        &mut self,
        project: &str,
        id: &str,
    ) -> ControlResult<Option<ExecutionRow>> {
        sqlx::query("SELECT * FROM executions WHERE project_id=? AND id=?")
            .bind(project)
            .bind(id)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(storage)?
            .map(execution_record)
            .transpose()
    }
    async fn claim_work(&mut self, r: &WorkRow, expected: i64, now: i64) -> ControlResult<bool> {
        Ok(sqlx::query("UPDATE work_items SET state=?,fence_seq=?,revision=?,updated_at_ms=? WHERE project_id=? AND id=? AND revision=? AND state IN ('QUEUED','RETRY_WAIT')").bind(&r.state).bind(r.fence_seq).bind(r.revision).bind(now).bind(&r.project_id).bind(&r.id).bind(expected).execute(&mut *self.tx).await.map_err(storage)?.rows_affected()==1)
    }
    async fn reserve_resource(
        &mut self,
        id: &str,
        project: &str,
        execution: &str,
        key: &str,
        now: i64,
    ) -> ControlResult<()> {
        sqlx::query("INSERT INTO resource_reservations(id,project_id,execution_id,resource_key,reserved_at_ms) VALUES (?,?,?,?,?)").bind(id).bind(project).bind(execution).bind(key).bind(now).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn record_run_base_proof(
        &mut self,
        project: &str,
        run: &str,
        base: &str,
        target: &str,
        now: i64,
    ) -> ControlResult<()> {
        sqlx::query("INSERT INTO run_base_proofs(project_id,run_id,base_sha,observed_target_sha,verified_at_ms) VALUES (?,?,?,?,?) ON CONFLICT(project_id,run_id) DO UPDATE SET base_sha=excluded.base_sha,observed_target_sha=excluded.observed_target_sha,verified_at_ms=excluded.verified_at_ms").bind(project).bind(run).bind(base).bind(target).bind(now).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn insert_run(
        &mut self,
        r: &RunRow,
        actor: &str,
        rerun_from: Option<&str>,
    ) -> ControlResult<()> {
        sqlx::query("INSERT INTO requirement_runs(id,project_id,requirement_id,requirement_version,run_no,policy_version,base_sha,delivery_item_id,state,revision,activated_by,rerun_from_id,created_at_ms,updated_at_ms,ended_at_ms,repository_base_json) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)")
            .bind(&r.id).bind(&r.project_id).bind(&r.requirement_id).bind(r.requirement_version).bind(r.run_no).bind(r.policy_version).bind(&r.base_sha).bind(&r.delivery_item_id).bind(&r.state).bind(r.revision).bind(actor).bind(rerun_from).bind(r.created_at_ms).bind(r.created_at_ms).bind(r.ended_at_ms).bind(&r.repository_base_json).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn insert_plan_item(&mut self, item: &WorkItem, now: i64) -> ControlResult<()> {
        // Store typed domain facts; initialization invariants are determined by Domain.
        use co_partner_contracts::v1::WorkRole;
        let role = match item.role {
            WorkRole::Anchor => "ANCHOR",
            WorkRole::Change => "CHANGE",
        };
        let encode = |v: &Vec<String>| {
            serde_json::to_string(v).map_err(|_| ControlError {
                code: ErrorCode::InternalError,
                message: "Encoding plan failed.".into(),
                retryable: false,
                details: Default::default(),
            })
        };
        sqlx::query("INSERT INTO work_items(id,project_id,run_id,plan_key,role,title,instructions,criterion_ids_json,allowed_paths_json,required_capabilities_json,phase_required_capabilities_json,resource_keys_json,priority,phase,state,revision,available_at_ms,created_at_ms,updated_at_ms) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?, 'DEVELOP','QUEUED',1,?,?,?)")
            .bind(&item.id).bind(&item.project_id).bind(&item.run_id).bind(&item.plan_key).bind(role).bind(&item.title).bind(&item.instructions)
            .bind(encode(&item.criterion_ids)?).bind(encode(&item.allowed_paths)?).bind(encode(&item.required_capabilities)?).bind(item.phase_required_capabilities.as_ref().map(serde_json::to_string).transpose().map_err(|_| internal_storage_encoding())?).bind(encode(&item.resource_keys)?)
            .bind(i64::from(item.priority)).bind(now).bind(now).bind(now).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn insert_plan_dependency(
        &mut self,
        project: &str,
        run: &str,
        item: &str,
        predecessor: &str,
    ) -> ControlResult<()> {
        sqlx::query("INSERT INTO work_item_dependencies(project_id,run_id,work_item_id,depends_on_id) VALUES (?,?,?,?)").bind(project).bind(run).bind(item).bind(predecessor).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn insert_requirement(&mut self, r: &RequirementRow) -> ControlResult<()> {
        sqlx::query("INSERT INTO requirements(id,project_id,external_ref,head_version,revision,created_by,created_at_ms,updated_at_ms) VALUES (?,?,?,?,?,?,?,?)")
            .bind(&r.id).bind(&r.project_id).bind(&r.external_ref).bind(r.head_version).bind(r.revision)
            .bind(&r.created_by).bind(r.created_at_ms).bind(r.updated_at_ms)
            .execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn insert_version(&mut self, r: &VersionRow) -> ControlResult<()> {
        sqlx::query("INSERT INTO requirement_versions(project_id,requirement_id,version,title,body_markdown,acceptance_json,references_json,priority,content_sha256,created_by,created_at_ms,repository_base_json) VALUES (?,?,?,?,?,?,?,?,?,?,?,?)")
            .bind(&r.project_id).bind(&r.requirement_id).bind(r.version).bind(&r.title).bind(&r.body_markdown)
            .bind(&r.acceptance_json).bind(&r.references_json).bind(r.priority).bind(&r.content_sha256)
            .bind(&r.created_by).bind(r.created_at_ms).bind(&r.repository_base_json).execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn replace_requirement_head(
        &mut self,
        r: &RequirementRow,
        expected_revision: i64,
    ) -> ControlResult<bool> {
        let count=sqlx::query("UPDATE requirements SET head_version=?,revision=?,updated_at_ms=? WHERE project_id=? AND id=? AND revision=?")
            .bind(r.head_version).bind(r.revision).bind(r.updated_at_ms).bind(&r.project_id).bind(&r.id).bind(expected_revision)
            .execute(&mut *self.tx).await.map_err(storage)?.rows_affected();
        Ok(count == 1)
    }
    async fn receipt(
        &mut self,
        principal: &str,
        scope: &str,
        tool: &str,
        key: &str,
    ) -> ControlResult<Option<ReceiptRow>> {
        sqlx::query("SELECT * FROM idempotency_receipts WHERE principal_id=? AND scope_key=? AND tool_name=? AND idempotency_key=?")
            .bind(principal).bind(scope).bind(tool).bind(key)
            .fetch_optional(&mut *self.tx).await.map_err(storage)?.map(receipt_row).transpose()
    }
    async fn insert_receipt(&mut self, r: &ReceiptRow) -> ControlResult<()> {
        sqlx::query("INSERT INTO idempotency_receipts(principal_id,scope_key,project_id,tool_name,idempotency_key,request_sha256,result_json,created_at_ms) VALUES (?,?,?,?,?,?,?,?)")
            .bind(&r.principal_id).bind(&r.scope_key).bind(&r.project_id).bind(&r.tool_name).bind(&r.idempotency_key)
            .bind(&r.request_sha256).bind(&r.result_json).bind(r.created_at_ms)
            .execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn insert_event(&mut self, r: &EventRow) -> ControlResult<()> {
        sqlx::query("INSERT INTO audit_events(project_id,aggregate_type,aggregate_id,event_type,actor_id,request_id,payload_json,occurred_at_ms) VALUES (?,?,?,?,?,?,?,?)")
            .bind(&r.project_id).bind(&r.aggregate_type).bind(&r.aggregate_id).bind(&r.event_type)
            .bind(&r.actor_id).bind(&r.request_id).bind(r.payload.to_string()).bind(r.occurred_at_ms)
            .execute(&mut *self.tx).await.map_err(storage)?;
        Ok(())
    }
    async fn summary(&mut self, project: &str) -> ControlResult<SummaryFacts> {
        let requirements = sqlx::query_as::<_,(String,bool,i64)>(
            "SELECT COALESCE(r.state,'NONE'), EXISTS(SELECT 1 FROM work_items w JOIN executions e ON e.project_id=w.project_id AND e.work_item_id=w.id WHERE w.project_id=r.project_id AND w.run_id=r.id),COUNT(*) FROM requirements q LEFT JOIN requirement_runs r ON r.id=(SELECT latest.id FROM requirement_runs latest WHERE latest.project_id=q.project_id AND latest.requirement_id=q.id AND latest.requirement_version=q.head_version ORDER BY latest.run_no DESC LIMIT 1) WHERE q.project_id=? GROUP BY 1,2")
            .bind(project).fetch_all(&mut *self.tx).await.map_err(storage)?;
        let work_items = sqlx::query_as(
            "SELECT phase,state,COUNT(*) FROM work_items WHERE project_id=? GROUP BY phase,state",
        )
        .bind(project)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(storage)?;
        let live_executions = sqlx::query_scalar(
            "SELECT COUNT(*) FROM executions WHERE project_id=? AND state IN ('LEASED','RUNNING')",
        )
        .bind(project)
        .fetch_one(&mut *self.tx)
        .await
        .map_err(storage)?;
        let open_decisions = sqlx::query_scalar(
            "SELECT COUNT(*) FROM decisions WHERE project_id=? AND state='OPEN'",
        )
        .bind(project)
        .fetch_one(&mut *self.tx)
        .await
        .map_err(storage)?;
        let open_deliveries=sqlx::query_scalar("SELECT COUNT(*) FROM deliveries WHERE project_id=? AND state IN ('AUTHORIZED','IN_FLIGHT','UNKNOWN')")
            .bind(project).fetch_one(&mut *self.tx).await.map_err(storage)?;
        Ok(SummaryFacts {
            requirements,
            work_items,
            live_executions,
            open_decisions,
            open_deliveries,
        })
    }
    async fn commit(self: Box<Self>) -> ControlResult<()> {
        self.tx.commit().await.map_err(storage)?;
        if let Some(wake) = self.after_commit {
            wake.send_modify(|n| *n = n.wrapping_add(1));
        }
        Ok(())
    }
}
