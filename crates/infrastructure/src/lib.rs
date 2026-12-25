//! Persistence and external system boundaries.
#![forbid(unsafe_code)]

use co_partner_contracts::{Requirement, RequirementError};

/// Storage operations only. State transitions are owned by the domain layer.
pub trait RequirementRepository: Send + Sync {
    /// Insert exactly once, rejecting duplicate identifiers.
    fn insert(&self, requirement: Requirement) -> Result<Requirement, RequirementError>;

    /// Load a snapshot or return NotFound.
    fn get(&self, id: &str) -> Result<Requirement, RequirementError>;

    /// Atomically replace only if the stored optimistic revision equals the expected one.
    fn replace_if_revision(
        &self,
        expected_revision: u64,
        requirement: Requirement,
    ) -> Result<Requirement, RequirementError>;
}

mod sqlite;
pub use sqlite::{SqliteHealth, SqliteOpenError, SqliteRepository};

mod control_store;
pub use control_store::{ControlStore, ControlTransaction, SummaryFacts};

mod git_manager;
pub use git_manager::{BaseProof, CandidateProof, LocalGitManager, TrustedGit};

mod evidence_manager;
pub use evidence_manager::{
    CandidateFreshness, EvidenceExpectation, EvidenceProof, EvidenceScope, LocalEvidenceManager,
    TrustedEvidence,
};

mod github_manager;
pub use github_manager::{
    ExternalDeliveryProof, GitHubDeliveryManager, GitHubEvidenceManager, GitHubWorkflowBinding,
    ReleaseExpectation, TrustedDelivery,
};

mod resource_manager;
pub use resource_manager::TrustedResourceManager;

#[cfg(unix)]
mod oauth_provider;
#[cfg(unix)]
pub use oauth_provider::OAuthProvider;

#[cfg(target_os = "linux")]
pub use git_manager::LocalGitRegistry;

mod native_oauth;
pub use native_oauth::NativeOAuth;
