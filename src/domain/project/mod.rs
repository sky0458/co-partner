use super::*;

/// Project invariants and atomic persistence decisions.
#[derive(Clone)]
pub struct ProjectDomain {
    pub(super) store: Arc<dyn ControlStore>,
    pub(super) identity: Option<Arc<crate::repository::LocalIdentityStore>>,
    pub(super) git: Option<Arc<dyn TrustedGit>>,
}
mod executors;
mod list;
mod membership;
mod registration;
mod state;
