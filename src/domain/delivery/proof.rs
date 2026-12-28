use super::*;
impl DeliveryDomain {
    pub(in crate::domain::delivery) async fn delivery_proof(
        &self,
        actor: &AuthContext,
        project_id: &str,
        run_id: &str,
        sha: &str,
        target: &str,
        mode: DeliveryMode,
    ) -> ControlResult<DeliveryProof> {
        let mut tx = self.store.begin_read().await?;
        authorize(&mut tx, actor, project_id, &["OWNER"]).await?;
        let project = tx.project(project_id).await?.ok_or_else(not_found)?;
        let run = tx
            .run_by_id(project_id, run_id)
            .await?
            .ok_or_else(not_found)?;
        let project = scoped_project(project, &run.repository_base_json)?;
        let item = tx
            .work_row(project_id, &run.delivery_item_id)
            .await?
            .ok_or_else(internal)?;
        if !project.enabled
            || run.state != "ACTIVE"
            || !run.base_verified
            || item.state != "APPROVED"
            || item.phase != "DELIVER"
            || item.role != "ANCHOR"
            || item.candidate_sha.as_deref() != Some(sha)
        {
            return Err(delivery_gate_error(
                "Run and exact anchor candidate are not eligible.",
            ));
        }
        let source = tx
            .candidate_source(project_id, &item.id, item.candidate_epoch)
            .await?
            .ok_or_else(internal)?;
        let frozen = policy_dto(
            &tx.policy(project_id, run.policy_version)
                .await?
                .ok_or_else(internal)?,
        )?
        .policy;
        let current = policy_dto(
            &tx.policy(project_id, project.policy_version)
                .await?
                .ok_or_else(internal)?,
        )?
        .policy;
        let deps = tx
            .dependency_outputs(project_id, run_id, &item.id)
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
        tx.commit().await?;
        if !frozen.delivery.allowed_modes.contains(&mode)
            || !current.delivery.allowed_modes.contains(&mode)
        {
            return Err(delivery_gate_error(
                "Mode not allowed by frozen/current policy.",
            ));
        }
        let git = self
            .git
            .as_ref()
            .ok_or_else(|| delivery_gate_error("Trusted Git required."))?;
        let git_proof = git
            .verify_candidate(
                &project.repository_url,
                &project.target_ref,
                &run.base_sha,
                &source.work_ref,
                sha,
                &deps,
            )
            .await?;
        if git_proof.base_sha != run.base_sha
            || git_proof.candidate_sha != sha
            || git_proof.work_ref != source.work_ref
            || git_proof.dependency_shas != deps
        {
            return Err(delivery_gate_error("Candidate proof mismatch."));
        }
        validate_candidate_paths(&item, &current, &git_proof)?;
        let authority = refresh_authority(
            self.store.as_ref(),
            self.evidence_manager.as_deref(),
            actor,
            &project,
            &item,
            &frozen,
        )
        .await?;
        let current_authority = if current == frozen {
            authority.clone()
        } else {
            refresh_authority(
                self.store.as_ref(),
                self.evidence_manager.as_deref(),
                actor,
                &project,
                &item,
                &current,
            )
            .await?
        };
        // Observe exact target last, after evidence and immutable source verification.
        let actual = git
            .verify_base(&project.repository_url, &project.target_ref, &run.base_sha)
            .await?;
        validate_base_proof(&run.base_sha, &actual)?;
        if actual.target_sha != target {
            return Err(delivery_gate_error("Trusted target reference changed."));
        }
        Ok(DeliveryProof {
            project,
            run,
            item,
            source,
            frozen,
            current,
            authority,
            current_authority,
            deps,
        })
    }
}
