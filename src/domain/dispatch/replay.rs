use super::*;
impl DispatchDomain {
    pub(in crate::domain::dispatch) async fn reverify_claim_replay(
        &self,
        actor: &AuthContext,
        project: &str,
        response: ApiSuccess<ClaimResult>,
    ) -> ControlResult<ApiSuccess<ClaimResult>> {
        if let ClaimResult::Claimed { assignment, .. } = &response.result {
            let manager = self.git.as_ref().ok_or_else(|| {
                error(
                    ErrorCode::EvidenceUnverified,
                    "Trusted Git is required to resume an assignment.",
                )
            })?;
            let spec = &assignment.workspace_spec;
            let proof = manager
                .verify_base(&spec.repository_url, &spec.target_ref, &spec.base_sha)
                .await?;
            validate_base_proof(&spec.base_sha, &proof)?;
            if let Some(source) = &spec.candidate_source_ref {
                let deps: Vec<_> = assignment
                    .dependency_outputs
                    .iter()
                    .map(|d| d.sha.clone())
                    .collect();
                let verified = manager
                    .verify_candidate(
                        &spec.repository_url,
                        &spec.target_ref,
                        &spec.base_sha,
                        source,
                        &spec.checkout_sha,
                        &deps,
                    )
                    .await?;
                if verified.candidate_sha != spec.checkout_sha
                    || verified.base_sha != spec.base_sha
                    || verified.work_ref != *source
                    || verified.dependency_shas != deps
                {
                    return Err(error(
                        ErrorCode::EvidenceUnverified,
                        "Candidate proof no longer matches replay.",
                    ));
                }
            }

            let authority = if assignment.execution.phase == WorkPhase::Review {
                let mut read = self.store.begin_read().await?;
                let p = read.project(project).await?.ok_or_else(not_found)?;
                let item = read
                    .work_row(project, &assignment.work_item.id)
                    .await?
                    .ok_or_else(not_found)?;
                let run = read
                    .run_by_id(project, &item.run_id)
                    .await?
                    .ok_or_else(internal)?;
                let frozen = policy_dto(
                    &read
                        .policy(project, run.policy_version)
                        .await?
                        .ok_or_else(internal)?,
                )?
                .policy;
                read.commit().await?;
                if frozen.workflow.is_none() {
                    Some(
                        refresh_authority(
                            self.store.as_ref(),
                            self.evidence_manager.as_deref(),
                            actor,
                            &p,
                            &item,
                            &frozen,
                        )
                        .await?,
                    )
                } else {
                    None
                }
            } else {
                None
            };
            let mut tx = self.store.begin_read().await?;
            verify_claim_replay(
                self.resource_manager.as_deref(),
                &mut tx,
                actor,
                project,
                &response,
            )
            .await?;
            if let Some(authority) = authority.as_ref() {
                let item = tx
                    .work_row(project, &assignment.work_item.id)
                    .await?
                    .ok_or_else(not_found)?;
                let run = tx
                    .run_by_id(project, &item.run_id)
                    .await?
                    .ok_or_else(internal)?;
                let frozen = policy_dto(
                    &tx.policy(project, run.policy_version)
                        .await?
                        .ok_or_else(internal)?,
                )?
                .policy;
                let rows = tx
                    .candidate_evidence(
                        project,
                        &item.id,
                        item.candidate_epoch,
                        item.candidate_sha.as_deref().ok_or_else(internal)?,
                    )
                    .await?;
                let heads = tx
                    .provider_heads(
                        project,
                        &item.id,
                        item.candidate_epoch,
                        item.candidate_sha.as_deref().ok_or_else(internal)?,
                    )
                    .await?;
                evidence_gate(&rows, &frozen, authority, &heads)?;
            }

            tx.commit().await?;
        }
        Ok(response)
    }
}
