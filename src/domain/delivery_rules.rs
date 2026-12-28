use super::*;
pub(super) struct DeliveryProof {
    pub(super) project: ProjectRow,
    pub(super) run: RunRow,
    pub(super) item: WorkRow,
    pub(super) source: CandidateSource,
    pub(super) frozen: Policy,
    pub(super) current: Policy,
    pub(super) authority: Vec<crate::manager::EvidenceProof>,
    pub(super) current_authority: Vec<crate::manager::EvidenceProof>,
    pub(super) deps: Vec<String>,
}
pub(super) async fn approved_artifacts(
    tx: &mut SqliteTransaction,
    row: &DeliveryRow,
    proof: &DeliveryProof,
) -> ControlResult<Vec<String>> {
    let heads = tx
        .provider_heads(
            &row.project_id,
            &row.work_item_id,
            row.candidate_epoch,
            &row.candidate_sha,
        )
        .await?;
    let evidence = tx
        .candidate_evidence(
            &row.project_id,
            &row.work_item_id,
            row.candidate_epoch,
            &row.candidate_sha,
        )
        .await?;
    let digests: BTreeSet<_> = evidence
        .iter()
        .filter(|e| {
            e.kind == "ARTIFACT"
                && e.verification == "VERIFIED"
                && e.conclusion == "PASS"
                && head_matches(e, &heads)
                && [&proof.frozen, &proof.current].iter().all(|policy| {
                    policy.validation.required.iter().any(|check| {
                        check.kind == EvidenceKind::Artifact
                            && Some(&check.check_key) == e.check_key.as_ref()
                            && check.allowed_sources.contains(&e.source)
                    })
                })
                && [&proof.authority, &proof.current_authority]
                    .iter()
                    .all(|authority| {
                        authority.iter().any(|p| {
                            p.expectation.kind == "ARTIFACT"
                                && p.expectation.source == e.source
                                && Some(&p.expectation.check_key) == e.check_key.as_ref()
                                && p.expectation.sha256 == e.sha256
                                && p.expectation.conclusion == "PASS"
                                && Some(p.provider_revision) == e.provider_revision
                                && Some(format!(
                                    "trusted-provider-sha256:{}",
                                    digest(p.provider_subject.as_bytes())
                                )) == e.provider_subject
                        })
                    })
        })
        .filter_map(|e| e.sha256.clone())
        .collect();
    if digests.is_empty() || digests.len() >= 100 {
        return Err(delivery_gate_error(
            "Release requires independently verified current artifact digests.",
        ));
    }
    Ok(digests.into_iter().collect())
}
pub(super) async fn check_delivery_capabilities(
    t: &mut SqliteTransaction,
    actor: &AuthContext,
    project: &str,
    run: &str,
) -> ControlResult<()> {
    let mut needed = BTreeSet::new();
    for item in t.run_items(project, run).await? {
        if let Some(raw) = item.phase_required_capabilities_json {
            let caps: PhaseCapabilities = serde_json::from_str(&raw).map_err(|_| internal())?;
            needed.extend(caps.deliver);
        }
    }
    if needed.is_empty() {
        return Ok(());
    }
    let deny = || error(ErrorCode::Forbidden, "Missing frozen DELIVER capability.");
    let p = t
        .executor_profile(&actor.principal_id)
        .await?
        .filter(|p| p.enabled)
        .ok_or_else(deny)?;
    let actual: BTreeSet<String> =
        serde_json::from_str(&p.capabilities_json).map_err(|_| internal())?;
    let project_row = t.project(project).await?.ok_or_else(not_found)?;
    let run_row = t.run_by_id(project, run).await?.ok_or_else(not_found)?;
    let current = policy_dto(
        &t.policy(project, project_row.policy_version)
            .await?
            .ok_or_else(internal)?,
    )?
    .policy;
    let frozen = policy_dto(
        &t.policy(project, run_row.policy_version)
            .await?
            .ok_or_else(internal)?,
    )?
    .policy;
    if needed.is_subset(&actual)
        && frozen.allowed_engines.contains(&p.engine)
        && current.allowed_engines.contains(&p.engine)
        && needed.iter().all(|cap| {
            frozen.allowed_capabilities.contains(cap) && current.allowed_capabilities.contains(cap)
        })
    {
        Ok(())
    } else {
        Err(deny())
    }
}
pub(super) fn delivery_gate_error(message: &str) -> ControlError {
    error(ErrorCode::DeliveryGateFailed, message)
}
pub(super) async fn delivery_gate(
    resources: Option<&TrustedResourceManager>,
    tx: &mut SqliteTransaction,
    p: &DeliveryProof,
) -> ControlResult<()> {
    let project = tx.project(&p.project.id).await?.ok_or_else(not_found)?;
    let run = tx
        .run_by_id(&p.project.id, &p.run.id)
        .await?
        .ok_or_else(not_found)?;
    let project = scoped_project(project, &run.repository_base_json)?;
    let item = tx
        .work_row(&p.project.id, &p.item.id)
        .await?
        .ok_or_else(not_found)?;
    if project != p.project
        || run != p.run
        || item != p.item
        || tx
            .candidate_source(&project.id, &item.id, item.candidate_epoch)
            .await?
            .as_ref()
            != Some(&p.source)
        || tx
            .count_unfinished_dependencies(&project.id, &run.id, &item.id)
            .await?
            > 0
    {
        return Err(delivery_gate_error(
            "Run, project, candidate or dependencies changed.",
        ));
    }
    let deps = tx
        .dependency_outputs(&project.id, &run.id, &item.id)
        .await?
        .into_iter()
        .map(|(_, sha, state)| {
            if state == "DONE" {
                sha.ok_or_else(internal)
            } else {
                Err(delivery_gate_error("Unfinished dependency."))
            }
        })
        .collect::<ControlResult<Vec<_>>>()?;
    if deps != p.deps {
        return Err(delivery_gate_error("Dependency SHA changed."));
    }
    let evidence = tx
        .candidate_evidence(&project.id, &item.id, item.candidate_epoch, &p.source.sha)
        .await?;
    let heads = tx
        .provider_heads(&project.id, &item.id, item.candidate_epoch, &p.source.sha)
        .await?;
    evidence_gate(&evidence, &p.frozen, &p.authority, &heads)?;
    evidence_gate(&evidence, &p.current, &p.current_authority, &heads)?;
    let findings = tx.open_findings(&project.id, &item.id).await?;
    if findings.iter().any(|f| {
        p.frozen
            .review
            .blocking_severities
            .iter()
            .chain(&p.current.review.blocking_severities)
            .any(|s| enum_text(*s).ok().as_ref() == Some(&f.severity))
    }) {
        return Err(delivery_gate_error("Blocking finding remains."));
    }
    let contributors = tx.contributor_ids(&project.id, &run.id, &item.id).await?;
    let mut count = 0;
    for reviewer in tx
        .approved_reviewers(&project.id, &item.id, item.candidate_epoch, &p.source.sha)
        .await?
    {
        if !contributors.contains(&reviewer)
            && reviewer_eligible(
                resources,
                tx,
                &project.id,
                &item,
                &p.frozen,
                &p.current,
                &reviewer,
            )
            .await?
        {
            count += 1;
        }
    }
    if count
        < p.frozen
            .review
            .min_distinct_approvals
            .max(p.current.review.min_distinct_approvals)
    {
        return Err(delivery_gate_error(
            "Current independent approval quorum is insufficient.",
        ));
    }
    Ok(())
}
