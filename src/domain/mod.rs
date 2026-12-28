use crate::contracts::identity::*;
use crate::contracts::v1::*;
use crate::manager::{TrustedDelivery, TrustedEvidence, TrustedGit, TrustedResourceManager};
use crate::repository::{records::*, *};
use chrono::{DateTime, SecondsFormat, Utc};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex},
};
use uuid::Uuid;

const HUMAN_REVIEW: &str = "human-review";
const REGISTER: &str = "co_partner_project_register";
const CREATE: &str = "co_partner_requirement_create";
const UPDATE: &str = "co_partner_requirement_update";

mod validation;
use validation::*;
mod write;
use write::*;
mod access;
use access::*;
mod cursor;
use cursor::*;
mod project_rules;
use project_rules::*;
mod execution_rules;
use execution_rules::*;
mod review_rules;
use review_rules::*;
mod dispatch_rules;
use dispatch_rules::*;
mod delivery_rules;
use delivery_rules::*;
mod requirement_rules;
use requirement_rules::*;
mod plan;
use plan::*;
mod mapping;
use mapping::*;
mod observer;
pub use observer::ObserverDomain;
mod identity;
pub use identity::IdentityDomain;
mod project;
pub use project::ProjectDomain;
mod requirement;
pub use requirement::RequirementDomain;
mod dispatch;
pub use dispatch::DispatchDomain;
mod execution;
pub use execution::ExecutionDomain;
mod evidence;
pub use evidence::EvidenceDomain;
mod review;
pub use review::ReviewDomain;
mod delivery;
pub use delivery::DeliveryDomain;
mod run;
pub use run::RunDomain;
mod work;
pub use work::WorkDomain;
mod decision;
pub use decision::DecisionDomain;
mod audit;
pub use audit::AuditDomain;
mod history;
pub use history::HistoryDomain;

/// Construct narrow domain capabilities once at startup.
#[derive(Clone)]
pub struct DomainConfig {
    store: Arc<dyn ControlStore>,

    identity: Option<Arc<crate::repository::LocalIdentityStore>>,
    git: Option<Arc<dyn TrustedGit>>,
    evidence_manager: Option<Arc<dyn TrustedEvidence>>,
    delivery_manager: Option<Arc<dyn TrustedDelivery>>,
    resource_manager: Option<Arc<TrustedResourceManager>>,
    scan_positions: Arc<Mutex<BTreeMap<String, ClaimPosition>>>,
    reaper_position: Arc<Mutex<Option<PagePosition>>>,
}
impl DomainConfig {
    /// Construct the domain independently of the concrete database implementation.
    pub fn new(store: Arc<dyn ControlStore>) -> Self {
        Self {
            store,
            git: None,
            evidence_manager: None,
            delivery_manager: None,
            resource_manager: None,

            identity: None,
            scan_positions: Arc::new(Mutex::new(BTreeMap::new())),
            reaper_position: Arc::new(Mutex::new(None)),
        }
    }

    pub fn with_identity(mut self, p: Arc<crate::repository::LocalIdentityStore>) -> Self {
        self.identity = Some(p);
        self
    }
    pub fn with_trusted_git(mut self, git: Arc<dyn TrustedGit>) -> Self {
        self.git = Some(git);
        self
    }

    pub fn with_trusted_evidence(mut self, manager: Arc<dyn TrustedEvidence>) -> Self {
        self.evidence_manager = Some(manager);
        self
    }
    pub fn with_trusted_delivery(mut self, manager: Arc<dyn TrustedDelivery>) -> Self {
        self.delivery_manager = Some(manager);
        self
    }
    pub fn with_trusted_resources(mut self, manager: Arc<TrustedResourceManager>) -> Self {
        self.resource_manager = Some(manager);
        self
    }
    /// Build the observer capability.
    pub fn observer(&self) -> ObserverDomain {
        ObserverDomain {
            store: self.store.clone(),
            identity: self.identity.clone(),
            git: self.git.clone(),
        }
    }
    /// Build the identity capability.
    pub fn identity(&self) -> IdentityDomain {
        IdentityDomain {
            store: self.store.clone(),
            identity: self.identity.clone(),
        }
    }
    /// Build the project capability.
    pub fn project(&self) -> ProjectDomain {
        ProjectDomain {
            store: self.store.clone(),
            identity: self.identity.clone(),
            git: self.git.clone(),
            resource_manager: self.resource_manager.clone(),
        }
    }
    /// Build the requirement capability.
    pub fn requirement(&self) -> RequirementDomain {
        RequirementDomain {
            store: self.store.clone(),
            identity: self.identity.clone(),
            git: self.git.clone(),
        }
    }
    /// Build the dispatch capability.
    pub fn dispatch(&self) -> DispatchDomain {
        DispatchDomain {
            store: self.store.clone(),
            git: self.git.clone(),
            evidence_manager: self.evidence_manager.clone(),
            resource_manager: self.resource_manager.clone(),
            scan_positions: self.scan_positions.clone(),
            reaper_position: self.reaper_position.clone(),
        }
    }
    /// Build the execution capability.
    pub fn execution(&self) -> ExecutionDomain {
        ExecutionDomain {
            store: self.store.clone(),
            git: self.git.clone(),
            evidence_manager: self.evidence_manager.clone(),
            resource_manager: self.resource_manager.clone(),
        }
    }
    /// Build the evidence capability.
    pub fn evidence(&self) -> EvidenceDomain {
        EvidenceDomain {
            store: self.store.clone(),
            evidence_manager: self.evidence_manager.clone(),
            resource_manager: self.resource_manager.clone(),
        }
    }
    /// Build the review capability.
    pub fn review(&self) -> ReviewDomain {
        ReviewDomain {
            store: self.store.clone(),
            git: self.git.clone(),
            evidence_manager: self.evidence_manager.clone(),
            resource_manager: self.resource_manager.clone(),
        }
    }
    /// Build the delivery capability.
    pub fn delivery(&self) -> DeliveryDomain {
        DeliveryDomain {
            store: self.store.clone(),
            git: self.git.clone(),
            evidence_manager: self.evidence_manager.clone(),
            delivery_manager: self.delivery_manager.clone(),
            resource_manager: self.resource_manager.clone(),
        }
    }
    /// Build the run capability.
    pub fn run(&self) -> RunDomain {
        RunDomain {
            store: self.store.clone(),
        }
    }
    /// Build the work capability.
    pub fn work(&self) -> WorkDomain {
        WorkDomain {
            store: self.store.clone(),
            resource_manager: self.resource_manager.clone(),
        }
    }
    /// Build the decision capability.
    pub fn decision(&self) -> DecisionDomain {
        DecisionDomain {
            store: self.store.clone(),
        }
    }
    /// Build the audit capability.
    pub fn audit(&self) -> AuditDomain {
        AuditDomain {
            store: self.store.clone(),
        }
    }
    /// Build the history capability.
    pub fn history(&self) -> HistoryDomain {
        HistoryDomain {
            store: self.store.clone(),
            identity: self.identity.clone(),
            git: self.git.clone(),
        }
    }
}
