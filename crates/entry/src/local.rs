//! Explicit trusted-operating-system local process profile. No remote authentication claims.
use crate::mcp::{serve_http, serve_stdio, HttpConfig, LocalIdentity};
use co_partner_contracts::v1::{LocalExecutor, LocalHuman};
use co_partner_service::ControlService;
use std::{env, path::PathBuf};

enum Action {
    Provision(LocalHuman),
    Native(Vec<String>),
    ProvisionExecutor(LocalExecutor),
    Serve(LocalIdentity),
    ServeHttp(Box<HttpConfig>),
}
/// Local entry invocation; composition root only reads the database path to wire dependencies.
pub struct LocalInvocation {
    pub database_path: PathBuf,
    pub native_oauth_bootstrap: bool,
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
            LocalInvocation{native_oauth_bootstrap:false,database_path:db.into(),trusted_git:None,trusted_evidence_root:None,github_bindings:None,github_delivery_bindings:None,local_verified_merge:false,trusted_resources_file:None,action:Action::Provision(LocalHuman{id:id.clone(),issuer:issuer.clone(),subject:subject.clone(),display_name:display.clone()})}
        }
        [command,db,id,issuer,subject,display] if command=="provision-executor"=>{
            if env::var("CO_PARTNER_LOCAL_OPERATOR").as_deref()!=Ok("1"){return Err("Explicit trusted local operator profile required.".into());}
            LocalInvocation{native_oauth_bootstrap:false,database_path:db.into(),trusted_git:None,trusted_evidence_root:None,github_bindings:None,github_delivery_bindings:None,local_verified_merge:false,trusted_resources_file:None,action:Action::ProvisionExecutor(LocalExecutor{id:id.clone(),issuer:issuer.clone(),subject:subject.clone(),display_name:display.clone()})}
        }
        [command,db] if command=="serve-stdio"=>{
            if env::var("CO_PARTNER_LOCAL_STDIO").as_deref()!=Ok("1"){return Err("Explicit trusted local stdio profile required.".into());}
            let principal_id=env::var("CO_PARTNER_PRINCIPAL_ID").map_err(|_|"Missing provisioned principal ID.")?;
            let global_admin=match env::var("CO_PARTNER_LOCAL_ADMIN").as_deref(){Ok("1")=>true,Ok("0")|Err(_)=>false,_=>return Err("Invalid local admin setting.".into())};
            LocalInvocation{native_oauth_bootstrap:false,database_path:db.into(),trusted_git:None,trusted_evidence_root:None,github_bindings:None,github_delivery_bindings:None,local_verified_merge:false,trusted_resources_file:None,action:Action::Serve(LocalIdentity{principal_id,global_admin})}
        }
        [command,db,rest @ ..] if command.starts_with("oauth-")=>{
            use std::io::IsTerminal;
            if env::var("CO_PARTNER_LOCAL_OPERATOR").as_deref()!=Ok("1") || !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() || env::var_os("CO_PARTNER_NATIVE_OAUTH_ORIGIN").is_none() {return Err("Native OAuth management requires a trusted local operator, configured origin and interactive private TTY.".into());}
            let mut values=vec![command.clone()];values.extend(rest.iter().cloned());
            LocalInvocation{native_oauth_bootstrap:command=="oauth-init"||command=="oauth-setup-issue",database_path:db.into(),trusted_git:None,trusted_evidence_root:None,github_bindings:None,github_delivery_bindings:None,local_verified_merge:false,trusted_resources_file:None,action:Action::Native(values)}
        }
        [command,db] if command=="serve-http"=>{
            LocalInvocation{native_oauth_bootstrap:false,database_path:db.into(),trusted_git:None,trusted_evidence_root:None,github_bindings:None,github_delivery_bindings:None,local_verified_merge:false,trusted_resources_file:None,action:Action::ServeHttp(Box::new(HttpConfig::from_env()?))}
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
        Action::Native(args) => native_command(&service, &args).await,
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

/// Privileged governance is OS-local only, with visible exact binding confirmation and no
/// password/secret argv, remote endpoint, automatic owner selection or existing-binding reset.
async fn native_command(service: &ControlService, args: &[String]) -> Result<(), String> {
    use co_partner_contracts::native_oauth::*;
    use std::io::{self, Write};
    use zeroize::Zeroizing;
    fn confirm(expected: &str) -> Result<(), String> {
        println!("Type exactly {expected} to confirm the inspected local action.");
        io::stdout().flush().map_err(|_| "Terminal unavailable.")?;
        let mut line = String::new();
        io::stdin()
            .read_line(&mut line)
            .map_err(|_| "Terminal unavailable.")?;
        if line.trim_end() != expected {
            return Err("No change; confirmation did not match.".into());
        }
        Ok(())
    }
    fn password() -> Result<String, String> {
        let first = Zeroizing::new(
            rpassword::prompt_password("New account password (minimum 14 characters): ")
                .map_err(|_| "Password input unavailable.")?,
        );
        let second = Zeroizing::new(
            rpassword::prompt_password("Repeat new account password: ")
                .map_err(|_| "Password input unavailable.")?,
        );
        if first.as_str() != second.as_str() || !(14..=256).contains(&first.len()) {
            return Err("Passwords did not match or length is invalid.".into());
        }
        Ok(first.to_string())
    }
    fn show_recovery(receipt: NativeEnrollmentReceipt) -> Result<(), String> {
        let secret = Zeroizing::new(
            receipt
                .recovery_code
                .ok_or("No recovery credential generated.")?,
        );
        println!(
            "Credential checkpoint (non-secret, retain in independently current audit): {}",
            receipt.credential_checkpoint
        );
        println!(
            "Recovery credential (shown once on this private terminal; save separately): {}",
            secret.as_str()
        );
        Ok(())
    }
    let bad = |_: OAuthError| {
        "Native OAuth request rejected; no authority was assumed or credential printed.".to_owned()
    };
    match args {
        [cmd] if cmd=="oauth-setup-issue"=>{
            if env::var("CO_PARTNER_NATIVE_ONLY").as_deref()!=Ok("1"){return Err("Web first-run setup is allowed only in explicit native-only mode.".into())}
            let p=service.federated_profile().ok_or("Missing configured native origin.")?;
            println!("Issue/rotate a single-use ten-minute setup authorization for the verified empty database and exact HTTPS origin {}. It cannot reopen an initialized instance.",p.issuer);
            confirm("ISSUE WEB SETUP")?;
            let code=service.issue_web_setup().await.map_err(bad)?;
            println!("Private setup authorization (one-time, ten minutes, do not paste into chat): {code}");
            println!("Open the exact HTTPS homepage and enter it privately in the initialization form.");
        }
        [cmd] if cmd=="oauth-init"=>{
            let p=service.federated_profile().ok_or("Missing configured native origin.")?;
            println!("Initialize an empty native authorization configuration at {}; no users or project rights will be created.",p.issuer);
            confirm("INITIALIZE NATIVE OAUTH")?;service.oauth_initialize().await.map_err(bad)?;
            println!("Native OAuth initialized; explicitly enroll the actual local administrator next.");
        }
        [cmd,login,display] if cmd=="oauth-enroll-admin"||cmd=="oauth-enroll-human"=>{
            let admin=cmd=="oauth-enroll-admin";println!("New independent HUMAN login {login}, display {display}; global admin {admin}, no inherited project rights.");
            confirm(&format!("ENROLL {login}"))?;
            let receipt=service.oauth_enroll(LocalNativeAccount{login:login.clone(),display:display.clone(),password:password()?,bind_owner:None,admin}).await.map_err(bad)?;
            println!("Principal UUID: {}",receipt.principal_id);
            show_recovery(receipt)?;
        }
        [cmd,id,login] if cmd=="oauth-recover-owner"=>{
            let preview=service.oauth_owner_preview(id).await.map_err(bad)?;
            println!("Review the real existing owner identity and active project roles before binding. Nothing is transferred to a different principal. Original issuer/sub and roles are unchanged. Do not proceed unless you have independently verified this is the human who will privately enroll their own credential.
{}",serde_json::to_string_pretty(&preview).map_err(|_|"Could not render binding.")?);
            confirm(&format!("BIND OWNER {id} AS {login}"))?;
            let display=preview.display_name.clone();
            let receipt=service.oauth_enroll(LocalNativeAccount{login:login.clone(),display,password:password()?,bind_owner:Some(preview),admin:false}).await.map_err(bad)?;
            println!("Existing verified owner bound without changing roles: {}",receipt.principal_id);
            show_recovery(receipt)?;
        }
        [cmd,id,redirect,grantor,actor] if cmd=="oauth-register-public" || cmd=="oauth-register-confidential"=>{
            println!("Register {id} for exact callback {redirect}, verified human grantor {grantor}, independently enrolled EXECUTOR {actor}. Project roles are not granted.");
            confirm(&format!("REGISTER {id}"))?;
            let secret=service.oauth_register_client(LocalNativeClient{client_id:id.clone(),redirect_uri:Some(redirect.clone()),grantor_id:Some(grantor.clone()),actor_id:actor.clone(),client_type:if cmd=="oauth-register-public"{"PUBLIC"}else{"CONFIDENTIAL"}.into()}).await.map_err(bad)?;
            if let Some(s)=secret{println!("Private client secret (shown once on this local terminal; store securely): {s}");}
        }
        [cmd,id,actor] if cmd=="oauth-register-service"=>{
            println!("Register machine client {id} as the separately provisioned EXECUTOR {actor}; no administrator or human-review rights.");
            confirm(&format!("REGISTER {id}"))?;
            let s=service.oauth_register_client(LocalNativeClient{client_id:id.clone(),redirect_uri:None,grantor_id:None,actor_id:actor.clone(),client_type:"SERVICE".into()}).await.map_err(bad)?;
            println!("Private client secret (shown once on this local terminal; store securely): {}",s.ok_or("No client secret generated.")?);
        }
        [cmd,id,redirect,person] if cmd=="oauth-register-human-console"=>{
            println!("Register a personally operated local loopback console for the already enrolled human {person}. Do not grant this client to an agent or share its tokens. Exact callback: {redirect}");
            confirm(&format!("REGISTER HUMAN CONSOLE {id}"))?;
            service.oauth_register_client(LocalNativeClient{client_id:id.clone(),redirect_uri:Some(redirect.clone()),grantor_id:Some(person.clone()),actor_id:person.clone(),client_type:"HUMAN_CONSOLE".into()}).await.map_err(bad)?;
        }
        [cmd,login] if cmd=="oauth-account-checkpoint"=>{
            println!("{}",serde_json::to_string_pretty(&service.oauth_account_checkpoint(login).await.map_err(bad)?).map_err(|_|"Could not render credential checkpoint.")?);
        }
        [cmd,login] if cmd=="oauth-change-password"||cmd=="oauth-recover-login"=>{
            let recover=cmd=="oauth-recover-login";
            let preview=service.oauth_account_preview(login,recover).await.map_err(bad)?;
            println!("Verify this is the exact, already registered human. Principal, issuer, subject, admin status and project roles will not change. All existing native grants will be revoked.\n{}",serde_json::to_string_pretty(&preview).map_err(|_|"Could not render account.")?);
            if recover {confirm(&format!("RECOVER LOGIN {login} FOR {}",preview.principal_id))?;}else{confirm(&format!("CHANGE PASSWORD {login}"))?;}
            let restore_checkpoint=if preview.restore_locked{
                println!("The old restored checkpoint is deliberately not displayed. Compare the latest separately retained trusted credential/audit checkpoint first; do not use a checkpoint from the restored copy, and do not proceed if the current witness is missing.");
                print!("Latest independently verified credential checkpoint: ");io::stdout().flush().map_err(|_|"Terminal unavailable.")?;
                let mut line=String::new();io::stdin().read_line(&mut line).map_err(|_|"Terminal unavailable.")?;
                Some(line.trim().to_owned())
            }else{None};
            let prompt=if recover{"Current one-time recovery credential: "}else{"Current account password: "};
            let proof=Zeroizing::new(rpassword::prompt_password(prompt).map_err(|_|"Private credential input unavailable.")?);
            let receipt=service.oauth_rotate_local(LocalPasswordChange{expected:preview,proof:proof.to_string(),new_password:password()?,recovering:recover,restore_checkpoint}).await.map_err(bad)?;
            println!("Native login changed, old grants revoked; unchanged principal UUID: {}",receipt.principal_id);
            show_recovery(receipt)?;
        }
        [cmd,login] if cmd=="oauth-disable-login"=>{
            println!("Disable this native login and revoke its grants and unused invitations. Existing project roles and legacy login remain unchanged. In native-only or Web-initialized databases the last usable administrator or project OWNER cannot be disabled. Verify the actual admin/OWNER has an independently stored recovery credential before proceeding. Recovery requires that credential and verified identity, never just operator authority.");
            confirm(&format!("DISABLE LOGIN {login}"))?;
            service.oauth_disable_login(login).await.map_err(bad)?;
        }
        [cmd,id] if cmd=="oauth-disable-client"=>{
            println!("Disable this specific client and revoke all of its grants. Other clients and old Dot remain unchanged.");
            confirm(&format!("DISABLE CLIENT {id}"))?;
            service.oauth_disable_client(id).await.map_err(bad)?;
        }
        [cmd] if cmd=="oauth-invalidate-grants"=>{
            println!("Invalidate all native grants, lock all native logins and disable all non-workbench registrations after a restore. Compare the latest trusted audit and verify the current actual user recovery credentials before restoring individual admin/OWNER logins. Legacy access is unchanged. Keep native ingress isolated until this completes.");
            confirm("INVALIDATE ALL NATIVE GRANTS AND LOGINS")?;service.oauth_reset_grants().await.map_err(bad)?;
        }
        _=>return Err("Native commands: oauth-setup-issue DB | oauth-init DB | oauth-enroll-admin/human DB LOGIN DISPLAY | oauth-recover-owner DB OWNER_UUID LOGIN | oauth-register-public/confidential DB CLIENT REDIRECT HUMAN_UUID EXECUTOR_UUID | oauth-register-service DB CLIENT EXECUTOR_UUID | oauth-register-human-console DB CLIENT REDIRECT HUMAN_UUID | oauth-account-checkpoint DB LOGIN | oauth-change-password DB LOGIN | oauth-recover-login DB LOGIN | oauth-disable-client DB CLIENT | oauth-disable-login DB LOGIN | oauth-invalidate-grants DB".into())
    };
    Ok(())
}
