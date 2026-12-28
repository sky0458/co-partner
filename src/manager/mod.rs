//! Trusted external adapters.
mod git_manager;
pub use git_manager::{BaseProof, CandidateProof, LocalGitManager, TrustedGit, TrustedHead};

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

#[cfg(target_os = "linux")]
pub use git_manager::LocalGitRegistry;

#[cfg(unix)]
mod private_file;
