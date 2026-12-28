use super::*;
impl DispatchDomain {
    /// Re-read authorization and candidate facts before atomically reserving the lease.
    pub(super) async fn reserve_lease(
        &self,
        actor: &AuthContext,
        input: WorkItemClaim,
        project: ProjectRow,
        scan: ClaimScan,
    ) -> ControlResult<ApiSuccess<ClaimResult>> {
        let project_id = &input.project_id;
        let mut tx = self.store.begin_write().await?;
        let profile = claim_profile(&mut tx, actor, project_id).await?;
        let context = WriteContext::new(
            actor,
            Some(project_id),
            "co_partner_work_item_claim",
            &input.idempotency_key,
            &input,
        )?;
        if let Some(result) = context.replay(&mut tx).await? {
            verify_claim_replay(
                self.resource_manager.as_deref(),
                &mut tx,
                actor,
                project_id,
                &result,
            )
            .await?;
            tx.commit().await?;
            return self.reverify_claim_replay(actor, project_id, result).await;
        }
        let current_project = tx.project(project_id).await?.ok_or_else(not_found)?;
        if !current_project.enabled {
            return Err(error(ErrorCode::ProjectDisabled, "Project is disabled."));
        }
        validate_claim_input(&input, &profile)?;
        let roles = tx.roles(project_id, &actor.principal_id).await?;

        let Some(CandidateObservation {
            item: observed_item,
            run: observed_run,
            source: observed_source,
            dependencies: observed_deps,
            base: proof,
            authority: review_authority,
            candidate_proof: observed_candidate_proof,
        }) = scan.selected
        else {
            return finish_no_work(
                tx,
                &context,
                project_id,
                if self.git.is_none() {
                    "BASE_UNVERIFIED"
                } else if scan.continues {
                    "SCAN_CONTINUE"
                } else {
                    "NO_ELIGIBLE_WORK"
                },
            )
            .await;
        };
        let selected_id = observed_item.id.clone();
        if current_project.repository_url != project.repository_url
            || current_project.target_ref != project.target_ref
        {
            return Err(error(
                ErrorCode::EvidenceUnverified,
                "Repository changed during verification.",
            ));
        }
        let current_project = scoped_project(current_project, &observed_run.repository_base_json)?;
        let mut candidates = tx
            .claim_candidates(
                project_id,
                Some(&selected_id),
                Some(&observed_item.phase),
                context.now,
                None,
            )
            .await?;
        let Some(mut item) = candidates.pop() else {
            return finish_no_work(tx, &context, project_id, "NO_ELIGIBLE_WORK").await;
        };
        let mut run = tx
            .run_by_id(project_id, &item.run_id)
            .await?
            .ok_or_else(internal)?;
        if run.id != observed_run.id
            || run.base_sha != observed_run.base_sha
            || run.state != "ACTIVE"
            || item.candidate_epoch != observed_item.candidate_epoch
            || item.candidate_sha != observed_item.candidate_sha
            || item.phase != observed_item.phase
        {
            return finish_no_work(tx, &context, project_id, "NO_ELIGIBLE_WORK").await;
        }
        let current_source = if item.candidate_epoch > 0 {
            tx.candidate_source(project_id, &item.id, item.candidate_epoch)
                .await?
        } else {
            None
        };
        if current_source != observed_source {
            return Err(error(
                ErrorCode::EvidenceUnverified,
                "Candidate changed during verification.",
            ));
        }
        let frozen = tx
            .policy(project_id, run.policy_version)
            .await?
            .ok_or_else(internal)?;
        let current = tx
            .policy(project_id, current_project.policy_version)
            .await?
            .ok_or_else(internal)?;
        let frozen_policy = policy_dto(&frozen)?;
        let current_policy = policy_dto(&current)?.policy;
        if !phase_authorized(&roles, &item.phase, &frozen_policy.policy, &current_policy)
            || !independence_ok(
                &mut tx,
                &item,
                &actor.principal_id,
                &frozen_policy.policy,
                &current_policy,
            )
            .await?
        {
            return finish_no_work(tx, &context, project_id, "NO_ELIGIBLE_WORK").await;
        }
        if let Some(candidate) = observed_candidate_proof.as_ref() {
            validate_candidate_paths(&item, &current_policy, candidate)?;
        }
        let Some(resources) = claim_security(
            self.resource_manager.as_deref(),
            &item,
            &profile,
            &frozen_policy.policy,
            &current_policy,
            &input,
        )?
        else {
            return finish_no_work(tx, &context, project_id, "SECURITY_POLICY").await;
        };
        if item.phase == "VALIDATE" && frozen_policy.policy.workflow.is_some() {
            let sha = item.candidate_sha.as_deref().ok_or_else(internal)?;
            if !approval_quorum(
                self.resource_manager.as_deref(),
                &mut tx,
                &item,
                &frozen_policy.policy,
                &current_policy,
                sha,
            )
            .await?
                || blocking_findings(&mut tx, &item, &frozen_policy.policy, &current_policy).await?
            {
                let revision = item.revision;
                item.phase = "REVIEW".into();
                item.state = "QUEUED".into();
                item.block_reason = Some("REVIEW_REFRESH_REQUIRED".into());
                item.revision = item.revision.checked_add(1).ok_or_else(internal)?;
                item.fence_seq = item.fence_seq.checked_add(1).ok_or_else(internal)?;
                if !tx
                    .set_work_control(&item, revision, context.now, None)
                    .await?
                {
                    return Err(conflict(revision));
                }
                tx.insert_event(&context.event(
                    project_id,
                    "WORK_ITEM",
                    &item.id,
                    "REVIEW_REOPENED_FOR_POLICY",
                    json!({"candidate_epoch":item.candidate_epoch}),
                ))
                .await?;
                return finish_no_work(tx, &context, project_id, "REVIEW_REFRESH_REQUIRED").await;
            }
        }
        if item.phase == "REVIEW" {
            if frozen_policy.policy.workflow.is_none() {
                let sha = item.candidate_sha.as_deref().ok_or_else(internal)?;
                let rows = tx
                    .candidate_evidence(project_id, &item.id, item.candidate_epoch, sha)
                    .await?;
                let Some(authority) = review_authority.as_ref() else {
                    return finish_no_work(tx, &context, project_id, "EVIDENCE_REQUIRED").await;
                };
                let heads = tx
                    .provider_heads(project_id, &item.id, item.candidate_epoch, sha)
                    .await?;
                if evidence_gate(&rows, &frozen_policy.policy, authority, &heads).is_err() {
                    return finish_no_work(tx, &context, project_id, "EVIDENCE_REQUIRED").await;
                }
            }
            if (frozen_policy.policy.workflow.is_none()
                || !blocking_findings(&mut tx, &item, &frozen_policy.policy, &current_policy)
                    .await?)
                && tx
                    .reviewer_already_approved(
                        project_id,
                        &item.id,
                        item.candidate_epoch,
                        &actor.principal_id,
                        frozen_policy.policy.workflow.is_some(),
                    )
                    .await?
            {
                return finish_no_work(tx, &context, project_id, "NO_ELIGIBLE_WORK").await;
            }
        }

        let max_parallel = frozen_policy
            .policy
            .max_parallel_executions
            .min(current_policy.max_parallel_executions);
        if tx.live_count(project_id).await? >= i64::from(max_parallel) {
            return finish_no_work(tx, &context, project_id, "PARALLEL_LIMIT").await;
        }
        for resource in &resources {
            if tx.resource_occupied(resource).await? {
                return finish_no_work(tx, &context, project_id, "RESOURCE_BUSY").await;
            }
        }
        let facts = tx.attempt_facts(project_id, &item.id).await?;
        let mut counts = BTreeMap::from([
            ("DEVELOP".into(), 0_u64),
            ("VALIDATE".into(), 0),
            ("REVIEW".into(), 0),
        ]);
        let mut failures = 0_i64;
        for (phase, state, count) in facts {
            *counts.entry(phase).or_default() += u64::try_from(count).map_err(|_| internal())?;
            if matches!(state.as_str(), "FAILED" | "ABORTED" | "EXPIRED" | "REVOKED") {
                failures += count;
            }
        }
        let previous = i64::try_from(counts[&item.phase]).map_err(|_| internal())?;
        if previous
            >= i64::from(
                frozen_policy
                    .policy
                    .max_attempts_per_phase
                    .min(current_policy.max_attempts_per_phase),
            )
            || failures
                >= i64::from(
                    frozen_policy
                        .policy
                        .max_failed_attempts_per_item
                        .min(current_policy.max_failed_attempts_per_item),
                )
        {
            let mut blocked = item.clone();
            blocked.state = "BLOCKED".into();
            blocked.block_reason = Some("ATTEMPT_LIMIT_REACHED".into());
            blocked.revision += 1;
            if !tx
                .set_work_control(&blocked, item.revision, context.now, None)
                .await?
            {
                return Err(conflict(item.revision));
            }
            tx.insert_event(&context.event(
                project_id,
                "WORK_ITEM",
                &item.id,
                "ATTEMPT_LIMIT_REACHED",
                json!({"phase":item.phase}),
            ))
            .await?;
            return finish_no_work(tx, &context, project_id, "ATTEMPT_LIMIT_REACHED").await;
        }
        if item.phase == "DEVELOP"
            && previous > 0
            && !(item.candidate_epoch > 0 && item.block_reason.as_deref() == Some("FIX_REQUIRED")
                || item.block_reason.as_deref() == Some("RETRY_AUTHORIZED"))
        {
            // Subsequent attempts require the execution/reconciliation workflow.
            return finish_no_work(tx, &context, project_id, "RETRY_REQUIRES_RECONCILIATION").await;
        }
        let dependency_rows = tx.dependency_outputs(project_id, &run.id, &item.id).await?;
        let mut dependencies = Vec::new();
        for (id, sha, state) in dependency_rows {
            let Some(sha) = sha else {
                return finish_no_work(tx, &context, project_id, "DEPENDENCY_UNMET").await;
            };
            if state != "DONE" {
                return finish_no_work(tx, &context, project_id, "DEPENDENCY_UNMET").await;
            }
            dependencies.push(DependencyOutput {
                work_item_id: id,
                sha,
            });
        }
        if dependencies
            .iter()
            .map(|d| d.sha.clone())
            .collect::<Vec<_>>()
            != observed_deps
        {
            return Err(error(
                ErrorCode::DependencyUnmet,
                "Dependency outputs changed during verification.",
            ));
        }
        let minimum = frozen_policy
            .policy
            .lease
            .min_seconds
            .max(current_policy.lease.min_seconds);
        let maximum = frozen_policy
            .policy
            .lease
            .max_seconds
            .min(current_policy.lease.max_seconds);
        let seconds = input.lease_seconds.unwrap_or(
            frozen_policy
                .policy
                .lease
                .default_seconds
                .min(maximum)
                .max(minimum),
        );
        if minimum > maximum || seconds < minimum || seconds > maximum {
            return Err(invalid("lease_seconds"));
        }
        let hard = frozen_policy
            .policy
            .lease
            .hard_deadline_seconds
            .min(current_policy.lease.hard_deadline_seconds);
        if hard < seconds {
            return Err(invalid("lease_seconds"));
        }
        let lease_ms = i64::from(seconds) * 1000;
        let deadline = context
            .now
            .checked_add(i64::from(hard) * 1000)
            .ok_or_else(internal)?;
        let expected = item.revision;
        item.fence_seq = item.fence_seq.checked_add(1).ok_or_else(internal)?;
        item.revision = item.revision.checked_add(1).ok_or_else(internal)?;
        item.state = "RUNNING".into();
        let execution_id = new_id();
        let execution = ExecutionRow {
            id: execution_id.clone(),
            project_id: project_id.clone(),
            work_item_id: item.id.clone(),
            phase: item.phase.clone(),
            attempt_no: previous + 1,
            fence: item.fence_seq,
            principal_id: actor.principal_id.clone(),
            engine: Some(profile.engine),
            model_label: profile.model_label,
            state: "LEASED".into(),
            lease_duration_ms: lease_ms,
            leased_at_ms: context.now,
            lease_expires_at_ms: context.now.checked_add(lease_ms).ok_or_else(internal)?,
            hard_deadline_ms: deadline,
            heartbeat_seq: 0,
            last_heartbeat_at_ms: None,
            candidate_epoch: item.candidate_epoch,
            candidate_sha: item.candidate_sha.clone(),
            work_ref: format!(
                "refs/heads/co-partner/{}/{}/{}",
                run.id, item.id, execution_id
            ),
            external_ref: None,
            outcome_code: None,
            summary: None,
            ended_at_ms: None,
            reconciliation_state: "NOT_REQUIRED".into(),
        };
        // Re-read and bind the exact current Run/Item/Policy inside the serialized write.
        tx.record_run_base_proof(
            project_id,
            &run.id,
            &proof.base_sha,
            &proof.target_sha,
            context.now,
        )
        .await?;
        run.base_verified = true;
        run.has_execution = true;
        if !tx.claim_work(&item, expected, context.now).await? {
            return Err(conflict(expected));
        }
        tx.insert_execution(&execution).await?;
        if run.repository_base_json.is_some() {
            tx.workspace_phase(project_id, &execution.id, "PENDING", None)
                .await?;
        }
        for resource in &resources {
            tx.reserve_resource(&new_id(), project_id, &execution.id, resource, context.now)
                .await?;
        }
        *counts.entry(item.phase.clone()).or_default() += 1;
        let requirement = tx
            .requirement(project_id, &run.requirement_id)
            .await?
            .ok_or_else(internal)?;
        let version = tx
            .version(project_id, &run.requirement_id, run.requirement_version)
            .await?
            .ok_or_else(internal)?;
        let requirement_version =
            requirement_result(&requirement, &version, &version, Some(&run), Some(&run))?.version;
        let work = work_dto(
            &item,
            dependencies
                .iter()
                .map(|d| d.work_item_id.clone())
                .collect(),
            counts,
            Some(execution.id.clone()),
        )?;
        let lease_expires_at = dt(execution.lease_expires_at_ms)?;
        let open = tx.open_findings(project_id, &item.id).await?;
        let unresolved_findings = open
            .iter()
            .map(|r| {
                finding_dto(r).and_then(|dto| serde_json::to_value(dto).map_err(|_| internal()))
            })
            .collect::<ControlResult<Vec<_>>>()?;
        let assignment = Assignment {
            project: project_dto(&current_project)?,
            policy: frozen_policy,
            requirement_version,
            run: run_dto(&run)?,
            work_item: work.clone(),
            dependency_outputs: dependencies,
            unresolved_findings,
            resolved_decisions: tx
                .resolved_decisions(project_id, &item.id)
                .await?
                .iter()
                .map(|r| serde_json::to_value(decision_dto(r)?).map_err(|_| internal()))
                .collect::<ControlResult<_>>()?,
            execution: execution_dto(&execution)?,
            workspace_spec: WorkspaceSpec {
                worktree_path: None,
                repository_url: current_project.repository_url,
                target_ref: current_project.target_ref,
                checkout_sha: item
                    .candidate_sha
                    .clone()
                    .unwrap_or_else(|| run.base_sha.clone()),
                candidate_source_ref: current_source.map(|s| s.work_ref),
                base_sha: run.base_sha,
                work_ref: execution.work_ref.clone(),
                allowed_paths: work.allowed_paths,
            },
            effective_resource_keys: resources.clone(),
            lease_expires_at,
        };
        let result = ClaimResult::Claimed {
            claimed: true,
            assignment: Box::new(assignment),
        };
        let event=context.event(project_id,"EXECUTION",&execution.id,"ITEM_CLAIMED",json!({"work_item_id":item.id,"fence":execution.fence.to_string(),"observed_target_sha":proof.target_sha,"resource_count":resources.len()}));
        let response = context.finish(&mut tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }
}
