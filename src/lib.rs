//! Co-Partner application and its typed layer boundaries.
#![forbid(unsafe_code)]
mod bootstrap;
pub mod contracts;
mod controller;
pub mod domain;
pub mod manager;
pub mod repository;
mod service;

pub use bootstrap::start;
