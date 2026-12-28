use super::*;
pub(super) async fn claim_profile(
    tx: &mut SqliteTransaction,
    actor: &AuthContext,
    project: &str,
) -> ControlResult<ExecutorProfileRow> {
    authorize(tx, actor, project, &["DEVELOPER", "VALIDATOR", "REVIEWER"]).await?;
    let principal = tx
        .principal(&actor.principal_id)
        .await?
        .filter(|p| p.enabled && matches!(p.kind.as_str(), "HUMAN" | "EXECUTOR"))
        .ok_or_else(|| error(ErrorCode::Forbidden, "A registered actor is required."))?;
    tx.executor_profile(&principal.id)
        .await?
        .filter(|p| p.enabled && (p.engine == HUMAN_REVIEW) == (principal.kind == "HUMAN"))
        .ok_or_else(|| {
            error(
                ErrorCode::Forbidden,
                "An enabled executor profile is required.",
            )
        })
}
pub(super) fn phase_name(phase: WorkPhase) -> &'static str {
    match phase {
        WorkPhase::Develop => "DEVELOP",
        WorkPhase::Validate => "VALIDATE",
        WorkPhase::Review => "REVIEW",
        WorkPhase::Deliver => "DELIVER",
    }
}
pub(super) fn phase_role(phase: &str) -> Option<&'static str> {
    match phase {
        "DEVELOP" => Some("DEVELOPER"),
        "VALIDATE" => Some("VALIDATOR"),
        "REVIEW" => Some("REVIEWER"),
        _ => None,
    }
}
pub(super) fn claim_position(row: &WorkRow) -> ClaimPosition {
    ClaimPosition {
        priority: row.priority,
        available_at_ms: row.available_at_ms,
        created_at_ms: row.created_at_ms,
        id: row.id.clone(),
    }
}
pub(super) fn validate_claim_input(
    input: &WorkItemClaim,
    profile: &ExecutorProfileRow,
) -> ControlResult<()> {
    if input
        .work_item_id
        .as_ref()
        .is_some_and(|id| !canonical_uuid(id))
    {
        return Err(not_found());
    }
    if input.phase == Some(WorkPhase::Deliver) {
        return Err(invalid("phase"));
    }
    if let Some(requested) = &input.capabilities {
        let registered: Vec<String> =
            serde_json::from_str(&profile.capabilities_json).map_err(|_| internal())?;
        if requested.len() > 100
            || has_duplicates(requested)
            || requested.iter().any(|c| !registered.contains(c))
        {
            return Err(error(
                ErrorCode::Forbidden,
                "Capability restriction cannot add privileges.",
            ));
        }
    }
    Ok(())
}
pub(super) fn required_for_phase(item: &WorkRow) -> ControlResult<Vec<String>> {
    if let Some(raw) = &item.phase_required_capabilities_json {
        let cap: PhaseCapabilities = serde_json::from_str(raw).map_err(|_| internal())?;
        return match item.phase.as_str() {
            "DEVELOP" => Ok(cap.develop),
            "VALIDATE" => Ok(cap.validate),
            "REVIEW" => Ok(cap.review),
            "DELIVER" => Ok(cap.deliver),
            _ => Err(internal()),
        };
    }
    serde_json::from_str(&item.required_capabilities_json).map_err(|_| internal())
}
pub(super) fn claim_security(
    resources_manager: Option<&TrustedResourceManager>,
    item: &WorkRow,
    profile: &ExecutorProfileRow,
    frozen: &Policy,
    current: &Policy,
    input: &WorkItemClaim,
) -> ControlResult<Option<Vec<String>>> {
    if (profile.engine == HUMAN_REVIEW && item.phase != "REVIEW")
        || !frozen.allowed_engines.contains(&profile.engine)
        || !current.allowed_engines.contains(&profile.engine)
    {
        return Ok(None);
    }
    let registered: Vec<String> =
        serde_json::from_str(&profile.capabilities_json).map_err(|_| internal())?;
    let required = required_for_phase(item)?;
    let paths: Vec<String> =
        serde_json::from_str(&item.allowed_paths_json).map_err(|_| internal())?;
    if required.iter().any(|c| {
        !registered.contains(c)
            || !frozen.allowed_capabilities.contains(c)
            || !current.allowed_capabilities.contains(c)
            || input.capabilities.as_ref().is_some_and(|r| !r.contains(c))
    }) || paths.iter().any(|p| {
        !frozen.allowed_paths.iter().any(|a| path_within(p, a))
            || !current.allowed_paths.iter().any(|a| path_within(p, a))
    }) {
        return Ok(None);
    }
    let mut resources = BTreeSet::new();
    for key in frozen
        .resource_policy
        .exclusive_keys
        .iter()
        .chain(&current.resource_policy.exclusive_keys)
    {
        // Exact canonical global physical identity must be independently allowlisted
        // by the trusted deployment, never merely named in an owner policy.
        if key.starts_with("global:")
            && !resources_manager.is_some_and(|m| m.permits(&item.project_id, key))
        {
            return Ok(None);
        }
        resources.insert(canonical_resource(&item.project_id, key)?);
    }
    Ok(Some(resources.into_iter().collect()))
}
pub(super) async fn verify_claim_replay(
    resources: Option<&TrustedResourceManager>,
    tx: &mut SqliteTransaction,
    actor: &AuthContext,
    project: &str,
    response: &ApiSuccess<ClaimResult>,
) -> ControlResult<()> {
    if let ClaimResult::Claimed { assignment, .. } = &response.result {
        let live = tx
            .execution_row(project, &assignment.execution.id)
            .await?
            .ok_or_else(not_found)?;
        if live.principal_id != actor.principal_id
            || !matches!(live.state.as_str(), "LEASED" | "RUNNING")
            || live.reconciliation_state == "PENDING"
        {
            return Err(error(
                ErrorCode::ExecutionRevoked,
                "The original execution lease is no longer valid.",
            ));
        }
        if live.lease_expires_at_ms <= Utc::now().timestamp_millis() {
            return Err(error(
                ErrorCode::LeaseExpired,
                "The original execution lease expired.",
            ));
        }
        let profile = claim_profile(tx, actor, project).await?;
        authorize_execution_owner(tx, actor, &live).await?;
        let item = tx
            .work_row(project, &live.work_item_id)
            .await?
            .ok_or_else(not_found)?;
        let run = tx
            .run_by_id(project, &item.run_id)
            .await?
            .ok_or_else(not_found)?;
        let current_project = tx.project(project).await?.ok_or_else(not_found)?;
        if item.state != "RUNNING"
            || item.fence_seq != live.fence
            || live.fence.to_string() != assignment.execution.fence
            || run.id != assignment.run.id
            || run.base_sha != assignment.workspace_spec.base_sha
            || !matches!(run.state.as_str(), "ACTIVE" | "PAUSED")
        {
            return Err(error(
                ErrorCode::StaleFence,
                "The original assignment no longer matches current work.",
            ));
        }
        let frozen = policy_dto(
            &tx.policy(project, run.policy_version)
                .await?
                .ok_or_else(internal)?,
        )?
        .policy;
        let current = policy_dto(
            &tx.policy(project, current_project.policy_version)
                .await?
                .ok_or_else(internal)?,
        )?
        .policy;
        let check = WorkItemClaim {
            project_id: project.into(),
            idempotency_key: "replay".into(),
            work_item_id: Some(item.id.clone()),
            phase: None,
            capabilities: None,
            lease_seconds: None,
        };
        let required = claim_security(resources, &item, &profile, &frozen, &current, &check)?;
        let occupied = tx.active_resources(project, &live.id).await?;
        if live.engine.as_ref() != Some(&profile.engine)
            || !required
                .as_ref()
                .is_some_and(|keys| keys.iter().all(|k| occupied.contains(k)))
        {
            return Err(error(
                ErrorCode::ExecutionRevoked,
                "The original assignment no longer satisfies current security.",
            ));
        }
    }
    Ok(())
}
pub(super) async fn finish_no_work(
    mut tx: SqliteTransaction,
    context: &WriteContext<'_>,
    project: &str,
    reason: &str,
) -> ControlResult<ApiSuccess<ClaimResult>> {
    let result = ClaimResult::NotClaimed {
        claimed: false,
        reason: reason.into(),
        retry_after_ms: 3000,
    };
    let event = context.event(
        project,
        "PROJECT",
        project,
        "CLAIM_NO_WORK",
        json!({"reason":reason}),
    );
    let result = context.finish(&mut tx, result, event).await?;
    tx.commit().await?;
    Ok(result)
}
