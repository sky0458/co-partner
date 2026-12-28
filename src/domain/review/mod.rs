use super::*;

/// Review invariants and atomic persistence decisions.
#[derive(Clone)]
pub struct ReviewDomain {
    pub(super) store: Arc<dyn ControlStore>,
    pub(super) git: Option<Arc<dyn TrustedGit>>,
    pub(super) evidence_manager: Option<Arc<dyn TrustedEvidence>>,
    pub(super) resource_manager: Option<Arc<TrustedResourceManager>>,
}
mod assessment;
mod eligibility;
mod query;
mod submit;
