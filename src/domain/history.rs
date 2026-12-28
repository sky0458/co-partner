use super::*;

/// History invariants and atomic persistence decisions.
#[derive(Clone)]
pub struct HistoryDomain {
    pub(super) store: Arc<dyn ControlStore>,
    pub(super) identity: Option<Arc<crate::repository::LocalIdentityStore>>,
    pub(super) git: Option<Arc<dyn TrustedGit>>,
}
// Manual external history independent from executable control-plane state.

use crate::contracts::{
    history::*,
    observer::{Observation, ObservationPage, Topic},
};
#[derive(Clone, Serialize)]
struct PlannedProject {
    old: Option<HistoricalProjectRow>,
    existing_project_id: Option<String>,
    existing_revision: Option<i64>,
    create_project: bool,
    trusted_repository: bool,
    existing_tasks: Vec<Option<String>>,
}
#[derive(Serialize)]
struct CommittedProject {
    history_id: String,
    linked_project_id: Option<String>,
    key: String,
    task_ids: Vec<String>,
}
mod validation;
use validation::*;
mod import;
mod observation;
fn history_error() -> ControlError {
    error(ErrorCode::RevisionConflict,"History changed or conflicts with an immutable fact. Reload preview; no records overwritten.")
}
impl HistoryDomain {
    async fn history_admin(
        &self,
        tx: &mut SqliteTransaction,
        actor: &AuthContext,
    ) -> ControlResult<()> {
        authenticate(tx, actor).await?;
        let native = self.identity.as_ref().ok_or_else(not_found)?;
        if actor.web_session_id.is_none() {
            return Err(error(
                ErrorCode::AuthenticationRequired,
                "Browser session required.",
            ));
        }
        if !actor.global_admin
            || tx
                .native_admin_current(&actor.principal_id, &native.profile().issuer)
                .await?
                != Some(true)
        {
            return Err(error(
                ErrorCode::Forbidden,
                "An authenticated native human administrator is required.",
            ));
        }
        Ok(())
    }
    async fn history_edit_access(
        &self,
        tx: &mut SqliteTransaction,
        actor: &AuthContext,
        p: &HistoricalProjectRow,
    ) -> ControlResult<()> {
        if let Some(id) = p.linked_project_id.as_deref() {
            authorize(tx, actor, id, &["OWNER"]).await?
        } else if p.owner_principal_id != actor.principal_id && p.created_by != actor.principal_id {
            return Err(not_found());
        }
        Ok(())
    }
    /// Exact original idempotency subject and digest are checked by the caller.
    /// A deliberate delegated project creation never grants the administrator
    /// permission to see project or historical facts. When the creator has never
    /// held any project membership, only acknowledge its own successful batch.
    async fn history_receipt_access(
        &self,
        tx: &mut SqliteTransaction,
        actor: &AuthContext,
        receipt: &Value,
    ) -> ControlResult<bool> {
        let batch = receipt["batch_id"].as_str().ok_or_else(internal)?;
        let mut limited = false;
        for p in receipt["projects"].as_array().ok_or_else(internal)? {
            let id = p["history_id"].as_str().ok_or_else(internal)?;
            let row = tx.history_project_id(id).await?.ok_or_else(not_found)?;
            match self.history_edit_access(tx, actor, &row).await {
                Ok(()) => {}
                Err(e) => {
                    if !matches!(e.code, ErrorCode::NotFound | ErrorCode::Forbidden)
                        || row.owner_principal_id == actor.principal_id
                        || row.created_by != actor.principal_id
                        || row.linked_batch_id.as_deref() != Some(batch)
                    {
                        return Err(e);
                    }
                    let Some(project) = row.linked_project_id.as_deref() else {
                        return Err(e);
                    };
                    if !tx
                        .history_delegated_creation_receipt(project, batch, &actor.principal_id)
                        .await?
                    {
                        return Err(e);
                    }
                    limited = true;
                }
            }
        }
        Ok(limited)
    }
    fn history_limited_receipt(batch: &str, digest: &str) -> Value {
        json!({"batch_id":batch,"kind":"HISTORICAL_IMPORTED","success":true,"receipt_limited":true,"request_digest":digest})
    }
}
fn history_registration(
    batch: &HistoryBatch,
    p: &HistoricalProjectInput,
    target_ref: &str,
    policy: &Policy,
) -> ControlResult<ProjectRegister> {
    Ok(ProjectRegister {
        idempotency_key: batch.batch_id.clone(),
        slug: p.key.clone(),
        name: p.name.clone(),
        repository_url: p
            .repository_url
            .clone()
            .ok_or_else(|| invalid("repository_url"))?,
        target_ref: target_ref.into(),
        owner_principal_id: p.owner_principal_id.clone(),
        policy: policy.clone(),
    })
}
