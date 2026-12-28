#![cfg(target_os = "linux")]
//! Real file-backed SQLite behavior by business area.
use co_partner::contracts::v1::*;
use co_partner::domain::DomainConfig;
use co_partner::repository::*;
use serde_json::json;
use std::sync::Arc;
use tempfile::TempDir;

fn private_test_dir() -> tempfile::TempDir {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir()
            .unwrap()
    }
    #[cfg(not(unix))]
    tempfile::tempdir().unwrap()
}

const ADMIN: &str = "00000000-0000-4000-8000-000000000001";
const OWNER: &str = "00000000-0000-4000-8000-000000000002";
const STRANGER: &str = "00000000-0000-4000-8000-000000000003";
fn auth(id: &str, admin: bool) -> AuthContext {
    AuthContext {
        principal_id: id.into(),
        global_admin: admin,
        request_id: "test-request".into(),
        web_session_id: None,
    }
}
fn key(number: u32) -> String {
    format!("test-key-{number:020}")
}
fn project_command(number: u32) -> ProjectRegister {
    serde_json::from_value(json!({
        "idempotency_key":key(number), "slug":format!("project-{number}"), "name":"测试项目",
        "repository_url":"https://github.com/example/test", "target_ref":"refs/heads/main",
        "owner_principal_id": OWNER,
        "policy": {
            "allowed_engines":["test-engine"],"allowed_capabilities":["develop","validate","review"],
            "allowed_paths":["**"],"max_parallel_executions":3,"max_attempts_per_phase":3,
            "max_failed_attempts_per_item":10,
            "lease":{"default_seconds":300,"min_seconds":60,"max_seconds":900,"hard_deadline_seconds":3600},
            "retry":{"base_seconds":10,"max_seconds":300,"max_reconciliation_seconds":1800},
            "validation":{"required":[{"check_key":"test","kind":"TEST","allowed_sources":["trusted-validator"]}]},
            "review":{"min_distinct_approvals":1,"blocking_severities":["BLOCKER","HIGH"],"independent":true},
            "delivery":{"allowed_modes":["MANUAL_ACCEPT"],"require_owner_authorization":true},
            "resource_policy":{"require_isolated_worktree":true,"exclusive_keys":[]}
        }
    })).unwrap()
}
fn requirement_command(project_id: &str, number: u32) -> RequirementCreate {
    serde_json::from_value(json!({
        "project_id": project_id, "idempotency_key": key(number),
        "external_ref":format!("REQ-{number}"),"title":"需求标题",
        "body_markdown":"# 需求\n必须保存原始内容。",
        "acceptance_criteria":[{"id":"criterion-1","text":"重启后可读取"}],
        "references":[], "priority":50
    }))
    .unwrap()
}
async fn fixture() -> (TempDir, SqliteRepository, DomainConfig) {
    let dir = private_test_dir();
    let store = SqliteRepository::open(&dir.path().join("test.db"))
        .await
        .unwrap();
    for (id, subject) in [(ADMIN, "admin"), (OWNER, "owner"), (STRANGER, "stranger")] {
        store
            .provision_human(id, "test-issuer", subject, subject)
            .await
            .unwrap();
    }
    let domain = DomainConfig::new(Arc::new(store.clone()));
    (dir, store, domain)
}
mod activation;
mod base;
mod claim;
mod draft;
mod lifecycle;
mod membership;
mod observer;
mod policies;
mod project;
mod report;
mod revocation;
mod workspace;
