//! Independent requirement domain.
#![forbid(unsafe_code)]

use std::sync::Arc;

use co_partner_contracts::{CreateRequirement, Requirement, RequirementError, RequirementStatus};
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
    pub fn create(&self, input: CreateRequirement) -> Result<Requirement, RequirementError> {
        if input.id.trim().is_empty() {
            return Err(RequirementError::InvalidInput("id"));
        }
        if input.title.trim().is_empty() {
            return Err(RequirementError::InvalidInput("title"));
        }

        self.repository.insert(Requirement {
            id: input.id,
            title: input.title,
            description: input.description,
            acceptance_criteria: input.acceptance_criteria,
            content_version: 1,
            revision: 1,
            status: RequirementStatus::Draft,
        })
    }

    /// Freeze a complete draft for execution. A retry of an already-ready draft is harmless.
    pub fn activate(&self, id: &str) -> Result<Requirement, RequirementError> {
        let mut requirement = self.repository.get(id)?;
        if requirement.status == RequirementStatus::Ready {
            return Ok(requirement);
        }
        if requirement.description.trim().is_empty() {
            return Err(RequirementError::InvalidInput("description"));
        }
        if requirement.acceptance_criteria.is_empty()
            || requirement
                .acceptance_criteria
                .iter()
                .any(|criterion| criterion.trim().is_empty())
        {
            return Err(RequirementError::InvalidInput("acceptance_criteria"));
        }

        // Compare the original revision atomically to prevent a stale activation from
        // overwriting another writer. Content version remains frozen.
        let expected_revision = requirement.revision;
        requirement.revision = expected_revision
            .checked_add(1)
            .ok_or(RequirementError::Conflict)?;
        requirement.status = RequirementStatus::Ready;
        self.repository
            .replace_if_revision(expected_revision, requirement)
    }
}

mod control;
pub use control::ControlDomain;
