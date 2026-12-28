use super::*;

/// Work invariants and atomic persistence decisions.
#[derive(Clone)]
pub struct WorkDomain {
    pub(super) store: Arc<dyn ControlStore>,
    pub(super) resource_manager: Option<Arc<TrustedResourceManager>>,
}
mod control;
mod query;
