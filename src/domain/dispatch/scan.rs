use super::*;

impl DispatchDomain {
    /// Read pages without holding SQLite locks while awaiting trusted Git and CI.
    pub(super) async fn scan_candidates(
        &self,
        actor: &AuthContext,
        input: &WorkItemClaim,
        project: &ProjectRow,
        roles: &[String],
    ) -> ControlResult<ClaimScan> {
        let project_id = &input.project_id;
        let mut selected = None;
        let mut scan_continues = false;
        let scan_key=digest(canonical(&json!({"project":project_id,"actor":actor.principal_id,"phase":input.phase,"capabilities":input.capabilities}))?.as_bytes());
        if let Some(git) = &self.git {
            let mut after = if input.work_item_id.is_none() {
                self.scan_positions
                    .lock()
                    .map_err(|_| internal())?
                    .get(&scan_key)
                    .cloned()
            } else {
                None
            };
            let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(25);
            let phase_filter = input.phase.map(phase_name);
            'scan: loop {
                if tokio::time::Instant::now() >= deadline {
                    scan_continues = true;
                    break;
                }
                let mut page_tx = self.store.begin_read().await?;
                let profile = claim_profile(&mut page_tx, actor, project_id).await?;
                let current_project = page_tx.project(project_id).await?.ok_or_else(not_found)?;
                let current = policy_dto(
                    &page_tx
                        .policy(project_id, current_project.policy_version)
                        .await?
                        .ok_or_else(internal)?,
                )?
                .policy;
                let candidates = page_tx
                    .claim_candidates(
                        project_id,
                        input.work_item_id.as_deref(),
                        phase_filter,
                        Utc::now().timestamp_millis(),
                        after.as_ref(),
                    )
                    .await?;
                let page_count = candidates.len();
                let tail = candidates.last().map(claim_position);
                let mut qualified = Vec::new();
                for candidate in candidates {
                    let run = page_tx
                        .run_by_id(project_id, &candidate.run_id)
                        .await?
                        .ok_or_else(internal)?;
                    let project = scoped_project(project.clone(), &run.repository_base_json)?;
                    if run.repository_base_json.is_some()
                        && self
                            .git
                            .as_ref()
                            .is_none_or(|g| !g.allows_binding(project_id, &project.repository_url))
                    {
                        continue;
                    }
                    let frozen = policy_dto(
                        &page_tx
                            .policy(project_id, run.policy_version)
                            .await?
                            .ok_or_else(internal)?,
                    )?
                    .policy;
                    if !phase_authorized(roles, &candidate.phase, &frozen, &current)
                        || !independence_ok(
                            &mut page_tx,
                            &candidate,
                            &actor.principal_id,
                            &frozen,
                            &current,
                        )
                        .await?
                    {
                        continue;
                    }
                    let Some(resources) = claim_security(
                        self.resource_manager.as_deref(),
                        &candidate,
                        &profile,
                        &frozen,
                        &current,
                        input,
                    )?
                    else {
                        continue;
                    };
                    let attempts = page_tx.attempt_facts(project_id, &candidate.id).await?;
                    if candidate.phase == "DEVELOP"
                        && attempts.iter().any(|(p, _, _)| p == "DEVELOP")
                        && !(candidate.candidate_epoch > 0
                            && candidate.block_reason.as_deref() == Some("FIX_REQUIRED")
                            || candidate.block_reason.as_deref() == Some("RETRY_AUTHORIZED"))
                    {
                        continue;
                    }
                    let source = if candidate.phase == "DEVELOP" && candidate.candidate_epoch == 0 {
                        None
                    } else if candidate.candidate_epoch > 0 {
                        let Some(source) = page_tx
                            .candidate_source(project_id, &candidate.id, candidate.candidate_epoch)
                            .await?
                        else {
                            continue;
                        };
                        if candidate.candidate_sha.as_ref() != Some(&source.sha) {
                            continue;
                        }
                        Some(source)
                    } else {
                        continue;
                    };
                    let deps = page_tx
                        .dependency_outputs(project_id, &run.id, &candidate.id)
                        .await?;
                    if deps
                        .iter()
                        .any(|(_, sha, state)| state != "DONE" || sha.is_none())
                    {
                        continue;
                    }
                    let deps: Vec<String> =
                        deps.into_iter().filter_map(|(_, sha, _)| sha).collect();
                    let mut busy = false;
                    for resource in resources {
                        if page_tx.resource_occupied(&resource).await? {
                            busy = true;
                            break;
                        }
                    }
                    if !busy {
                        qualified.push((candidate, run, source, deps, frozen, project));
                    }
                }
                page_tx.commit().await?;
                for (candidate, run, source, deps, frozen, project) in qualified {
                    let position = claim_position(&candidate);
                    let check = tokio::time::timeout_at(deadline, async {
                        let base = git
                            .verify_base(
                                &project.repository_url,
                                &project.target_ref,
                                &run.base_sha,
                            )
                            .await?;
                        validate_base_proof(&run.base_sha, &base)?;
                        let candidate_proof = if let Some(s) = &source {
                            let verified = git
                                .verify_candidate(
                                    &project.repository_url,
                                    &project.target_ref,
                                    &run.base_sha,
                                    &s.work_ref,
                                    &s.sha,
                                    &deps,
                                )
                                .await?;
                            if verified.base_sha != run.base_sha
                                || verified.candidate_sha != s.sha
                                || verified.work_ref != s.work_ref
                                || verified.dependency_shas != deps
                            {
                                return Err(error(
                                    ErrorCode::EvidenceUnverified,
                                    "Candidate proof mismatch.",
                                ));
                            }
                            Some(verified)
                        } else {
                            None
                        };
                        let authority = if candidate.phase == "REVIEW" && frozen.workflow.is_none()
                        {
                            Some(
                                refresh_authority(
                                    self.store.as_ref(),
                                    self.evidence_manager.as_deref(),
                                    actor,
                                    &project,
                                    &candidate,
                                    &frozen,
                                )
                                .await?,
                            )
                        } else {
                            None
                        };
                        if candidate.phase == "REVIEW" {
                            let mut check = self.store.begin_read().await?;
                            if (frozen.workflow.is_none()
                                || !blocking_findings(&mut check, &candidate, &frozen, &current)
                                    .await?)
                                && check
                                    .reviewer_already_approved(
                                        project_id,
                                        &candidate.id,
                                        candidate.candidate_epoch,
                                        &actor.principal_id,
                                        frozen.workflow.is_some(),
                                    )
                                    .await?
                            {
                                check.commit().await?;
                                return Ok::<_, ControlError>(None);
                            }
                            check.commit().await?;
                        }
                        Ok::<_, ControlError>(Some((base, authority, candidate_proof)))
                    })
                    .await;
                    match check {
                        Ok(Ok(Some((p, authority, candidate_proof)))) => {
                            selected = Some(CandidateObservation {
                                item: candidate,
                                run,
                                source,
                                dependencies: deps,
                                base: p,
                                authority,
                                candidate_proof,
                            });
                            break 'scan;
                        }
                        Ok(Ok(None)) => {
                            after = Some(position);
                            continue;
                        }
                        Ok(Err(e)) if input.work_item_id.is_some() => return Err(e),
                        Ok(Err(_)) => {
                            after = Some(position);
                            continue;
                        }
                        Err(_) => {
                            scan_continues = true;
                            after = Some(position);
                            break 'scan;
                        }
                    }
                }
                after = tail;
                if page_count < 100 {
                    break;
                }
            }
            if input.work_item_id.is_none() {
                let mut scans = self.scan_positions.lock().map_err(|_| internal())?;
                if scan_continues {
                    if let Some(position) = after {
                        if scans.len() >= 256 {
                            scans.clear();
                        }
                        scans.insert(scan_key.clone(), position);
                    }
                } else {
                    scans.remove(&scan_key);
                }
            }
        }

        Ok(ClaimScan {
            selected,
            continues: scan_continues,
        })
    }
}
