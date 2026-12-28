//! SQLite persistence and atomic read/write scopes.
mod sqlite;
pub use sqlite::{SqliteHealth, SqliteOpenError, SqliteRepository};
pub mod records;
mod transaction;
pub use transaction::*;
mod identity;
mod password_workers;
pub use identity::{AdminCommand, LocalIdentityStore};
