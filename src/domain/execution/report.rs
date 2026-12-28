use super::report_rules::report_candidate;
use super::*;
impl ExecutionDomain {
    /// Observe the candidate first. The write transaction rechecks the lease,
    /// policy and resources before applying the outcome and its receipt.
    pub async fn execution_report(
        &self,
        actor: &AuthContext,
        input: ExecutionReport,
    ) -> ControlResult<ApiSuccess<ExecutionReportResult>> {
        let mut pre = self.store.begin_read().await?;
        claim_profile(&mut pre, actor, &input.project_id).await?;
        key(&input.idempotency_key)?;
        let pre_context = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_execution_report",
            &input.idempotency_key,
            &input,
        )?;
        let execution = pre
            .execution_row(&input.project_id, &input.execution_id)
            .await?
            .ok_or_else(not_found)?;
        authorize_execution_owner(&mut pre, actor, &execution).await?;
        if let Some(result) = pre_context.replay(&mut pre).await? {
            pre.commit().await?;
            return Ok(result);
        }
        if !matches!(execution.state.as_str(), "LEASED" | "RUNNING") {
            return Err(error(
                ErrorCode::ExecutionRevoked,
                "The execution has ended.",
            ));
        }
        if positive_integer(&input.fence, "fence")? != execution.fence {
            return Err(error(ErrorCode::StaleFence, "Fence no longer matches."));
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
        let dep_rows = pre
            .dependency_outputs(&project.id, &run.id, &item.id)
            .await?;
        let mut dependencies: Vec<String> = dep_rows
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
        if execution.phase == "DEVELOP" && item.candidate_epoch > 0 {
            dependencies.push(item.candidate_sha.clone().ok_or_else(internal)?);
        }
        let candidate_source = if execution.phase == "VALIDATE" {
            pre.candidate_source(&project.id, &item.id, item.candidate_epoch)
                .await?
        } else {
            None
        };
        let validation_policy =
            if execution.phase == "VALIDATE" && input.outcome == ReportOutcome::Succeeded {
                let frozen = policy_dto(
                    &pre.policy(&project.id, run.policy_version)
                        .await?
                        .ok_or_else(internal)?,
                )?
                .policy;
                let current = policy_dto(
                    &pre.policy(&project.id, project.policy_version)
                        .await?
                        .ok_or_else(internal)?,
                )?
                .policy;
                Some((frozen, current))
            } else {
                None
            };
        pre.commit().await?;
        let authority = if let Some((frozen, current)) = validation_policy.as_ref() {
            let frozen_authority = refresh_authority(
                self.store.as_ref(),
                self.evidence_manager.as_deref(),
                actor,
                &project,
                &item,
                frozen,
            )
            .await?;
            let current_authority = if frozen.workflow.is_some() && current != frozen {
                Some(
                    refresh_authority(
                        self.store.as_ref(),
                        self.evidence_manager.as_deref(),
                        actor,
                        &project,
                        &item,
                        current,
                    )
                    .await?,
                )
            } else {
                None
            };
            Some((frozen_authority, current_authority))
        } else {
            None
        };
        let candidate = report_candidate(&input, &execution, candidate_source.as_ref())?;
        let proof = if let Some((candidate, source_ref)) = candidate {
            let git = self.git.as_ref().ok_or_else(|| {
                error(
                    ErrorCode::EvidenceUnverified,
                    "Trusted Git manager is required.",
                )
            })?;
            let proof = git
                .verify_candidate(
                    &project.repository_url,
                    &project.target_ref,
                    &run.base_sha,
                    source_ref,
                    candidate,
                    &dependencies,
                )
                .await?;
            if proof.base_sha != run.base_sha
                || proof.candidate_sha != candidate
                || proof.work_ref != source_ref
                || proof.dependency_shas != dependencies
                || !matches!(candidate.len(), 40 | 64)
                || candidate.len() != run.base_sha.len()
            {
                return Err(error(
                    ErrorCode::EvidenceUnverified,
                    "Trusted candidate proof did not match the execution.",
                ));
            }
            Some(proof)
        } else {
            None
        };
        let mut tx = self.store.begin_write().await?;
        let profile = claim_profile(&mut tx, actor, &input.project_id).await?;
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_execution_report",
            &input.idempotency_key,
            &input,
        )?;
        let mut execution = tx
            .execution_row(&input.project_id, &input.execution_id)
            .await?
            .ok_or_else(not_found)?;
        authorize_execution_owner(&mut tx, actor, &execution).await?;
        if let Some(result) = context.replay(&mut tx).await? {
            tx.commit().await?;
            return Ok(result);
        }
        if !matches!(execution.state.as_str(), "LEASED" | "RUNNING") {
            return Err(error(
                ErrorCode::ExecutionRevoked,
                "The execution has ended.",
            ));
        }
        if execution.lease_expires_at_ms <= context.now || execution.hard_deadline_ms <= context.now
        {
            expire_live_execution(&mut tx, &context, &execution).await?;
            tx.commit().await?;
            return Err(error(
                ErrorCode::LeaseExpired,
                "Execution expired; reconciliation is required.",
            ));
        }
        let mut item = tx
            .work_row(&input.project_id, &execution.work_item_id)
            .await?
            .ok_or_else(internal)?;
        let actual_run = tx
            .run_by_id(&input.project_id, &item.run_id)
            .await?
            .ok_or_else(internal)?;
        let actual_project = scoped_project(
            tx.project(&input.project_id).await?.ok_or_else(not_found)?,
            &run.repository_base_json,
        )?;
        if positive_integer(&input.fence, "fence")? != execution.fence
            || item.fence_seq != execution.fence
        {
            return Err(error(ErrorCode::StaleFence, "Fence no longer matches."));
        }
        if item.state != "RUNNING"
            || !matches!(actual_run.state.as_str(), "ACTIVE" | "PAUSED")
            || actual_run.id != run.id
            || actual_run.base_sha != run.base_sha
            || actual_project.repository_url != project.repository_url
            || actual_project.target_ref != project.target_ref
        {
            return Err(error(
                ErrorCode::StaleFence,
                "Execution or repository changed during verification.",
            ));
        }
        let frozen = policy_dto(
            &tx.policy(&project.id, actual_run.policy_version)
                .await?
                .ok_or_else(internal)?,
        )?
        .policy;
        let current = policy_dto(
            &tx.policy(&project.id, actual_project.policy_version)
                .await?
                .ok_or_else(internal)?,
        )?
        .policy;
        let check_input = WorkItemClaim {
            project_id: project.id.clone(),
            idempotency_key: input.idempotency_key.clone(),
            work_item_id: Some(item.id.clone()),
            phase: None,
            capabilities: None,
            lease_seconds: None,
        };
        let required = claim_security(
            self.resource_manager.as_deref(),
            &item,
            &profile,
            &frozen,
            &current,
            &check_input,
        )?;
        let reservations = tx.active_resources(&project.id, &execution.id).await?;
        if execution.engine.as_ref() != Some(&profile.engine)
            || !required
                .as_ref()
                .is_some_and(|keys| keys.iter().all(|k| reservations.contains(k)))
        {
            revoke_executions(
                &mut tx,
                &context,
                vec![LiveExecutionRow {
                    id: execution.id.clone(),
                    project_id: project.id.clone(),
                    work_item_id: item.id.clone(),
                    phase: execution.phase.clone(),
                }],
            )
            .await?;
            tx.commit().await?;
            return Err(error(
                ErrorCode::ExecutionRevoked,
                "Current authorization changed.",
            ));
        }
        let expected = item.revision;
        item.revision = item.revision.checked_add(1).ok_or_else(internal)?;
        item.fence_seq = item.fence_seq.checked_add(1).ok_or_else(internal)?;
        execution.ended_at_ms = Some(context.now);
        execution.summary = Some(safe_execution_summary(&input.summary));
        let event_type;
        let mut decision = None;
        if let Some(proof) = proof {
            validate_candidate_paths(&item, &current, &proof)?;
            let actual_deps = tx
                .dependency_outputs(&project.id, &actual_run.id, &item.id)
                .await?;
            let mut actual_dependencies: Vec<String> = actual_deps
                .iter()
                .map(|(_, sha, state)| {
                    if state == "DONE" {
                        sha.clone().ok_or_else(internal)
                    } else {
                        Err(error(
                            ErrorCode::DependencyUnmet,
                            "Dependency output changed.",
                        ))
                    }
                })
                .collect::<ControlResult<_>>()?;
            if execution.phase == "DEVELOP" && item.candidate_epoch > 0 {
                actual_dependencies.push(item.candidate_sha.clone().ok_or_else(internal)?);
            }
            if actual_dependencies != proof.dependency_shas
                || !matches!(execution.phase.as_str(), "DEVELOP" | "VALIDATE")
                || (execution.phase == "DEVELOP" && execution.work_ref != proof.work_ref)
                || tx
                    .pending_external_operations(&project.id, &execution.id)
                    .await?
                    > 0
            {
                return Err(error(
                    ErrorCode::EvidenceUnverified,
                    "Candidate or external effect no longer matches verified execution.",
                ));
            }
            if execution.phase == "DEVELOP" {
                let epoch = item.candidate_epoch.checked_add(1).ok_or_else(internal)?;
                tx.insert_candidate(&CandidateRow {
                    project_id: project.id.clone(),
                    work_item_id: item.id.clone(),
                    epoch,
                    sha: proof.candidate_sha.clone(),
                    development_execution_id: execution.id.clone(),
                    created_by: actor.principal_id.clone(),
                    created_at_ms: context.now,
                })
                .await?;
                item.candidate_epoch = epoch;
                item.candidate_sha = Some(proof.candidate_sha.clone());
                item.phase = (if frozen.workflow.is_some() {
                    "REVIEW"
                } else {
                    "VALIDATE"
                })
                .into();
                item.state = "QUEUED".into();
                item.block_reason = None;
                item.available_at_ms = context.now;
                execution.state = "SUCCEEDED".into();
                execution.candidate_epoch = epoch;
                execution.candidate_sha = Some(proof.candidate_sha);
                execution.outcome_code = Some("VERIFIED_CANDIDATE".into());
                event_type = "CANDIDATE_CREATED";
            } else {
                let source = tx
                    .candidate_source(&project.id, &item.id, item.candidate_epoch)
                    .await?
                    .ok_or_else(internal)?;
                if source.work_ref != proof.work_ref
                    || source.sha != proof.candidate_sha
                    || item.candidate_sha.as_ref() != Some(&source.sha)
                    || execution.candidate_sha.as_ref() != Some(&source.sha)
                {
                    return Err(error(
                        ErrorCode::CandidateMismatch,
                        "Validation candidate changed.",
                    ));
                }
                let rows = tx
                    .candidate_evidence(&project.id, &item.id, item.candidate_epoch, &source.sha)
                    .await?;
                if input.evidence_ids.iter().any(|id| {
                    !rows
                        .iter()
                        .any(|r| &r.id == id && r.verification == "VERIFIED")
                }) {
                    return Err(error(
                        ErrorCode::EvidenceUnverified,
                        "Referenced evidence is not verified for this candidate.",
                    ));
                }
                let heads = tx
                    .provider_heads(&project.id, &item.id, item.candidate_epoch, &source.sha)
                    .await?;
                let (pre_frozen, pre_current) = validation_policy.as_ref().ok_or_else(internal)?;
                if pre_frozen != &frozen || (frozen.workflow.is_some() && pre_current != &current) {
                    return Err(error(
                        ErrorCode::InvalidTransition,
                        "Validation policy changed during trusted observation.",
                    ));
                }
                let (frozen_authority, current_authority) =
                    authority.as_ref().ok_or_else(internal)?;
                evidence_gate(&rows, &frozen, frozen_authority, &heads)?;
                if frozen.workflow.is_some() {
                    evidence_gate(
                        &rows,
                        &current,
                        current_authority.as_ref().unwrap_or(frozen_authority),
                        &heads,
                    )?;
                    if test_independent(&frozen, &current) {
                        let fresh = independent_test_rows(&mut tx, &execution, &rows).await?;
                        evidence_gate(&fresh, &frozen, frozen_authority, &heads)?;
                        evidence_gate(
                            &fresh,
                            &current,
                            current_authority.as_ref().unwrap_or(frozen_authority),
                            &heads,
                        )?;
                    }
                    let review_current = !blocking_findings(&mut tx, &item, &frozen, &current)
                        .await?
                        && approval_quorum(
                            self.resource_manager.as_deref(),
                            &mut tx,
                            &item,
                            &frozen,
                            &current,
                            &source.sha,
                        )
                        .await?;
                    if !review_current {
                        item.phase = "REVIEW".into();
                        item.state = "QUEUED".into();
                    } else if item.role == "ANCHOR" {
                        item.phase = "DELIVER".into();
                        item.state = "APPROVED".into();
                    } else {
                        item.state = "DONE".into();
                    }
                } else {
                    item.phase = "REVIEW".into();
                    item.state = "QUEUED".into();
                }
                let review_refresh = frozen.workflow.is_some() && item.phase == "REVIEW";
                item.block_reason = review_refresh.then(|| "REVIEW_REFRESH_REQUIRED".into());
                item.available_at_ms = context.now;
                execution.state = "SUCCEEDED".into();
                execution.outcome_code = Some(
                    (if review_refresh {
                        "VALIDATION_GATE_PASSED_REVIEW_REFRESH_REQUIRED"
                    } else {
                        "VALIDATION_GATE_PASSED"
                    })
                    .into(),
                );
                event_type = "VALIDATION_RECORDED";
            }
            // Only project-private leases are currently granted, with no pending
            // external side effects and explicit executor completion.
            tx.release_execution_resources(
                &project.id,
                &execution.id,
                context.now,
                "VERIFIED_DEVELOP_COMPLETED",
            )
            .await?;
        } else if let Some(request) = input.decision_request {
            if tx
                .pending_external_operations(&project.id, &execution.id)
                .await?
                > 0
                || tx.count_open_item_decisions(&project.id, &item.id).await? > 0
            {
                return Err(error(
                    ErrorCode::ReconciliationRequired,
                    "Existing external effect or decision prevents settlement.",
                ));
            }
            let row = DecisionRow {
                id: new_id(),
                project_id: project.id.clone(),
                run_id: run.id.clone(),
                work_item_id: item.id.clone(),
                execution_id: execution.id.clone(),
                question: request.question,
                options_json: canonical(&request.options)?,
                allow_free_text: request.allow_free_text,
                state: "OPEN".into(),
                response_json: None,
                requested_by: actor.principal_id.clone(),
                resolved_by: None,
                revision: 1,
                created_at_ms: context.now,
                resolved_at_ms: None,
            };
            tx.insert_decision(&row).await?;
            decision = Some(serde_json::to_value(decision_dto(&row)?).map_err(|_| internal())?);
            execution.state = "NEEDS_INPUT".into();
            execution.outcome_code = Some("DECISION_REQUESTED".into());
            item.state = "NEEDS_INPUT".into();
            item.block_reason = Some("DECISION_REQUIRED".into());
            tx.release_execution_resources(
                &project.id,
                &execution.id,
                context.now,
                "DECISION_REQUIRED",
            )
            .await?;
            event_type = "EXECUTION_DECISION_REQUESTED";
        } else {
            execution.state = match input.outcome {
                ReportOutcome::Failed => "FAILED",
                ReportOutcome::Blocked => "BLOCKED",
                ReportOutcome::Aborted => "ABORTED",
                _ => return Err(internal()),
            }
            .into();
            execution.external_ref = input
                .external_ref
                .as_ref()
                .map(|r| format!("unverified-sha256:{}", digest(r.as_bytes())));
            execution.outcome_code = Some(
                match input.failure_code {
                    Some(FailureCode::Transient) => "TRANSIENT_RECONCILIATION_REQUIRED",
                    Some(FailureCode::CodeDefect) => "CODE_DEFECT_RECONCILIATION_REQUIRED",
                    Some(FailureCode::Fatal) => "FATAL_RECONCILIATION_REQUIRED",
                    None => "RECONCILIATION_REQUIRED",
                }
                .into(),
            );
            execution.reconciliation_state = "PENDING".into();
            item.state = "BLOCKED".into();
            item.block_reason = Some("RECONCILIATION_REQUIRED".into());
            event_type = "EXECUTION_REPORTED_PENDING_RECONCILIATION";
        }
        if !tx.end_execution(&execution).await?
            || !tx
                .update_reported_work(
                    &item,
                    expected,
                    context.now,
                    (item.state == "DONE").then_some(context.now),
                )
                .await?
        {
            return Err(error(
                ErrorCode::StaleFence,
                "Execution changed before settlement.",
            ));
        }
        let counts = attempt_counts(tx.attempt_facts(&project.id, &item.id).await?)?;
        let work = work_dto(
            &item,
            dep_rows.into_iter().map(|(id, _, _)| id).collect(),
            counts,
            None,
        )?;
        let result = ExecutionReportResult {
            execution: execution_dto(&execution)?,
            work_item: work,
            decision,
        };
        let event=context.event(&project.id,"EXECUTION",&execution.id,event_type,json!({"work_item_id":item.id,"phase":item.phase,"state":item.state,"candidate_sha":item.candidate_sha,"outcome":input.outcome,"failure_code":input.failure_code,"summary":audit_reason(&input.summary)}));
        let response = context.finish(&mut tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }
}
