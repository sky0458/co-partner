//! Composition root: parsing and entry behavior live in entry; only wire adjacent layers here.
#![forbid(unsafe_code)]
use co_partner_domain::ControlDomain;
use co_partner_entry::{parse_local_invocation, run_local};
use co_partner_infrastructure::{LocalEvidenceManager, LocalGitManager, SqliteRepository};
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
    let mut domain = ControlDomain::new(Arc::new(repository.clone()));
    if let Some((url, checkout)) = invocation.trusted_git.as_ref() {
        domain = domain.with_trusted_git(Arc::new(
            LocalGitManager::new(url.clone(), checkout.clone())
                .map_err(|_| "Trusted Git setup rejected.")?,
        ));
    }
    if let Some(root) = invocation.trusted_evidence_root.as_ref() {
        domain = domain.with_trusted_evidence(Arc::new(
            LocalEvidenceManager::new(root.clone())
                .map_err(|_| "Trusted evidence setup rejected.")?,
        ));
    }
    let service = ControlService::new(domain);
    let result = run_local(invocation, service).await;
    repository.close().await;
    result
}
