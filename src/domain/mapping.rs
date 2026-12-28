use super::*;
pub(super) fn evidence_dto(row: &EvidenceRow) -> ControlResult<Evidence> {
    Ok(Evidence {
        id: row.id.clone(),
        project_id: row.project_id.clone(),
        item_id: row.work_item_id.clone(),
        execution_id: row.execution_id.clone(),
        candidate_epoch: row.candidate_epoch.to_string(),
        candidate_sha: row.candidate_sha.clone(),
        kind: serde_json::from_value(Value::String(row.kind.clone())).map_err(|_| internal())?,
        source: row.source.clone(),
        check_key: row.check_key.clone(),
        external_ref: row.external_ref.clone(),
        uri: row.uri.clone(),
        sha256: row.sha256.clone(),
        conclusion: serde_json::from_value(Value::String(row.conclusion.clone()))
            .map_err(|_| internal())?,
        metadata: serde_json::from_str(&row.metadata_json).map_err(|_| internal())?,
        verification: serde_json::from_value(Value::String(row.verification.clone()))
            .map_err(|_| internal())?,
        provider_subject: row.provider_subject.clone(),
        provider_revision: row.provider_revision.map(|n| n.to_string()),
        verified_by: row.verified_by.clone(),
        verified_at: row.verified_at_ms.map(dt).transpose()?,
        created_at: dt(row.created_at_ms)?,
    })
}
pub(super) fn decision_dto(r: &DecisionRow) -> ControlResult<Decision> {
    Ok(Decision {
        id: r.id.clone(),
        project_id: r.project_id.clone(),
        run_id: r.run_id.clone(),
        item_id: r.work_item_id.clone(),
        execution_id: r.execution_id.clone(),
        question: r.question.clone(),
        options: serde_json::from_str(&r.options_json).map_err(|_| internal())?,
        allow_free_text: r.allow_free_text,
        status: serde_json::from_value(Value::String(r.state.clone())).map_err(|_| internal())?,
        response: r
            .response_json
            .as_ref()
            .map(|v| serde_json::from_str(v).map_err(|_| internal()))
            .transpose()?,
        requested_by: r.requested_by.clone(),
        resolved_by: r.resolved_by.clone(),
        revision: r.revision.to_string(),
        created_at: dt(r.created_at_ms)?,
        resolved_at: r.resolved_at_ms.map(dt).transpose()?,
    })
}
pub(super) fn delivery_dto(r: &DeliveryRow) -> ControlResult<Delivery> {
    Ok(Delivery {
        id: r.id.clone(),
        project_id: r.project_id.clone(),
        run_id: r.run_id.clone(),
        work_item_id: r.work_item_id.clone(),
        candidate_epoch: r.candidate_epoch.to_string(),
        candidate_sha: r.candidate_sha.clone(),
        target_ref: r.target_ref.clone(),
        expected_target_sha: r.expected_target_sha.clone(),
        mode: serde_json::from_value(Value::String(r.mode.clone())).map_err(|_| internal())?,
        state: serde_json::from_value(Value::String(r.state.clone())).map_err(|_| internal())?,
        authorized_by: r.authorized_by.clone(),
        confirmed_by: r.confirmed_by.clone(),
        external_ref: r.external_ref.clone(),
        observed_sha: r.observed_sha.clone(),
        reason: serde_json::from_str(&r.reason).map_err(|_| internal())?,
        revision: r.revision.to_string(),
        created_at: dt(r.created_at_ms)?,
        updated_at: dt(r.updated_at_ms)?,
        ended_at: r.ended_at_ms.map(dt).transpose()?,
    })
}
pub(super) fn finding_dto(row: &FindingRow) -> ControlResult<Finding> {
    Ok(Finding {
        id: row.id.clone(),
        project_id: row.project_id.clone(),
        review_id: row.origin_review_id.clone(),
        severity: serde_json::from_value(Value::String(row.severity.clone()))
            .map_err(|_| internal())?,
        fingerprint: row.fingerprint.clone(),
        location: row.location.clone(),
        description: row.description.clone(),
        reproduction: row.reproduction.clone(),
        status: serde_json::from_value(Value::String(row.status.clone()))
            .map_err(|_| internal())?,
        resolution_review_id: row.resolution_review_id.clone(),
        resolution_sha: row.resolution_sha.clone(),
    })
}
pub(super) fn work_dto(
    r: &WorkRow,
    deps: Vec<String>,
    counts: BTreeMap<String, u64>,
    active: Option<String>,
) -> ControlResult<WorkItem> {
    Ok(WorkItem {
        id: r.id.clone(),
        project_id: r.project_id.clone(),
        run_id: r.run_id.clone(),
        plan_key: r.plan_key.clone(),
        title: r.title.clone(),
        instructions: r.instructions.clone(),
        criterion_ids: serde_json::from_str(&r.criterion_ids_json).map_err(|_| internal())?,
        dependency_ids: deps,
        allowed_paths: serde_json::from_str(&r.allowed_paths_json).map_err(|_| internal())?,
        phase_required_capabilities: r
            .phase_required_capabilities_json
            .as_deref()
            .map(serde_json::from_str)
            .transpose()
            .map_err(|_| internal())?,
        required_capabilities: serde_json::from_str(&r.required_capabilities_json)
            .map_err(|_| internal())?,
        resource_keys: serde_json::from_str(&r.resource_keys_json).map_err(|_| internal())?,
        role: serde_json::from_value(Value::String(r.role.clone())).map_err(|_| internal())?,
        phase: serde_json::from_value(Value::String(r.phase.clone())).map_err(|_| internal())?,
        state: serde_json::from_value(Value::String(r.state.clone())).map_err(|_| internal())?,
        blocked_reason: r.block_reason.clone(),
        paused_from: r
            .paused_from
            .as_ref()
            .map(|s| serde_json::from_value(Value::String(s.clone())).map_err(|_| internal()))
            .transpose()?,
        priority: u8::try_from(r.priority).map_err(|_| internal())?,
        attempt_counts: counts,
        candidate_sha: r.candidate_sha.clone(),
        candidate_epoch: r.candidate_epoch.to_string(),
        revision: r.revision.to_string(),
        available_at: dt(r.available_at_ms)?,
        active_execution_id: active,
    })
}
pub(super) fn execution_dto(r: &ExecutionRow) -> ControlResult<Execution> {
    Ok(Execution {
        id: r.id.clone(),
        project_id: r.project_id.clone(),
        work_item_id: r.work_item_id.clone(),
        phase: serde_json::from_value(Value::String(r.phase.clone())).map_err(|_| internal())?,
        attempt_no: r.attempt_no.to_string(),
        fence: r.fence.to_string(),
        actor_id: r.principal_id.clone(),
        engine: r.engine.clone(),
        model_label: r.model_label.clone(),
        state: serde_json::from_value(Value::String(r.state.clone())).map_err(|_| internal())?,
        leased_at: dt(r.leased_at_ms)?,
        lease_expires_at: dt(r.lease_expires_at_ms)?,
        heartbeat_seq: r.heartbeat_seq.to_string(),
        last_heartbeat_at: r.last_heartbeat_at_ms.map(dt).transpose()?,
        candidate_epoch: if r.candidate_epoch == 0 {
            None
        } else {
            Some(r.candidate_epoch.to_string())
        },
        candidate_sha: r.candidate_sha.clone(),
        external_ref: r.external_ref.clone(),
        outcome_code: r.outcome_code.clone(),
        summary: r.summary.clone(),
        ended_at: r.ended_at_ms.map(dt).transpose()?,
    })
}
pub(super) fn decode_repo(raw: &Option<String>) -> ControlResult<Option<RepositoryBase>> {
    raw.as_deref()
        .map(serde_json::from_str)
        .transpose()
        .map_err(|_| internal())
}
pub(super) fn scoped_project(mut p: ProjectRow, raw: &Option<String>) -> ControlResult<ProjectRow> {
    if let Some(b) = decode_repo(raw)? {
        p.repository_url = b.repository_url;
        p.target_ref = b.base_ref;
    }
    Ok(p)
}
pub(super) fn project_dto(r: &ProjectRow) -> ControlResult<Project> {
    Ok(Project {
        id: r.id.clone(),
        slug: r.slug.clone(),
        name: r.name.clone(),
        repository_url: r.repository_url.clone(),
        target_ref: r.target_ref.clone(),
        enabled: r.enabled,
        policy_version: r.policy_version.to_string(),
        revision: r.revision.to_string(),
        created_at: dt(r.created_at_ms)?,
        updated_at: dt(r.updated_at_ms)?,
    })
}
pub(super) fn policy_dto(r: &PolicyRow) -> ControlResult<PolicyVersion> {
    Ok(PolicyVersion {
        version: r.version.to_string(),
        digest: r.digest.clone(),
        policy: serde_json::from_str(&r.policy_json).map_err(|_| internal())?,
    })
}
pub(super) fn derived(state: &str, has_execution: bool) -> ControlResult<RequirementStatus> {
    match state {
        "NONE" => Ok(RequirementStatus::Draft),
        "ACTIVE" if !has_execution => Ok(RequirementStatus::Ready),
        "ACTIVE" => Ok(RequirementStatus::Active),
        "PAUSED" => Ok(RequirementStatus::Paused),
        "CANCELLING" => Ok(RequirementStatus::Cancelling),
        "CANCELLED" => Ok(RequirementStatus::Cancelled),
        "DONE" => Ok(RequirementStatus::Done),
        "EXTERNAL_COMPLETED" => Ok(RequirementStatus::ExternalCompleted),
        "SUPERSEDED" => Ok(RequirementStatus::Superseded),
        _ => Err(internal()),
    }
}
pub(super) fn run_dto(r: &RunRow) -> ControlResult<Run> {
    let state = match r.state.as_str() {
        "ACTIVE" => RunState::Active,
        "PAUSED" => RunState::Paused,
        "CANCELLING" => RunState::Cancelling,
        "CANCELLED" => RunState::Cancelled,
        "DONE" => RunState::Done,
        _ => return Err(internal()),
    };
    Ok(Run {
        repository_base: decode_repo(&r.repository_base_json)?,
        id: r.id.clone(),
        project_id: r.project_id.clone(),
        requirement_id: r.requirement_id.clone(),
        requirement_version: r.requirement_version.to_string(),
        run_no: r.run_no.to_string(),
        policy_version: r.policy_version.to_string(),
        policy_digest: r.policy_digest.clone(),
        base_sha: r.base_sha.clone(),
        base_verification: if r.base_verified {
            BaseVerification::Verified
        } else {
            BaseVerification::Unverified
        },
        state,
        revision: r.revision.to_string(),
        delivery_item_id: r.delivery_item_id.clone(),
        created_at: dt(r.created_at_ms)?,
        ended_at: r.ended_at_ms.map(dt).transpose()?,
    })
}
pub(super) fn version_dto(r: &VersionRow) -> ControlResult<RequirementVersion> {
    Ok(RequirementVersion {
        repository_base: decode_repo(&r.repository_base_json)?,
        project_id: r.project_id.clone(),
        requirement_id: r.requirement_id.clone(),
        version: r.version.to_string(),
        title: r.title.clone(),
        body_markdown: r.body_markdown.clone(),
        acceptance_criteria: serde_json::from_str(&r.acceptance_json).map_err(|_| internal())?,
        references: serde_json::from_str(&r.references_json).map_err(|_| internal())?,
        content_sha256: r.content_sha256.clone(),
        created_by: r.created_by.clone(),
        created_at: dt(r.created_at_ms)?,
    })
}
pub(super) fn requirement_result(
    row: &RequirementRow,
    head: &VersionRow,
    selected: &VersionRow,
    head_run: Option<&RunRow>,
    run: Option<&RunRow>,
) -> ControlResult<RequirementResult> {
    requirement_result_with_closure(row, head, selected, head_run, run, None, None)
}
pub(super) fn external_closure_dto(row: &ExternalClosureRow) -> ControlResult<ExternalClosure> {
    Ok(ExternalClosure {
        id: row.id.clone(),
        project_id: row.project_id.clone(),
        requirement_id: row.requirement_id.clone(),
        requirement_version: row.requirement_version.to_string(),
        disposition: match row.disposition.as_str() {
            "EXTERNAL_COMPLETED" => ExternalClosureDisposition::ExternalCompleted,
            "SUPERSEDED" => ExternalClosureDisposition::Superseded,
            _ => return Err(internal()),
        },
        reason: row.reason.clone(),
        evidence_refs: serde_json::from_str(&row.evidence_refs_json).map_err(|_| internal())?,
        occurred_at: row.occurred_at_ms.map(dt).transpose()?,
        recorded_at: dt(row.recorded_at_ms)?,
        recorded_by: row.recorded_by.clone(),
        cancelled_run_id: row.cancelled_run_id.clone(),
    })
}
pub(super) fn requirement_result_with_closure(
    row: &RequirementRow,
    head: &VersionRow,
    selected: &VersionRow,
    head_run: Option<&RunRow>,
    run: Option<&RunRow>,
    head_status: Option<RequirementStatus>,
    selected_closure: Option<&ExternalClosureRow>,
) -> ControlResult<RequirementResult> {
    let status = match head_status {
        Some(status) => status,
        None => head_run
            .map(|r| derived(&r.state, r.has_execution))
            .transpose()?
            .unwrap_or(RequirementStatus::Draft),
    };
    Ok(RequirementResult {
        requirement: Requirement {
            id: row.id.clone(),
            project_id: row.project_id.clone(),
            external_ref: row.external_ref.clone(),
            head_version: row.head_version.to_string(),
            priority: u8::try_from(head.priority).map_err(|_| internal())?,
            revision: row.revision.to_string(),
            derived_status: status,
            latest_run_id: head_run.map(|r| r.id.clone()),
            created_at: dt(row.created_at_ms)?,
            updated_at: dt(row.updated_at_ms)?,
        },
        version: RequirementVersion {
            repository_base: decode_repo(&selected.repository_base_json)?,
            project_id: selected.project_id.clone(),
            requirement_id: selected.requirement_id.clone(),
            version: selected.version.to_string(),
            title: selected.title.clone(),
            body_markdown: selected.body_markdown.clone(),
            acceptance_criteria: serde_json::from_str(&selected.acceptance_json)
                .map_err(|_| internal())?,
            references: serde_json::from_str(&selected.references_json).map_err(|_| internal())?,
            content_sha256: selected.content_sha256.clone(),
            created_by: selected.created_by.clone(),
            created_at: dt(selected.created_at_ms)?,
        },
        run: run.map(run_dto).transpose()?,
        external_closure: selected_closure.map(external_closure_dto).transpose()?,
    })
}
pub(super) fn summary_dto(facts: SummaryFacts) -> ControlResult<StatusSummary> {
    let mut summary = StatusSummary::default();
    for (state, has_execution, count) in facts.requirements {
        let status = derived(&state, has_execution)?;
        let label = serde_json::to_value(status)
            .map_err(|_| internal())?
            .as_str()
            .ok_or_else(internal)?
            .to_owned();
        *summary.requirements_by_status.entry(label).or_default() +=
            u64::try_from(count).map_err(|_| internal())?;
    }
    for (phase, state, count) in facts.work_items {
        summary.items_by_phase_state.insert(
            format!("{phase}/{state}"),
            u64::try_from(count).map_err(|_| internal())?,
        );
    }
    summary.live_executions = u64::try_from(facts.live_executions).map_err(|_| internal())?;
    summary.open_decisions = u64::try_from(facts.open_decisions).map_err(|_| internal())?;
    summary.open_deliveries = u64::try_from(facts.open_deliveries).map_err(|_| internal())?;
    Ok(summary)
}
