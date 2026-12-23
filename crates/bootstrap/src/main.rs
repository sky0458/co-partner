//! Composition root: parsing and entry behavior live in entry; only wire adjacent layers here.
#![forbid(unsafe_code)]
use co_partner_domain::ControlDomain;
use co_partner_entry::{parse_local_invocation, run_local};
use co_partner_infrastructure::SqliteRepository;
use co_partner_service::ControlService;
use std::sync::Arc;

#[tokio::main]
async fn main() {
    if let Err(message) = start().await {
        eprintln!("{message}");
        std::process::exit(1);
    }
}
async fn start() -> Result<(), String> {
    let invocation = parse_local_invocation()?;
    let repository = SqliteRepository::open(&invocation.database_path)
        .await
        .map_err(|_| "SQLite startup/migration/health failed.")?;
    let service = ControlService::new(ControlDomain::new(Arc::new(repository.clone())));
    let result = run_local(invocation, service).await;
    repository.close().await;
    result
}
