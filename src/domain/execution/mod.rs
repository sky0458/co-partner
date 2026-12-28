use super::*;

/// Execution invariants and atomic persistence decisions.
#[derive(Clone)]
pub struct ExecutionDomain {
    pub(super) store: Arc<dyn ControlStore>,
    pub(super) git: Option<Arc<dyn TrustedGit>>,
    pub(super) evidence_manager: Option<Arc<dyn TrustedEvidence>>,
    pub(super) resource_manager: Option<Arc<TrustedResourceManager>>,
}
mod get;
mod heartbeat;
mod list;
mod reconcile;
mod report;
mod report_rules;
mod review_lease;
