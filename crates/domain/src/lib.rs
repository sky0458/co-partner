//! Independent requirement domain.
#![forbid(unsafe_code)]

use std::sync::Arc;

use co_partner_contracts::{CreateRequirement, Requirement, RequirementError};
use co_partner_infrastructure::RequirementRepository;

/// Owns requirement invariants and persistence decisions.
pub struct RequirementDomain {
    repository: Arc<dyn RequirementRepository>,
}

impl RequirementDomain {
    /// Construct the domain with its storage boundary.
    pub fn new(repository: Arc<dyn RequirementRepository>) -> Self {
        Self { repository }
    }

    /// Register a draft requirement.
    pub fn create(&self, _input: CreateRequirement) -> Result<Requirement, RequirementError> {
        let _ = &self.repository;
        Err(RequirementError::Storage)
    }

    /// Freeze a complete draft for execution.
    pub fn activate(&self, _id: &str) -> Result<Requirement, RequirementError> {
        Err(RequirementError::Storage)
    }
}
