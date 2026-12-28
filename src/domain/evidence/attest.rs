use super::*;
impl EvidenceDomain {
    /// Independent external evidence observation outside any executor lease.
    pub async fn evidence_attest(
        &self,
        actor: &AuthContext,
        input: EvidenceAttest,
    ) -> ControlResult<ApiSuccess<Evidence>> {
        key(&input.idempotency_key)?;
        bounded_nonempty(&input.reason, 4096, "reason")?;
        bounded_nonempty(&input.source_check_ref, 512, "source_check_ref")?;
        let manual = input.source == "MANUAL_ATTEST";

        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_evidence_attest",
            &input.idempotency_key,
            &input,
        )?;
        let mut tx = self.store.begin_read().await?;
        authorize(
            &mut tx,
            actor,
            &input.project_id,
            if manual { &["OWNER"] } else { &[] },
        )
        .await?;
        let project = tx.project(&input.project_id).await?.ok_or_else(not_found)?;
        let run = tx
            .run_by_id(&input.project_id, &input.run_id)
            .await?
            .ok_or_else(not_found)?;
        let project = scoped_project(project, &run.repository_base_json)?;
        let item = tx
            .work_row(&input.project_id, &input.work_item_id)
            .await?
            .ok_or_else(not_found)?;
        if item.run_id != run.id
            || item.candidate_epoch.to_string() != input.candidate_epoch
            || item.candidate_sha != input.candidate_sha
        {
            return Err(error(
                ErrorCode::CandidateMismatch,
                "Attestation must match the exact current candidate.",
            ));
        }
        let replay = context.replay::<Evidence>(&mut tx).await?;
        let generic = if manual {
            false
        } else {
            provider_request_authorization(
                &mut tx,
                actor,
                &item,
                ProviderRequest {
                    candidate_epoch: item.candidate_epoch,
                    candidate_sha: item.candidate_sha.as_deref(),
                    kind: &enum_text(input.kind)?,
                    source: &input.source,
                    check_key: input.check_key.as_deref(),
                    allows_provider: true,
                    replay: replay.is_some(),
                },
            )
            .await?
        };
        if let Some(r) = replay {
            tx.commit().await?;
            return Ok(r);
        }
        let mut reconciliation_binding = None;
        if let Some(id) = &input.execution_id {
            let e = tx
                .execution_row(&project.id, id)
                .await?
                .ok_or_else(not_found)?;
            if e.work_item_id != item.id
                || e.candidate_epoch != item.candidate_epoch
                || e.candidate_sha != item.candidate_sha
            {
                return Err(error(
                    ErrorCode::CandidateMismatch,
                    "Attestation execution mismatch.",
                ));
            }
            if manual && input.kind == EvidenceKind::Reconciliation {
                if e.principal_id == actor.principal_id {
                    return Err(error(
                        ErrorCode::Forbidden,
                        "Independent cessation evidence is required.",
                    ));
                }
                let ended = e.ended_at_ms.ok_or_else(|| {
                    error(
                        ErrorCode::InvalidTransition,
                        "Cannot attest a still-running execution.",
                    )
                })?;
                if e.reconciliation_state != "PENDING"
                    || matches!(e.state.as_str(), "LEASED" | "RUNNING")
                    || ended > context.now
                {
                    return Err(error(
                        ErrorCode::InvalidTransition,
                        "Only a current ended pending execution can be attested.",
                    ));
                }
                reconciliation_binding = Some((e.id.clone(), e.fence, ended));
            }
            if !manual && !generic && e.principal_id == actor.principal_id {
                return Err(error(
                    ErrorCode::Forbidden,
                    "Independent verification required.",
                ));
            }
        }
        if !manual
            && !generic
            && tx
                .contributor_ids(&project.id, &run.id, &item.id)
                .await?
                .contains(&actor.principal_id)
        {
            return Err(error(
                ErrorCode::Forbidden,
                "Candidate contributors cannot independently attest their own work.",
            ));
        }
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
        let source = if !manual {
            Some(
                tx.candidate_source(&project.id, &item.id, item.candidate_epoch)
                    .await?
                    .ok_or_else(internal)?,
            )
        } else {
            None
        };
        tx.commit().await?;
        if input.sha256.as_ref().is_some_and(|sha| {
            sha.len() != 64
                || !sha
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        }) {
            return Err(invalid("sha256"));
        }
        if input.external_ref.as_ref().is_some_and(|r| r.len() > 4096)
            || input.uri.as_ref().is_some_and(|r| r.len() > 4096)
        {
            return Err(limit("external_ref"));
        }
        if manual
            && input.kind == EvidenceKind::Reconciliation
            && (input.execution_id.is_none()
                || !matches!(
                    input.source_check_ref.as_str(),
                    "STOPPED" | "NO_EFFECT" | "EFFECT_OBSERVED" | "UNKNOWN"
                ))
        {
            return Err(invalid("source_check_ref"));
        }
        let proof = if manual {
            if !matches!(
                input.kind,
                EvidenceKind::Reconciliation | EvidenceKind::Delivery
            ) || input.check_key.is_some()
            {
                return Err(invalid("kind"));
            }
            None
        } else {
            if !matches!(
                input.kind,
                EvidenceKind::Test
                    | EvidenceKind::Ci
                    | EvidenceKind::Artifact
                    | EvidenceKind::Build
            ) {
                return Err(error(
                    ErrorCode::EvidenceUnverified,
                    "No trusted external reconciliation/delivery provider configured.",
                ));
            }
            if !frozen
                .validation
                .required
                .iter()
                .chain(&current.validation.required)
                .any(|r| {
                    r.kind == input.kind
                        && Some(&r.check_key) == input.check_key.as_ref()
                        && r.allowed_sources.contains(&input.source)
                })
            {
                return Err(error(
                    ErrorCode::Forbidden,
                    "Provider check not in project policy.",
                ));
            }
            let expected = crate::manager::EvidenceExpectation {
                repository_url: project.repository_url.clone(),
                project_id: project.id.clone(),
                work_item_id: item.id.clone(),
                candidate_sha: item
                    .candidate_sha
                    .clone()
                    .ok_or_else(|| invalid("candidate_sha"))?,
                candidate_epoch: item.candidate_epoch,
                kind: enum_text(input.kind)?,
                source: input.source.clone(),
                check_key: input
                    .check_key
                    .clone()
                    .ok_or_else(|| invalid("check_key"))?,
                conclusion: enum_text(input.conclusion)?,
                sha256: input.sha256.clone(),
            };
            let manager = self.evidence_manager.as_ref().ok_or_else(|| {
                error(
                    ErrorCode::EvidenceUnverified,
                    "Trusted evidence manager required.",
                )
            })?;
            let source = source.as_ref().ok_or_else(internal)?;
            let fresh = crate::manager::CandidateFreshness {
                created_at_ms: source.created_at_ms,
                work_ref: source.work_ref.clone(),
            };
            let proof = manager
                .verify_fresh(&input.source_check_ref, &expected, &fresh)
                .await?;
            if proof.expectation != expected
                || proof.provider_revision <= 0
                || proof.provider_subject.is_empty()
                || proof.provider_subject.len() > 4096
                || proof.source_check_ref.is_empty()
                || proof.source_check_ref.len() > 4096
            {
                return Err(error(
                    ErrorCode::EvidenceUnverified,
                    "Trusted evidence proof mismatch.",
                ));
            }
            refresh_authority(
                self.store.as_ref(),
                self.evidence_manager.as_deref(),
                actor,
                &project,
                &item,
                &frozen,
            )
            .await?;
            if current != frozen {
                refresh_authority(
                    self.store.as_ref(),
                    self.evidence_manager.as_deref(),
                    actor,
                    &project,
                    &item,
                    &current,
                )
                .await?;
            }
            Some(proof)
        };
        let mut tx = self.store.begin_write().await?;
        let replay = context.replay::<Evidence>(&mut tx).await?;
        if manual {
            authorize(&mut tx, actor, &input.project_id, &["OWNER"]).await?;
        } else {
            let actual_item = tx
                .work_row(&project.id, &item.id)
                .await?
                .ok_or_else(not_found)?;
            let actual_generic = provider_request_authorization(
                &mut tx,
                actor,
                &actual_item,
                ProviderRequest {
                    candidate_epoch: item.candidate_epoch,
                    candidate_sha: item.candidate_sha.as_deref(),
                    kind: &enum_text(input.kind)?,
                    source: &input.source,
                    check_key: input.check_key.as_deref(),
                    allows_provider: true,
                    replay: replay.is_some(),
                },
            )
            .await?;
            if !actual_generic
                && (generic
                    || tx
                        .contributor_ids(&project.id, &run.id, &item.id)
                        .await?
                        .contains(&actor.principal_id))
            {
                return Err(error(
                    ErrorCode::Forbidden,
                    "Provider request authority changed.",
                ));
            }
        }
        if let Some(r) = replay {
            tx.commit().await?;
            return Ok(r);
        }
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_evidence_attest",
            &input.idempotency_key,
            &input,
        )?;
        if scoped_project(
            tx.project(&project.id).await?.ok_or_else(not_found)?,
            &run.repository_base_json,
        )? != project
            || tx.run_by_id(&project.id, &run.id).await?.as_ref() != Some(&run)
            || tx.work_row(&project.id, &item.id).await?.as_ref() != Some(&item)
        {
            return Err(error(
                ErrorCode::InvalidTransition,
                "State changed during attestation.",
            ));
        }
        if let Some((id, fence, ended)) = &reconciliation_binding {
            let e = tx
                .execution_row(&project.id, id)
                .await?
                .ok_or_else(not_found)?;
            if e.fence != *fence
                || e.principal_id == actor.principal_id
                || e.ended_at_ms != Some(*ended)
                || e.reconciliation_state != "PENDING"
            {
                return Err(error(
                    ErrorCode::InvalidTransition,
                    "Execution changed before attestation.",
                ));
            }
        }
        let mut row = EvidenceRow {
            id: new_id(),
            project_id: project.id.clone(),
            work_item_id: item.id.clone(),
            execution_id: input.execution_id,
            candidate_epoch: item.candidate_epoch,
            candidate_sha: item.candidate_sha.clone(),
            kind: enum_text(input.kind)?,
            source: input.source,
            check_key: input.check_key,
            external_ref: input
                .external_ref
                .as_ref()
                .map(|v| format!("unverified-sha256:{}", digest(v.as_bytes()))),
            uri: None,
            sha256: input.sha256,
            conclusion: enum_text(input.conclusion)?,
            metadata_json: canonical(
                &json!({"manual_attestation":manual,"reason":audit_reason(&input.reason),"reported_uri_sha256":input.uri.as_ref().map(|v|digest(v.as_bytes())),"manual_reconciliation_outcome":if manual && input.kind==EvidenceKind::Reconciliation{Some(input.source_check_ref.as_str())}else{None},"reconciliation_binding":reconciliation_binding}),
            )?,
            verification: "REPORTED".into(),
            source_check_ref: None,
            provider_subject: None,
            provider_revision: None,
            verified_by: None,
            verified_at_ms: None,
            created_by: actor.principal_id.clone(),
            created_at_ms: context.now,
        };
        if let Some(proof) = proof {
            row.verification = "VERIFIED".into();
            row.source_check_ref = Some(format!(
                "trusted-proof-sha256:{}",
                digest(proof.source_check_ref.as_bytes())
            ));
            row.provider_subject = Some(format!(
                "trusted-provider-sha256:{}",
                digest(proof.provider_subject.as_bytes())
            ));
            row.provider_revision = Some(proof.provider_revision);
            row.verified_by = Some(actor.principal_id.clone());
            row.verified_at_ms = Some(context.now);
        }
        tx.insert_evidence(&row).await?;
        // A late authoritative observation must not strand an already approved manual anchor.
        // Cancel only an unexecuted MANUAL_ACCEPT intent when the current evidence quorum is obsolete.
        if !manual
            && run.state == "ACTIVE"
            && item.role == "ANCHOR"
            && item.phase == "DELIVER"
            && item.state == "APPROVED"
        {
            let sha = item.candidate_sha.as_deref().ok_or_else(internal)?;
            let heads = tx
                .provider_heads(&project.id, &item.id, item.candidate_epoch, sha)
                .await?;
            let missing_review = if frozen.workflow.is_some() {
                !approval_quorum(
                    self.resource_manager.as_deref(),
                    &mut tx,
                    &item,
                    &frozen,
                    &current,
                    sha,
                )
                .await?
                    || blocking_findings(&mut tx, &item, &frozen, &current).await?
            } else {
                tx.approved_reviewers(&project.id, &item.id, item.candidate_epoch, sha, false)
                    .await?
                    .len()
                    < frozen
                        .review
                        .min_distinct_approvals
                        .max(current.review.min_distinct_approvals) as usize
            };
            if heads.iter().any(|h| h.conclusion != "PASS") || missing_review {
                let reopen_phase = if frozen.workflow.is_some() && !missing_review {
                    "VALIDATE"
                } else {
                    "REVIEW"
                };
                let open = tx.open_delivery(&project.id, &run.id).await?;
                let can_reopen = open
                    .as_ref()
                    .is_none_or(|d| matches!(d.state.as_str(), "AUTHORIZED" | "UNKNOWN"));
                if can_reopen {
                    if let Some(mut d) = open {
                        let rev = d.revision;
                        let manual = d.mode == "MANUAL_ACCEPT";
                        d.state = if manual { "CANCELLED" } else { "UNKNOWN" }.into();
                        d.revision += 1;
                        d.updated_at_ms = context.now;
                        d.ended_at_ms = manual.then_some(context.now);
                        d.reason = canonical(
                            &json!({"category":"EVIDENCE_REFRESH","summary":"authorization invalidated"}),
                        )?;
                        if !tx.settle_delivery(&d, rev).await? {
                            return Err(delivery_gate_error("Authorization changed."));
                        }
                    }
                    if !tx
                        .reopen_approved_review(
                            &project.id,
                            &item.id,
                            item.revision,
                            context.now,
                            reopen_phase,
                        )
                        .await?
                    {
                        return Err(delivery_gate_error("Anchor changed before reopening."));
                    }
                    tx.insert_event(&context.event(
                        &project.id,
                        "WORK_ITEM",
                        &item.id,
                        "REVIEW_REOPENED_FOR_EVIDENCE",
                        json!({"candidate_epoch":item.candidate_epoch,"phase":reopen_phase}),
                    ))
                    .await?;
                }
            }
        }
        let result = evidence_dto(&row)?;
        let event=context.event(&project.id,"EVIDENCE",&row.id,"EVIDENCE_ATTESTED",json!({"verification":row.verification,"kind":row.kind,"provider_revision":row.provider_revision,"manual":manual}));
        let response = context.finish(&mut tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }
}
