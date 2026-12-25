//! Shared data contracts; no executable business rules or infrastructure.
#![forbid(unsafe_code)]

/// Approval state for the initial requirement lifecycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequirementStatus {
    Draft,
    Ready,
}

/// A persisted requirement snapshot. Content version and optimistic revision are distinct.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Requirement {
    pub id: String,
    pub title: String,
    pub description: String,
    pub acceptance_criteria: Vec<String>,
    pub content_version: u64,
    pub revision: u64,
    pub status: RequirementStatus,
}

/// Input for manually registering a requirement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreateRequirement {
    pub id: String,
    pub title: String,
    pub description: String,
    pub acceptance_criteria: Vec<String>,
}

/// Technology-neutral errors exposed to callers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RequirementError {
    InvalidInput(&'static str),
    AlreadyExists,
    NotFound,
    Conflict,
    Storage,
}

/// Stable v1 data contracts shared by the four adjacent application layers.
pub mod v1;

pub mod observer;

pub mod native_oauth;

pub mod web_admin;

pub mod history;

pub mod web_session;
