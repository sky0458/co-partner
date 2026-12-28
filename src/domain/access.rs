use super::*;
pub(super) async fn authenticate(
    tx: &mut SqliteTransaction,
    actor: &AuthContext,
) -> ControlResult<()> {
    if !canonical_uuid(&actor.principal_id)
        || !tx
            .principal(&actor.principal_id)
            .await?
            .is_some_and(|p| p.enabled)
    {
        return Err(error(
            ErrorCode::AuthenticationRequired,
            "An enabled authenticated principal is required.",
        ));
    }
    if let Some(sid) = actor.web_session_id.as_deref() {
        let now = Utc::now().timestamp();
        if !tx
            .web_session_current(sid, &actor.principal_id, actor.global_admin, now)
            .await?
        {
            return Err(error(
                ErrorCode::AuthenticationRequired,
                "The browser session is no longer active.",
            ));
        }
    }
    Ok(())
}
pub(super) async fn authorize(
    tx: &mut SqliteTransaction,
    actor: &AuthContext,
    project: &str,
    permitted: &[&str],
) -> ControlResult<()> {
    authenticate(tx, actor).await?;
    if !canonical_uuid(project) {
        return Err(not_found());
    }
    let roles = tx.roles(project, &actor.principal_id).await?;
    if roles.is_empty() {
        return Err(not_found());
    }
    if !permitted.is_empty() && !roles.iter().any(|role| permitted.contains(&role.as_str())) {
        return Err(error(
            ErrorCode::Forbidden,
            "The project role does not permit this operation.",
        ));
    }
    Ok(())
}

pub(super) async fn authorize_execution_owner(
    tx: &mut SqliteTransaction,
    actor: &AuthContext,
    execution: &ExecutionRow,
) -> ControlResult<()> {
    if execution.principal_id != actor.principal_id {
        return Err(not_found());
    }
    authorize(tx, actor, &execution.project_id, &[]).await?;
    let item = tx
        .work_row(&execution.project_id, &execution.work_item_id)
        .await?
        .ok_or_else(not_found)?;
    let run = tx
        .run_by_id(&execution.project_id, &item.run_id)
        .await?
        .ok_or_else(not_found)?;
    let project = tx
        .project(&execution.project_id)
        .await?
        .ok_or_else(not_found)?;
    let frozen = policy_dto(
        &tx.policy(&project.id, run.policy_version)
            .await?
            .ok_or_else(internal)?,
    )?
    .policy;
    let current = policy_dto(
        &tx.policy(&project.id, project.policy_version)
            .await?
            .ok_or_else(internal)?,
    )?
    .policy;
    let roles = tx.roles(&project.id, &actor.principal_id).await?;
    if !phase_authorized(&roles, &execution.phase, &frozen, &current)
        || (item.phase == execution.phase
            && !independence_ok(tx, &item, &actor.principal_id, &frozen, &current).await?)
    {
        return Err(error(
            ErrorCode::Forbidden,
            "The current project policy does not permit this execution.",
        ));
    }
    Ok(())
}
pub(super) async fn native_owner_required(
    identity: Option<&crate::repository::LocalIdentityStore>,
    tx: &mut SqliteTransaction,
) -> ControlResult<bool> {
    Ok(identity.is_some() || tx.web_native_initialized().await?)
}

// A concurrently demoted native administrator cannot use a previously
// authenticated admin flag to cross a later serialized domain write.
// A missing account is never authority in an initialized deployment.
pub(super) async fn current_global_admin(
    identity: Option<&crate::repository::LocalIdentityStore>,
    tx: &mut SqliteTransaction,
    actor: &AuthContext,
) -> ControlResult<bool> {
    if !actor.global_admin {
        return Ok(false);
    }
    if let Some(native) = identity.as_ref() {
        return Ok(tx
            .native_admin_current(&actor.principal_id, &native.profile().issuer)
            .await?
            == Some(true));
    }
    Ok(true)
}
