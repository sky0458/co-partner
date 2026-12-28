//! Composition root: parsing and entry behavior live in entry; only wire adjacent layers here.
#![forbid(unsafe_code)]
use crate::controller::{parse_local_invocation, run_local};
use crate::domain::DomainConfig;
use crate::manager::{LocalEvidenceManager, LocalGitManager};
use crate::repository::SqliteRepository;
use crate::service::Services;
use std::sync::Arc;

/// Configure the selected transport and close the database on shutdown.
pub async fn start() -> Result<(), String> {
    let invocation = parse_local_invocation()?;
    let mut repository = SqliteRepository::open(&invocation.database_path)
        .await
        .map_err(|_| "SQLite startup/migration/health failed.")?;
    let resources = if let Some(path) = invocation.trusted_resources_file.as_ref() {
        Some(Arc::new(
            crate::manager::TrustedResourceManager::load(path)
                .map_err(|_| "Trusted resource registry rejected.")?,
        ))
    } else {
        None
    };
    repository
        .configure_resource_registry(resources.as_ref().map(|m| m.identity()))
        .await
        .map_err(|_| "Trusted resource registry generation rejected.")?;
    let mut domain = DomainConfig::new(Arc::new(repository.clone()));
    if let Some(raw) = std::env::var_os("CO_PARTNER_ORIGIN") {
        let origin = raw
            .into_string()
            .map_err(|_| "Invalid native origin encoding.")?;
        domain = domain.with_identity(Arc::new(
            crate::repository::LocalIdentityStore::connect(
                repository.clone(),
                &origin,
                invocation.identity_bootstrap,
            )
            .await
            .map_err(|_| "Local identity origin/init rejected.")?,
        ));
    }
    if let Some((url, checkout)) = invocation.trusted_git.as_ref() {
        let git = Arc::new(
            LocalGitManager::new(url.clone(), checkout.clone())
                .map_err(|_| "Trusted Git setup rejected.")?,
        );
        domain = domain.with_trusted_git(git.clone());
        if invocation.local_verified_merge {
            domain = domain.with_trusted_delivery(git);
        }
    }
    #[cfg(target_os = "linux")]
    if let Some(file) = std::env::var_os("CO_PARTNER_GIT_REGISTRY") {
        let legacy = invocation
            .trusted_git
            .as_ref()
            .map(|(u, p)| LocalGitManager::new(u.clone(), p.clone()))
            .transpose()
            .map_err(|_| "Legacy Git checkout rejected.")?;
        domain = domain.with_trusted_git(Arc::new(
            crate::manager::LocalGitRegistry::load(std::path::Path::new(&file), legacy)
                .map_err(|_| "Trusted Git registry rejected.")?,
        ));
    }
    if let Some(root) = invocation.trusted_evidence_root.as_ref() {
        domain = domain.with_trusted_evidence(Arc::new(
            LocalEvidenceManager::new(root.clone())
                .map_err(|_| "Trusted evidence setup rejected.")?,
        ));
    }
    if let Some(path) = invocation.github_bindings.as_ref() {
        let bindings = crate::manager::GitHubEvidenceManager::load_bindings(path)
            .map_err(|_| "Trusted GitHub bindings rejected.")?;
        let token = std::env::var("CO_PARTNER_GITHUB_READ_TOKEN").ok();
        domain = domain.with_trusted_evidence(Arc::new(
            crate::manager::GitHubEvidenceManager::new(bindings, token.as_deref())
                .map_err(|_| "Trusted GitHub provider setup rejected.")?,
        ));
    }
    if let Some(path) = invocation.github_delivery_bindings.as_ref() {
        let bindings = crate::manager::GitHubEvidenceManager::load_bindings(path)
            .map_err(|_| "Trusted GitHub delivery bindings rejected.")?;
        let token = std::env::var("CO_PARTNER_GITHUB_READ_TOKEN").ok();
        domain = domain.with_trusted_delivery(Arc::new(
            crate::manager::GitHubDeliveryManager::new(&bindings, token.as_deref())
                .map_err(|_| "Trusted GitHub delivery provider setup rejected.")?,
        ));
    }
    if let Some(resources) = resources {
        domain = domain.with_trusted_resources(resources);
    }
    let service = Services::new(domain);
    let result = run_local(invocation, service).await;
    repository.close().await;
    result
}
