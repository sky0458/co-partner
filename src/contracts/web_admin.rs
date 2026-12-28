//! Management contracts; browser credentials and one-time secrets never derive Debug.
use crate::contracts::v1::*;
use serde::{Deserialize, Serialize};
#[derive(Serialize)]
pub struct SetupStatus {
    pub initialized: bool,
    pub available: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WebEnrollment {
    pub code: String,
    pub csrf: String,
    pub login: String,
    pub display: String,
    pub password: String,
}
#[derive(Serialize)]
pub struct WebEnrollmentReceipt {
    pub principal_id: String,
    pub login: String,
    pub display_name: String,
    pub recovery_code: String,
    pub credential_checkpoint: String,
}
#[derive(Deserialize, Serialize)]
#[serde(tag = "action", rename_all = "camelCase", deny_unknown_fields)]
pub enum IdentityMutation {
    CreateExecutor {
        display: String,
    },
    Rename {
        id: String,
        display: String,
    },
    InviteClient {
        actor_id: String,
        read_only: bool,
    },
    RevokeClientInvitation {
        id: String,
    },
    DisableClient {
        id: String,
    },
    CreateKey {
        client_id: String,
        label: String,
        expires_sec: Option<i64>,
    },
    RotateKey {
        client_id: String,
        id: String,
        label: String,
        expires_sec: Option<i64>,
        #[serde(default)]
        grace_seconds: Option<i64>,
    },
    RevokeKey {
        client_id: String,
        id: String,
    },
    DeleteKey {
        client_id: String,
        id: String,
    },
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectRename {
    pub project_id: String,
    pub expected_revision: String,
    pub idempotency_key: String,
    pub name: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArchiveRequirement {
    pub project_id: String,
    pub requirement_id: String,
    pub expected_revision: String,
    pub idempotency_key: String,
    pub archived: bool,
    pub reason: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DisablePrincipal {
    pub principal_id: String,
    pub idempotency_key: String,
    pub reason: String,
}
#[derive(Deserialize)]
#[serde(
    tag = "action",
    content = "input",
    rename_all = "camelCase",
    deny_unknown_fields
)]
pub enum BusinessMutation {
    ProjectCreate(ProjectRegister),
    ProjectRename(ProjectRename),
    ProjectPolicy(ProjectPolicyUpdate),
    ProjectEnabled(ProjectSetEnabled),
    MemberSet(ProjectMemberSet),
    ExecutorRegister(ExecutorRegister),
    PrincipalDisable(DisablePrincipal),
    RequirementCreate(RequirementCreate),
    RequirementUpdate(RequirementUpdate),
    RequirementArchive(ArchiveRequirement),
    RequirementCloseExternal(RequirementCloseExternal),
    RequirementActivate(RequirementActivate),
    RunPause(RunControl),
    RunResume(RunControl),
    RunCancel(RunControl),
    WorkPause(WorkControl),
    WorkResume(WorkControl),
    WorkCancel(WorkControl),
    DecisionResolve(DecisionResolve),
    Reconcile(ExecutionReconcile),
    EvidenceAttest(EvidenceAttest),
    EvidenceVerify(EvidenceVerify),
    DeliveryPrepare(DeliveryPrepare),
    DeliveryConfirm(DeliveryConfirm),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IdentityEnvelope {
    pub operation_id: String,
    pub command: IdentityMutation,
}
