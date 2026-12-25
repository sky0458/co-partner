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
    let mut repository = SqliteRepository::open(&invocation.database_path)
        .await
        .map_err(|_| "SQLite startup/migration/health failed.")?;
    let resources = if let Some(path) = invocation.trusted_resources_file.as_ref() {
        Some(Arc::new(
            co_partner_infrastructure::TrustedResourceManager::load(path)
                .map_err(|_| "Trusted resource registry rejected.")?,
        ))
    } else {
        None
    };
    repository
        .configure_resource_registry(resources.as_ref().map(|m| m.identity()))
        .await
        .map_err(|_| "Trusted resource registry generation rejected.")?;
    let mut domain = ControlDomain::new(Arc::new(repository.clone()));
    if let Some(raw) = std::env::var_os("CO_PARTNER_NATIVE_OAUTH_ORIGIN") {
        let origin = raw
            .into_string()
            .map_err(|_| "Invalid native origin encoding.")?;
        if std::env::var_os("CO_PARTNER_FEDERATED_PROFILE").is_some() {
            return Err(
                "Native and external compatibility profiles are mutually exclusive.".into(),
            );
        }
        let native_only = match std::env::var("CO_PARTNER_NATIVE_ONLY").as_deref() {
            Ok("1") => true,
            Ok("0") | Err(std::env::VarError::NotPresent) => false,
            _ => return Err("Invalid native-only mode.".into()),
        };
        domain = domain.with_native_oauth(Arc::new(
            co_partner_infrastructure::NativeOAuth::connect(
                repository.clone(),
                &origin,
                invocation.native_oauth_bootstrap,
            )
            .await
            .map_err(|_| "Native OAuth origin/init rejected.")?
            .with_native_only(native_only),
        ));
    }
    #[cfg(unix)]
    if let Some(file) = std::env::var_os("CO_PARTNER_FEDERATED_PROFILE") {
        domain = domain.with_oauth(Arc::new(
            co_partner_infrastructure::OAuthProvider::load(std::path::Path::new(&file))
                .map_err(|_| "Invalid trusted OAuth federation profile.")?,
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
            co_partner_infrastructure::LocalGitRegistry::load(std::path::Path::new(&file), legacy)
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
        let bindings = co_partner_infrastructure::GitHubEvidenceManager::load_bindings(path)
            .map_err(|_| "Trusted GitHub bindings rejected.")?;
        let token = std::env::var("CO_PARTNER_GITHUB_READ_TOKEN").ok();
        domain = domain.with_trusted_evidence(Arc::new(
            co_partner_infrastructure::GitHubEvidenceManager::new(bindings, token.as_deref())
                .map_err(|_| "Trusted GitHub provider setup rejected.")?,
        ));
    }
    if let Some(path) = invocation.github_delivery_bindings.as_ref() {
        let bindings = co_partner_infrastructure::GitHubEvidenceManager::load_bindings(path)
            .map_err(|_| "Trusted GitHub delivery bindings rejected.")?;
        let token = std::env::var("CO_PARTNER_GITHUB_READ_TOKEN").ok();
        domain = domain.with_trusted_delivery(Arc::new(
            co_partner_infrastructure::GitHubDeliveryManager::new(&bindings, token.as_deref())
                .map_err(|_| "Trusted GitHub delivery provider setup rejected.")?,
        ));
    }
    if let Some(resources) = resources {
        domain = domain.with_trusted_resources(resources);
    }
    let service = ControlService::new(domain);
    let result = run_local(invocation, service).await;
    repository.close().await;
    result
}
