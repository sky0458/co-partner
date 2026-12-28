use super::*;
pub(super) async fn identity_mutation(
    State(d): State<Desk>,
    Extension(auth): Extension<HttpAuthorization>,
    h: HeaderMap,
    Json(cmd): Json<crate::contracts::web_admin::IdentityEnvelope>,
) -> Response {
    if !native_site(&d, &h)
        || !from_site(&d, &h)
        || !auth.actor.global_admin
        || auth.actor.web_session_id.is_none()
        || !still_authorized(&d.http.service, &auth).await
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Some(token) = auth.credential.as_deref() else {
        return StatusCode::FORBIDDEN.into_response();
    };
    match d.http.service.identity.identity_mutate(token, cmd).await {
        Ok(v) => management_response(Json(v).into_response()),
        Err(e) => management_error(e),
    }
}
pub(super) async fn history_access(d: &Desk, auth: &HttpAuthorization, h: &HeaderMap) -> bool {
    if !native_site(d, h)
        || !from_site(d, h)
        || !auth.actor.global_admin
        || auth.actor.web_session_id.is_none()
        || !still_authorized(&d.http.service, auth).await
    {
        return false;
    }
    let Some(token) = auth.credential.as_deref() else {
        return false;
    };
    d.http
        .service
        .identity
        .workbench_identity(token)
        .await
        .as_deref()
        == Ok(auth.actor.principal_id.as_str())
}
pub(super) async fn history_preview(
    State(d): State<Desk>,
    Extension(auth): Extension<HttpAuthorization>,
    h: HeaderMap,
    Json(input): Json<crate::contracts::history::HistoryBatch>,
) -> Response {
    if !history_access(&d, &auth, &h).await {
        return StatusCode::FORBIDDEN.into_response();
    }
    match d
        .http
        .service
        .history
        .history_preview(&auth.actor, input)
        .await
    {
        Ok(v) => management_response(Json(v).into_response()),
        Err(e) => management_response(business_failure(e)),
    }
}
pub(super) async fn history_commit(
    State(d): State<Desk>,
    Extension(auth): Extension<HttpAuthorization>,
    h: HeaderMap,
    Json(input): Json<crate::contracts::history::HistoryCommit>,
) -> Response {
    if !history_access(&d, &auth, &h).await {
        return StatusCode::FORBIDDEN.into_response();
    }
    match d
        .http
        .service
        .history
        .history_commit(&auth.actor, input)
        .await
    {
        Ok(v) => management_response(Json(v).into_response()),
        Err(e) => management_response(business_failure(e)),
    }
}
pub(super) async fn history_archive(
    State(d): State<Desk>,
    Extension(auth): Extension<HttpAuthorization>,
    h: HeaderMap,
    Json(input): Json<crate::contracts::history::HistoryArchive>,
) -> Response {
    if !history_access(&d, &auth, &h).await {
        return StatusCode::FORBIDDEN.into_response();
    }
    match d
        .http
        .service
        .history
        .history_archive(&auth.actor, input)
        .await
    {
        Ok(v) => management_response(Json(v).into_response()),
        Err(e) => management_response(business_failure(e)),
    }
}
pub(super) async fn business_mutation(
    State(d): State<Desk>,
    Extension(auth): Extension<HttpAuthorization>,
    h: HeaderMap,
    Json(cmd): Json<crate::contracts::web_admin::BusinessMutation>,
) -> Response {
    if !native_site(&d, &h)
        || !from_site(&d, &h)
        || auth.actor.web_session_id.is_none()
        || auth.credential.is_none()
        || !still_authorized(&d.http.service, &auth).await
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Some(token) = auth.credential.as_deref() else {
        return StatusCode::FORBIDDEN.into_response();
    };
    if d.http
        .service
        .identity
        .workbench_identity(token)
        .await
        .as_deref()
        != Ok(auth.actor.principal_id.as_str())
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    // Domain independently verifies principal kind, current project role, CAS and business invariants.
    match web_business(&d.http.service, &auth.actor, cmd).await {
        Ok(v) => management_response(Json(v).into_response()),
        Err(e) => management_response(business_failure(e)),
    }
}

use crate::contracts::v1::{ControlError, ControlResult, ErrorCode};
async fn web_business(
    services: &Services,
    actor: &AuthContext,
    cmd: crate::contracts::web_admin::BusinessMutation,
) -> ControlResult<serde_json::Value> {
    use crate::contracts::web_admin::BusinessMutation::*;
    macro_rules! result {
        ($component:ident,$method:ident,$input:expr) => {
            serde_json::to_value(services.$component.$method(actor, $input).await?.result).map_err(
                |_| ControlError {
                    code: ErrorCode::InternalError,
                    message: "Result encoding failed.".into(),
                    retryable: false,
                    details: Default::default(),
                },
            )
        };
    }
    match cmd {
        ProjectCreate(v) => result!(project, project_register, v),
        ProjectRename(v) => result!(project, web_project_rename, v),
        ProjectPolicy(v) => result!(project, project_policy_update, v),
        ProjectEnabled(v) => result!(project, project_set_enabled, v),
        MemberSet(v) => result!(project, project_member_set, v),
        ExecutorRegister(v) => result!(project, executor_register, v),
        PrincipalDisable(v) => result!(identity, web_disable_principal, v),
        RequirementCreate(v) => result!(requirement, requirement_create, v),
        RequirementUpdate(v) => result!(requirement, requirement_update, v),
        RequirementArchive(v) => result!(requirement, web_requirement_archive, v),
        RequirementCloseExternal(v) => result!(requirement, requirement_close_external, v),
        RequirementActivate(v) => result!(requirement, requirement_activate, v),
        RunPause(v) => result!(run, requirement_pause, v),
        RunResume(v) => result!(run, requirement_resume, v),
        RunCancel(v) => result!(run, requirement_cancel, v),
        WorkPause(v) => result!(work, work_item_pause, v),
        WorkResume(v) => result!(work, work_item_resume, v),
        WorkCancel(v) => result!(work, work_item_cancel, v),
        DecisionResolve(v) => result!(decision, decision_resolve, v),
        Reconcile(v) => result!(execution, execution_reconcile, v),
        EvidenceAttest(v) => result!(evidence, evidence_attest, v),
        EvidenceVerify(v) => result!(evidence, evidence_verify, v),
        DeliveryPrepare(v) => result!(delivery, delivery_prepare, v),
        DeliveryConfirm(v) => result!(delivery, delivery_confirm, v),
    }
}
