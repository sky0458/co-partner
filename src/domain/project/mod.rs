use super::*;

/// Project invariants and atomic persistence decisions.
#[derive(Clone)]
pub struct ProjectDomain {
    pub(super) store: Arc<dyn ControlStore>,
    pub(super) identity: Option<Arc<crate::repository::LocalIdentityStore>>,
    pub(super) git: Option<Arc<dyn TrustedGit>>,
    pub(super) resource_manager: Option<Arc<TrustedResourceManager>>,
}
mod executors;
mod list;
mod membership;
mod registration;
mod state;

mod workflow_migration;
mod workflow_refresh;
