use super::*;

/// Delivery invariants and atomic persistence decisions.
#[derive(Clone)]
pub struct DeliveryDomain {
    pub(super) store: Arc<dyn ControlStore>,
    pub(super) git: Option<Arc<dyn TrustedGit>>,
    pub(super) evidence_manager: Option<Arc<dyn TrustedEvidence>>,
    pub(super) delivery_manager: Option<Arc<dyn TrustedDelivery>>,
    pub(super) resource_manager: Option<Arc<TrustedResourceManager>>,
}
mod confirm;
mod external;
mod get;
mod prepare;
mod proof;
mod reauthorize;
mod reconcile;
