use super::assessment::{resolved_findings, review_citations};
use super::*;
impl ReviewDomain {
    /// Observe the candidate outside the write lock, then revalidate the lease,
    /// reviewer independence, policy, evidence and findings before committing.
    pub async fn review_submit(
        &self,
        actor: &AuthContext,
        input: ReviewSubmit,
    ) -> ControlResult<ApiSuccess<ReviewResult>> {
        let mut pre = self.store.begin_read().await?;
        claim_profile(&mut pre, actor, &input.project_id).await?;
        key(&input.idempotency_key)?;
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_review_submit",
            &input.idempotency_key,
            &input,
        )?;
        let execution = pre
            .execution_row(&input.project_id, &input.execution_id)
            .await?
            .ok_or_else(not_found)?;
        authorize_execution_owner(&mut pre, actor, &execution).await?;
        if execution.phase != "REVIEW" {
            return Err(error(
                ErrorCode::InvalidTransition,
                "Review submission requires REVIEW execution.",
            ));
        }
        if let Some(result) = context.replay(&mut pre).await? {
            pre.commit().await?;
            return Ok(result);
        }
        if !matches!(execution.state.as_str(), "LEASED" | "RUNNING")
            || positive_integer(&input.fence, "fence")? != execution.fence
        {
            return Err(error(ErrorCode::StaleFence, "Review lease is not current."));
        }
        let item = pre
            .work_row(&input.project_id, &execution.work_item_id)
            .await?
            .ok_or_else(internal)?;
        let run = pre
            .run_by_id(&input.project_id, &item.run_id)
            .await?
            .ok_or_else(internal)?;
        let project = pre
            .project(&input.project_id)
            .await?
            .ok_or_else(not_found)?;
        let project = scoped_project(project, &run.repository_base_json)?;
        let frozen = policy_dto(
            &pre.policy(&project.id, run.policy_version)
                .await?
                .ok_or_else(internal)?,
        )?
        .policy;
        let current_pre = policy_dto(
            &pre.policy(&project.id, project.policy_version)
                .await?
                .ok_or_else(internal)?,
        )?
        .policy;
        if review_independent(&frozen, &current_pre)
            && pre
                .contributor_ids(&project.id, &run.id, &item.id)
                .await?
                .contains(&actor.principal_id)
        {
            return Err(error(
                ErrorCode::ReviewIndependenceRequired,
                "Developer contribution prevents independent review.",
            ));
        }
        let source = pre
            .candidate_source(&project.id, &item.id, item.candidate_epoch)
            .await?
            .ok_or_else(internal)?;
        if source.sha != input.target_sha || execution.candidate_sha.as_ref() != Some(&source.sha) {
            return Err(error(
                ErrorCode::CandidateMismatch,
                "Review target does not match the leased candidate.",
            ));
        }
        let dep_rows = pre
            .dependency_outputs(&project.id, &run.id, &item.id)
            .await?;
        let deps: Vec<String> = dep_rows
            .iter()
            .map(|(_, sha, state)| {
                if state == "DONE" {
                    sha.clone().ok_or_else(internal)
                } else {
                    Err(error(
                        ErrorCode::DependencyUnmet,
                        "Dependency output is not approved.",
                    ))
                }
            })
            .collect::<ControlResult<_>>()?;
        pre.commit().await?;
        bounded_nonempty(&input.summary, 4096, "summary")?;
        if input.findings.len() > 100
            || input.resolved_finding_ids.len() > 100
            || input.criterion_results.len() > 100
            || input.evidence_ids.len() > 100
        {
            return Err(limit("review"));
        }
        if input.verdict == ReviewVerdict::RequestChanges && input.findings.is_empty() {
            return Err(invalid("findings"));
        }
        let cites_evidence = !input.evidence_ids.is_empty()
            || input
                .criterion_results
                .iter()
                .any(|c| !c.evidence_ids.is_empty());
        let authority = if frozen.workflow.is_none() || cites_evidence {
            Some(
                refresh_authority(
                    self.store.as_ref(),
                    self.evidence_manager.as_deref(),
                    actor,
                    &project,
                    &item,
                    &frozen,
                )
                .await?,
            )
        } else {
            None
        };
        if frozen.workflow.is_some() && cites_evidence && current_pre != frozen {
            refresh_authority(
                self.store.as_ref(),
                self.evidence_manager.as_deref(),
                actor,
                &project,
                &item,
                &current_pre,
            )
            .await?;
        }
        let git = self.git.as_ref().ok_or_else(|| {
            error(
                ErrorCode::EvidenceUnverified,
                "Trusted Git manager required.",
            )
        })?;
        let proof = git
            .verify_candidate(
                &project.repository_url,
                &project.target_ref,
                &run.base_sha,
                &source.work_ref,
                &source.sha,
                &deps,
            )
            .await?;
        if proof.base_sha != run.base_sha
            || proof.work_ref != source.work_ref
            || proof.candidate_sha != source.sha
            || proof.dependency_shas != deps
        {
            return Err(error(
                ErrorCode::EvidenceUnverified,
                "Trusted review candidate proof mismatch.",
            ));
        }
        let mut tx = self.store.begin_write().await?;
        let profile = claim_profile(&mut tx, actor, &project.id).await?;
        let context = WriteContext::new(
            actor,
            Some(&project.id),
            "co_partner_review_submit",
            &input.idempotency_key,
            &input,
        )?;
        let mut execution = tx
            .execution_row(&project.id, &input.execution_id)
            .await?
            .ok_or_else(not_found)?;
        authorize_execution_owner(&mut tx, actor, &execution).await?;
        if let Some(result) = context.replay(&mut tx).await? {
            tx.commit().await?;
            return Ok(result);
        }
        if !matches!(execution.state.as_str(), "LEASED" | "RUNNING") || execution.phase != "REVIEW"
        {
            return Err(error(ErrorCode::ExecutionRevoked, "Review lease ended."));
        }
        if execution.lease_expires_at_ms <= context.now {
            expire_live_execution(&mut tx, &context, &execution).await?;
            tx.commit().await?;
            return Err(error(ErrorCode::LeaseExpired, "Review lease expired."));
        }
        let mut item = tx
            .work_row(&project.id, &execution.work_item_id)
            .await?
            .ok_or_else(internal)?;
        let actual_run = tx
            .run_by_id(&project.id, &item.run_id)
            .await?
            .ok_or_else(internal)?;
        if item.state != "RUNNING"
            || item.phase != "REVIEW"
            || item.fence_seq != execution.fence
            || positive_integer(&input.fence, "fence")? != execution.fence
            || !matches!(actual_run.state.as_str(), "ACTIVE" | "PAUSED")
        {
            return Err(error(ErrorCode::StaleFence, "Review lease changed."));
        }
        let actual_source = tx
            .candidate_source(&project.id, &item.id, item.candidate_epoch)
            .await?
            .ok_or_else(internal)?;
        if actual_source != source
            || execution.candidate_sha.as_ref() != Some(&source.sha)
            || actual_run.id != run.id
            || actual_run.base_sha != run.base_sha
        {
            return Err(error(
                ErrorCode::CandidateMismatch,
                "Review candidate changed.",
            ));
        }
        let contributors = tx.contributor_ids(&project.id, &run.id, &item.id).await?;
        let actual_project = tx.project(&project.id).await?.ok_or_else(not_found)?;
        let current = policy_dto(
            &tx.policy(&project.id, actual_project.policy_version)
                .await?
                .ok_or_else(internal)?,
        )?
        .policy;
        if (review_independent(&frozen, &current) && contributors.contains(&actor.principal_id))
            || ((frozen.workflow.is_none() || input.verdict == ReviewVerdict::Approve)
                && tx
                    .reviewer_already_approved(
                        &project.id,
                        &item.id,
                        item.candidate_epoch,
                        &actor.principal_id,
                        frozen.workflow.is_some(),
                    )
                    .await?)
        {
            return Err(error(
                ErrorCode::ReviewIndependenceRequired,
                "A distinct eligible review approval is required.",
            ));
        }
        let check_input = WorkItemClaim {
            project_id: project.id.clone(),
            idempotency_key: input.idempotency_key.clone(),
            work_item_id: Some(item.id.clone()),
            phase: None,
            capabilities: None,
            lease_seconds: None,
        };
        let resources = tx.active_resources(&project.id, &execution.id).await?;
        if execution.engine.as_ref() != Some(&profile.engine)
            || !claim_security(
                self.resource_manager.as_deref(),
                &item,
                &profile,
                &frozen,
                &current,
                &check_input,
            )?
            .as_ref()
            .is_some_and(|keys| keys.iter().all(|k| resources.contains(k)))
        {
            return Err(error(
                ErrorCode::ExecutionRevoked,
                "Current reviewer authorization changed.",
            ));
        }
        validate_candidate_paths(&item, &current, &proof)?;
        let evidence = tx
            .candidate_evidence(&project.id, &item.id, item.candidate_epoch, &source.sha)
            .await?;
        let heads = tx
            .provider_heads(&project.id, &item.id, item.candidate_epoch, &source.sha)
            .await?;
        if input.verdict == ReviewVerdict::Approve && frozen.workflow.is_none() {
            if let Some(authority) = &authority {
                evidence_gate(&evidence, &frozen, authority, &heads)?;
            }
        }
        let content = tx
            .version(&project.id, &run.requirement_id, run.requirement_version)
            .await?
            .ok_or_else(internal)?;
        let cited = review_citations(
            &input,
            &item,
            &content,
            &evidence,
            &heads,
            frozen.workflow.is_some(),
        )?;
        let mut findings = tx.open_findings(&project.id, &item.id).await?;
        let resolved = resolved_findings(&input, &item, &findings)?;
        let review = ReviewRow {
            id: new_id(),
            project_id: project.id.clone(),
            work_item_id: item.id.clone(),
            execution_id: execution.id.clone(),
            candidate_epoch: item.candidate_epoch,
            target_sha: source.sha.clone(),
            reviewer_id: actor.principal_id.clone(),
            verdict: enum_text(input.verdict)?,
            summary: safe_execution_summary(&input.summary),
            criterion_results_json: canonical(&input.criterion_results)?,
            created_at_ms: context.now,
        };
        tx.insert_review(&review).await?;
        let mut reported_ids = Vec::new();
        for f in input.findings {
            if let Some(existing) = findings.iter_mut().find(|r| r.fingerprint == f.fingerprint) {
                let severity = enum_text(f.severity)?;
                if severity_rank(&severity) < severity_rank(&existing.severity) {
                    existing.severity = severity;
                    tx.update_finding_severity(&project.id, &existing.id, &existing.severity)
                        .await?;
                }
                tx.link_review_finding(&project.id, &item.id, &review.id, &existing.id, "REPORTED")
                    .await?;
                reported_ids.push(existing.id.clone());
            } else {
                let row = FindingRow {
                    id: new_id(),
                    project_id: project.id.clone(),
                    work_item_id: item.id.clone(),
                    origin_review_id: review.id.clone(),
                    origin_epoch: item.candidate_epoch,
                    severity: enum_text(f.severity)?,
                    fingerprint: f.fingerprint,
                    location: f.location,
                    description: f.description,
                    reproduction: f.reproduction,
                    status: "OPEN".into(),
                    resolution_review_id: None,
                    resolution_sha: None,
                    created_at_ms: context.now,
                    resolved_at_ms: None,
                };
                tx.insert_finding(&row).await?;
                tx.link_review_finding(&project.id, &item.id, &review.id, &row.id, "REPORTED")
                    .await?;
                reported_ids.push(row.id.clone());
                findings.push(row);
            }
        }
        for row in findings.iter_mut().filter(|r| resolved.contains(&r.id)) {
            row.status = "RESOLVED".into();
            row.resolution_review_id = Some(review.id.clone());
            row.resolution_sha = Some(source.sha.clone());
            row.resolved_at_ms = Some(context.now);
            if !tx.resolve_finding(row).await? {
                return Err(error(
                    ErrorCode::InvalidTransition,
                    "Finding changed before resolution.",
                ));
            }
            tx.link_review_finding(&project.id, &item.id, &review.id, &row.id, "RESOLVED")
                .await?;
        }
        for id in &cited {
            tx.link_review_evidence(&project.id, &item.id, &review.id, id)
                .await?;
        }
        if tx
            .pending_external_operations(&project.id, &execution.id)
            .await?
            > 0
        {
            return Err(error(
                ErrorCode::ReconciliationRequired,
                "Review external operation is unresolved.",
            ));
        }
        let expected = item.revision;
        item.revision = item.revision.checked_add(1).ok_or_else(internal)?;
        item.fence_seq = item.fence_seq.checked_add(1).ok_or_else(internal)?;
        item.available_at_ms = context.now;
        let mut ended = None;
        if input.verdict == ReviewVerdict::Approve {
            if findings.iter().any(|r| {
                r.status == "OPEN"
                    && frozen
                        .review
                        .blocking_severities
                        .iter()
                        .chain(&current.review.blocking_severities)
                        .any(|s| enum_text(*s).ok().as_ref() == Some(&r.severity))
            }) {
                return Err(error(
                    ErrorCode::FindingUnresolved,
                    "Blocking findings remain open.",
                ));
            }
            if approval_quorum(
                self.resource_manager.as_deref(),
                &mut tx,
                &item,
                &frozen,
                &current,
                &source.sha,
            )
            .await?
            {
                if frozen.workflow.is_some() {
                    item.phase = "VALIDATE".into();
                    item.state = "QUEUED".into();
                } else if item.role == "ANCHOR" {
                    item.phase = "DELIVER".into();
                    item.state = "APPROVED".into();
                } else {
                    item.state = "DONE".into();
                    ended = Some(context.now);
                }
            } else {
                item.state = "QUEUED".into();
            }
            item.block_reason = None;
        } else {
            item.phase = "DEVELOP".into();
            item.state = "QUEUED".into();
            item.block_reason = Some("FIX_REQUIRED".into());
        }
        execution.state = "SUCCEEDED".into();
        execution.outcome_code = Some(review.verdict.clone());
        execution.summary = Some(review.summary.clone());
        execution.ended_at_ms = Some(context.now);
        if !tx.end_execution(&execution).await?
            || !tx
                .settle_review_work(&item, expected, context.now, ended)
                .await?
        {
            return Err(error(
                ErrorCode::StaleFence,
                "Review changed before commit.",
            ));
        }
        tx.release_execution_resources(&project.id, &execution.id, context.now, "REVIEW_SETTLED")
            .await?;
        let counts = attempt_counts(tx.attempt_facts(&project.id, &item.id).await?)?;
        let result = ReviewResult {
            review: Review {
                id: review.id.clone(),
                project_id: project.id.clone(),
                execution_id: execution.id.clone(),
                work_item_id: item.id.clone(),
                candidate_epoch: item.candidate_epoch.to_string(),
                target_sha: source.sha,
                reviewer_id: actor.principal_id.clone(),
                verdict: input.verdict,
                summary: review.summary,
                criterion_results: input.criterion_results,
                finding_ids: reported_ids,
                resolved_finding_ids: resolved.into_iter().collect(),
                created_at: dt(context.now)?,
            },
            findings: findings
                .iter()
                .map(finding_dto)
                .collect::<ControlResult<_>>()?,
            work_item: work_dto(
                &item,
                dep_rows.into_iter().map(|(id, _, _)| id).collect(),
                counts,
                None,
            )?,
        };
        let event=context.event(&project.id,"REVIEW",&review.id,"REVIEW_SUBMITTED",json!({"work_item_id":item.id,"verdict":review.verdict,"candidate_epoch":item.candidate_epoch.to_string(),"state":item.state,"phase":item.phase}));
        let response = context.finish(&mut tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }
}
