use super::*;

/// Evidence invariants and atomic persistence decisions.
#[derive(Clone)]
pub struct EvidenceDomain {
    pub(super) store: Arc<dyn ControlStore>,
    pub(super) evidence_manager: Option<Arc<dyn TrustedEvidence>>,
    pub(super) resource_manager: Option<Arc<TrustedResourceManager>>,
}
mod attest;
mod list;
mod report;
mod verify;
