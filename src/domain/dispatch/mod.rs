use super::*;

/// Dispatch invariants and atomic persistence decisions.
#[derive(Clone)]
pub struct DispatchDomain {
    pub(super) store: Arc<dyn ControlStore>,
    pub(super) git: Option<Arc<dyn TrustedGit>>,
    pub(super) evidence_manager: Option<Arc<dyn TrustedEvidence>>,
    pub(super) resource_manager: Option<Arc<TrustedResourceManager>>,
    pub(super) scan_positions: Arc<Mutex<BTreeMap<String, ClaimPosition>>>,
    pub(super) reaper_position: Arc<Mutex<Option<PagePosition>>>,
}
mod claim;
mod reaper;
mod replay;

mod reserve;
mod scan;

/// Observations are advisory until they have been rechecked under the write lock.
struct CandidateObservation {
    item: WorkRow,
    run: RunRow,
    source: Option<CandidateSource>,
    dependencies: Vec<String>,
    base: crate::manager::BaseProof,
    authority: Option<Vec<crate::manager::EvidenceProof>>,
    candidate_proof: Option<crate::manager::CandidateProof>,
}

struct ClaimScan {
    selected: Option<CandidateObservation>,
    continues: bool,
}
