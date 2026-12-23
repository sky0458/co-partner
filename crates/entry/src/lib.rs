//! Generic controller entry layer; actual MCP transport is a subsequent slice.
#![forbid(unsafe_code)]

use co_partner_contracts::{CreateRequirement, Requirement, RequirementError};
use co_partner_service::RequirementService;

/// Transport-independent entry boundary for manual demand registration.
pub struct RequirementController {
    service: RequirementService,
}

impl RequirementController {
    /// Attach the controller to its use-case service.
    pub fn new(service: RequirementService) -> Self {
        Self { service }
    }

    /// Pass a decoded creation request into the application layer.
    pub fn create(&self, input: CreateRequirement) -> Result<Requirement, RequirementError> {
        self.service.create(input)
    }

    /// Pass a decoded activation request into the application layer.
    pub fn activate(&self, id: &str) -> Result<Requirement, RequirementError> {
        self.service.activate(id)
    }
}

mod local;
mod mcp;
pub use local::{parse_local_invocation, run_local, LocalInvocation};
