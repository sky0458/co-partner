use super::*;

/// Requirement invariants and atomic persistence decisions.
#[derive(Clone)]
pub struct RequirementDomain {
    pub(super) store: Arc<dyn ControlStore>,
    pub(super) identity: Option<Arc<crate::repository::LocalIdentityStore>>,
    pub(super) git: Option<Arc<dyn TrustedGit>>,
}
mod activate;
mod archive;
mod base;
mod closure;
mod content;
mod get;
mod list;
