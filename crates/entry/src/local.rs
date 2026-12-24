//! Explicit trusted-operating-system local process profile. No remote authentication claims.
use crate::mcp::{serve_http, serve_stdio, HttpConfig, LocalIdentity};
use co_partner_contracts::v1::{LocalExecutor, LocalHuman};
use co_partner_service::ControlService;
use std::{env, path::PathBuf};

enum Action {
    Provision(LocalHuman),
    ProvisionExecutor(LocalExecutor),
    Serve(LocalIdentity),
    ServeHttp(Box<HttpConfig>),
}
/// Local entry invocation; composition root only reads the database path to wire dependencies.
pub struct LocalInvocation {
    pub database_path: PathBuf,
    pub trusted_git: Option<(String, PathBuf)>,
    pub trusted_evidence_root: Option<PathBuf>,
    pub github_bindings: Option<PathBuf>,
    pub github_delivery_bindings: Option<PathBuf>,
    pub local_verified_merge: bool,
    pub trusted_resources_file: Option<PathBuf>,
    action: Action,
}
/// Parse local CLI and trusted launch environment. No identity comes from JSON-RPC arguments.
pub fn parse_local_invocation() -> Result<LocalInvocation, String> {
    let args: Vec<_> = env::args().skip(1).collect();
    let mut invocation=match args.as_slice(){
        [command,db,id,issuer,subject,display] if command=="provision-human"=>{
            if env::var("CO_PARTNER_LOCAL_OPERATOR").as_deref()!=Ok("1"){return Err("Explicit trusted local operator profile required.".into());}
            LocalInvocation{database_path:db.into(),trusted_git:None,trusted_evidence_root:None,github_bindings:None,github_delivery_bindings:None,local_verified_merge:false,trusted_resources_file:None,action:Action::Provision(LocalHuman{id:id.clone(),issuer:issuer.clone(),subject:subject.clone(),display_name:display.clone()})}
        }
        [command,db,id,issuer,subject,display] if command=="provision-executor"=>{
            if env::var("CO_PARTNER_LOCAL_OPERATOR").as_deref()!=Ok("1"){return Err("Explicit trusted local operator profile required.".into());}
            LocalInvocation{database_path:db.into(),trusted_git:None,trusted_evidence_root:None,github_bindings:None,github_delivery_bindings:None,local_verified_merge:false,trusted_resources_file:None,action:Action::ProvisionExecutor(LocalExecutor{id:id.clone(),issuer:issuer.clone(),subject:subject.clone(),display_name:display.clone()})}
        }
        [command,db] if command=="serve-stdio"=>{
            if env::var("CO_PARTNER_LOCAL_STDIO").as_deref()!=Ok("1"){return Err("Explicit trusted local stdio profile required.".into());}
            let principal_id=env::var("CO_PARTNER_PRINCIPAL_ID").map_err(|_|"Missing provisioned principal ID.")?;
            let global_admin=match env::var("CO_PARTNER_LOCAL_ADMIN").as_deref(){Ok("1")=>true,Ok("0")|Err(_)=>false,_=>return Err("Invalid local admin setting.".into())};
            LocalInvocation{database_path:db.into(),trusted_git:None,trusted_evidence_root:None,github_bindings:None,github_delivery_bindings:None,local_verified_merge:false,trusted_resources_file:None,action:Action::Serve(LocalIdentity{principal_id,global_admin})}
        }
        [command,db] if command=="serve-http"=>{
            LocalInvocation{database_path:db.into(),trusted_git:None,trusted_evidence_root:None,github_bindings:None,github_delivery_bindings:None,local_verified_merge:false,trusted_resources_file:None,action:Action::ServeHttp(Box::new(HttpConfig::from_env()?))}
        }
        _=>return Err("Usage: co-partner provision-human/provision-executor <db-file> <uuid> <issuer> <subject> <display> | serve-stdio/serve-http <db-file>".into()),
    };
    if !invocation.database_path.is_absolute() {
        return Err("Use an explicit absolute local SQLite database path.".into());
    }
    invocation.trusted_git = match (
        env::var("CO_PARTNER_TRUSTED_GIT_URL"),
        env::var("CO_PARTNER_TRUSTED_GIT_CHECKOUT"),
    ) {
        (Ok(repo), Ok(path)) if !repo.is_empty() && !path.is_empty() => {
            Some((repo, PathBuf::from(path)))
        }
        (Err(env::VarError::NotPresent), Err(env::VarError::NotPresent)) => None,
        _ => {
            return Err(
                "Trusted Git configuration requires both URL and canonical local checkout.".into(),
            )
        }
    };
    invocation.trusted_evidence_root = match env::var("CO_PARTNER_TRUSTED_EVIDENCE_ROOT") {
        Ok(path) if !path.is_empty() => Some(PathBuf::from(path)),
        Err(env::VarError::NotPresent) => None,
        _ => return Err("Trusted evidence root configuration is invalid.".into()),
    };
    invocation.github_bindings = match env::var("CO_PARTNER_GITHUB_BINDINGS_FILE") {
        Ok(path) if !path.is_empty() => Some(PathBuf::from(path)),
        Err(env::VarError::NotPresent) => None,
        _ => return Err("Invalid trusted GitHub provider configuration.".into()),
    };
    if invocation.github_bindings.is_some() && invocation.trusted_evidence_root.is_some() {
        return Err("Choose one trusted external evidence manager for this deployment.".into());
    }
    invocation.github_delivery_bindings = match env::var("CO_PARTNER_GITHUB_DELIVERY_BINDINGS_FILE")
    {
        Ok(path) if !path.is_empty() => Some(PathBuf::from(path)),
        Err(env::VarError::NotPresent) => None,
        _ => return Err("Invalid trusted GitHub delivery provider configuration.".into()),
    };
    invocation.local_verified_merge = match env::var("CO_PARTNER_LOCAL_VERIFIED_MERGE").as_deref() {
        Ok("1") => true,
        Ok("0") | Err(_) => false,
        _ => return Err("Invalid local merge authority configuration.".into()),
    };
    if invocation.local_verified_merge
        && (invocation.trusted_git.is_none() || invocation.github_delivery_bindings.is_some())
    {
        return Err("Choose one trusted delivery authority.".into());
    }
    invocation.trusted_resources_file = match env::var("CO_PARTNER_TRUSTED_RESOURCES_FILE") {
        Ok(path) if !path.is_empty() => Some(PathBuf::from(path)),
        Err(env::VarError::NotPresent) => None,
        _ => return Err("Invalid trusted global resource registry.".into()),
    };
    Ok(invocation)
}
/// Execute the selected local entry use case through Service.
pub async fn run_local(invocation: LocalInvocation, service: ControlService) -> Result<(), String> {
    match invocation.action {
        Action::Provision(human) => service
            .provision_local_human(human)
            .await
            .map_err(|_| "Trusted provisioning was rejected.".into()),
        Action::ProvisionExecutor(executor) => service
            .provision_local_executor(executor)
            .await
            .map_err(|_| "Trusted executor provisioning was rejected.".into()),
        Action::Serve(identity) => serve_stdio(service, identity).await,
        Action::ServeHttp(config) => serve_http(service, *config).await,
    }
}
