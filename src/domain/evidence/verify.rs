use super::*;
impl EvidenceDomain {
    /// Independent authorized verifier resolves an operator-owned provider record.
    pub async fn evidence_verify(
        &self,
        actor: &AuthContext,
        input: EvidenceVerify,
    ) -> ControlResult<ApiSuccess<Evidence>> {
        let mut pre = self.store.begin_read().await?;
        authorize(&mut pre, actor, &input.project_id, &[]).await?;
        key(&input.idempotency_key)?;
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_evidence_verify",
            &input.idempotency_key,
            &input,
        )?;
        let row = pre
            .evidence_row(&input.project_id, &input.evidence_id)
            .await?
            .ok_or_else(not_found)?;
        let item = pre
            .work_row(&input.project_id, &row.work_item_id)
            .await?
            .ok_or_else(not_found)?;
        let replay = context.replay::<Evidence>(&mut pre).await?;
        let generic = provider_request_authorization(
            &mut pre,
            actor,
            &item,
            ProviderRequest {
                candidate_epoch: row.candidate_epoch,
                candidate_sha: row.candidate_sha.as_deref(),
                kind: &row.kind,
                source: &row.source,
                check_key: row.check_key.as_deref(),
                allows_provider: input.verification == EvidenceVerification::Verified,
                replay: replay.is_some(),
            },
        )
        .await?;
        if row.candidate_epoch > 0
            && !generic
            && pre
                .contributor_ids(&input.project_id, &item.run_id, &item.id)
                .await?
                .contains(&actor.principal_id)
        {
            return Err(error(
                ErrorCode::Forbidden,
                "Candidate contributors cannot independently verify their own work.",
            ));
        }
        if !generic && row.created_by == actor.principal_id {
            return Err(error(
                ErrorCode::Forbidden,
                "Independent evidence verification is required.",
            ));
        }
        if let Some(result) = replay {
            pre.commit().await?;
            return Ok(result);
        }
        if row.verification != "REPORTED" {
            return Err(error(
                ErrorCode::InvalidTransition,
                "Evidence verification is already settled.",
            ));
        }
        let project = pre
            .project(&input.project_id)
            .await?
            .ok_or_else(not_found)?;
        let bound_item = pre
            .work_row(&project.id, &row.work_item_id)
            .await?
            .ok_or_else(not_found)?;
        let bound_run = pre
            .run_by_id(&project.id, &bound_item.run_id)
            .await?
            .ok_or_else(not_found)?;
        let project = scoped_project(project, &bound_run.repository_base_json)?;
        let source = if input.verification == EvidenceVerification::Verified {
            Some(
                pre.candidate_source(&project.id, &row.work_item_id, row.candidate_epoch)
                    .await?
                    .ok_or_else(internal)?,
            )
        } else {
            None
        };
        pre.commit().await?;
        bounded_nonempty(&input.reason, 4096, "reason")?;
        bounded_nonempty(&input.source_check_ref, 512, "source_check_ref")?;
        let proof = match input.verification {
            EvidenceVerification::Verified => {
                let expected = crate::manager::EvidenceExpectation {
                    repository_url: project.repository_url.clone(),
                    project_id: project.id.clone(),
                    work_item_id: row.work_item_id.clone(),
                    candidate_sha: row
                        .candidate_sha
                        .clone()
                        .ok_or_else(|| invalid("candidate_sha"))?,
                    candidate_epoch: row.candidate_epoch,
                    kind: row.kind.clone(),
                    source: row.source.clone(),
                    check_key: row.check_key.clone().ok_or_else(|| invalid("check_key"))?,
                    conclusion: row.conclusion.clone(),
                    sha256: row.sha256.clone(),
                };
                let manager = self.evidence_manager.as_ref().ok_or_else(|| {
                    error(
                        ErrorCode::EvidenceUnverified,
                        "Independent trusted evidence manager required.",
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
                        "Provider proof did not match the exact report.",
                    ));
                }
                Some(proof)
            }
            EvidenceVerification::Rejected => None,
            EvidenceVerification::Reported => return Err(invalid("verification")),
        };
        let mut tx = self.store.begin_write().await?;
        authorize(&mut tx, actor, &input.project_id, &[]).await?;
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_evidence_verify",
            &input.idempotency_key,
            &input,
        )?;
        let mut current = tx
            .evidence_row(&input.project_id, &input.evidence_id)
            .await?
            .ok_or_else(not_found)?;
        let actual_item = tx
            .work_row(&input.project_id, &current.work_item_id)
            .await?
            .ok_or_else(not_found)?;
        let replay = context.replay::<Evidence>(&mut tx).await?;
        let actual_generic = provider_request_authorization(
            &mut tx,
            actor,
            &actual_item,
            ProviderRequest {
                candidate_epoch: current.candidate_epoch,
                candidate_sha: current.candidate_sha.as_deref(),
                kind: &current.kind,
                source: &current.source,
                check_key: current.check_key.as_deref(),
                allows_provider: input.verification == EvidenceVerification::Verified,
                replay: replay.is_some(),
            },
        )
        .await?;
        if !actual_generic
            && (generic
                || current.created_by == actor.principal_id
                || (current.candidate_epoch > 0
                    && tx
                        .contributor_ids(&input.project_id, &actual_item.run_id, &actual_item.id)
                        .await?
                        .contains(&actor.principal_id)))
        {
            return Err(error(
                ErrorCode::Forbidden,
                "Independent evidence verification is required.",
            ));
        }
        if let Some(result) = replay {
            tx.commit().await?;
            return Ok(result);
        }
        if current != row || current.verification != "REPORTED" {
            return Err(error(
                ErrorCode::InvalidTransition,
                "Evidence changed during verification.",
            ));
        }
        if let Some(proof) = proof {
            current.provider_subject = Some(format!(
                "trusted-provider-sha256:{}",
                digest(proof.provider_subject.as_bytes())
            ));
            current.provider_revision = Some(proof.provider_revision);
            current.source_check_ref = Some(format!(
                "trusted-proof-sha256:{}",
                digest(proof.source_check_ref.as_bytes())
            ));
            current.verification = "VERIFIED".into();
        } else {
            current.verification = "REJECTED".into();
            current.source_check_ref = Some(format!(
                "independent-rejection-sha256:{}",
                digest(input.source_check_ref.as_bytes())
            ));
        }
        current.verified_by = Some(actor.principal_id.clone());
        current.verified_at_ms = Some(context.now);
        if !tx.update_evidence_verification(&current).await? {
            return Err(error(
                ErrorCode::InvalidTransition,
                "Evidence changed during verification.",
            ));
        }
        let result = evidence_dto(&current)?;
        let event=context.event(&project.id,"EVIDENCE",&current.id,"EVIDENCE_VERIFICATION_SETTLED",json!({"verification":current.verification,"provider_revision":current.provider_revision,"reason":audit_reason(&input.reason)}));
        let response = context.finish(&mut tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }
}
