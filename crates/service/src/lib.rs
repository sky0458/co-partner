//! Application use-case orchestration.
#![forbid(unsafe_code)]

use co_partner_contracts::{CreateRequirement, Requirement, RequirementError};
use co_partner_domain::RequirementDomain;

/// Coordinates requirement use cases independently from transport and persistence.
pub struct RequirementService {
    domain: RequirementDomain,
}

impl RequirementService {
    /// Construct the service using its independent domain capability.
    pub fn new(domain: RequirementDomain) -> Self {
        Self { domain }
    }

    /// Register a new draft.
    pub fn create(&self, input: CreateRequirement) -> Result<Requirement, RequirementError> {
        self.domain.create(input)
    }

    /// Confirm a requirement for execution.
    pub fn activate(&self, id: &str) -> Result<Requirement, RequirementError> {
        self.domain.activate(id)
    }
}

mod control;
pub use control::ControlService;
