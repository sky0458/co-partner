use super::*;
impl DeliveryDomain {
    /// Explicit new OWNER authorization of an already observed exact external result.
    /// The original historical operation remains immutable; no external action is replayed.
    pub(in crate::domain::delivery) async fn reauthorize_observed_delivery(
        &self,
        actor: &AuthContext,
        input: DeliveryPrepare,
        initial: DeliveryRow,
    ) -> ControlResult<ApiSuccess<Delivery>> {
        let ctx = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_delivery_prepare",
            &input.idempotency_key,
            &input,
        )?;
        if enum_text(input.mode)? != initial.mode
            || input.candidate_sha != initial.candidate_sha
            || input.expected_target_sha != initial.expected_target_sha
        {
            return Err(delivery_gate_error(
                "Reauthorization must name original exact intent.",
            ));
        }
        let observed = initial.observed_sha.as_ref().ok_or_else(internal)?;
        let manager = self
            .delivery_manager
            .as_ref()
            .ok_or_else(|| delivery_gate_error("Trusted delivery provider required."))?;
        let mut read = self.store.begin_read().await?;
        authorize(&mut read, actor, &input.project_id, &["OWNER"]).await?;
        check_delivery_capabilities(&mut read, actor, &input.project_id, &input.run_id).await?;
        let project = read
            .project(&input.project_id)
            .await?
            .ok_or_else(not_found)?;
        let bound = read
            .run_by_id(&project.id, &initial.run_id)
            .await?
            .ok_or_else(not_found)?;
        let project = scoped_project(project, &bound.repository_base_json)?;
        let op = read
            .delivery_operation(&initial.project_id, &initial.id)
            .await?
            .ok_or_else(internal)?;
        read.commit().await?;
        if op.0 != "SUCCEEDED" || op.2 != initial.external_ref {
            return Err(delivery_gate_error("No verified historical delivery fact."));
        }
        let summary: Value = serde_json::from_str(&op.1).map_err(|_| internal())?;
        let artifacts: Vec<String> =
            serde_json::from_value(summary["expected_artifact_sha256"].clone())
                .map_err(|_| internal())?;
        let fact = if input.mode == DeliveryMode::VerifiedMerge {
            manager
                .observe_merge(
                    &project.repository_url,
                    &initial.target_ref,
                    &initial.expected_target_sha,
                    &initial.candidate_sha,
                )
                .await?
        } else {
            let release_id = initial
                .external_ref
                .as_deref()
                .and_then(|v| v.strip_prefix("github-release:"))
                .ok_or_else(internal)?;
            manager
                .observe_release(
                    &project.repository_url,
                    &initial.target_ref,
                    &initial.expected_target_sha,
                    &initial.candidate_sha,
                    &crate::manager::ReleaseExpectation {
                        release_id: release_id.into(),
                        authorized_at_ms: summary["authorized_at_ms"]
                            .as_i64()
                            .ok_or_else(internal)?,
                        artifact_sha256: artifacts.clone(),
                    },
                )
                .await?
        };
        if fact.repository_url != project.repository_url
            || fact.target_ref != initial.target_ref
            || fact.expected_target_sha != initial.expected_target_sha
            || fact.candidate_sha != initial.candidate_sha
            || fact.observed_sha != *observed
            || Some(&fact.provider_ref) != initial.external_ref.as_ref()
            || fact.artifact_digests != artifacts
        {
            return Err(delivery_gate_error(
                "Current external result differs from recorded fact.",
            ));
        }
        let proof = self
            .delivery_proof(
                actor,
                &input.project_id,
                &input.run_id,
                &input.candidate_sha,
                observed,
                input.mode,
            )
            .await?;
        let mut tx = self.store.begin_write().await?;
        authorize(&mut tx, actor, &input.project_id, &["OWNER"]).await?;
        check_delivery_capabilities(&mut tx, actor, &input.project_id, &input.run_id).await?;
        if let Some(result) = ctx.replay(&mut tx).await? {
            tx.commit().await?;
            return Ok(result);
        }
        let mut row = tx
            .delivery(&initial.project_id, &initial.id)
            .await?
            .ok_or_else(not_found)?;
        if row != initial
            || proof.run.revision
                != positive_integer(&input.expected_revision, "expected_revision")?
            || proof.item.candidate_epoch != row.candidate_epoch
        {
            return Err(delivery_gate_error("Delivery or run changed."));
        }
        delivery_gate(self.resource_manager.as_deref(), &mut tx, &proof).await?;
        if input.mode == DeliveryMode::VerifiedRelease
            && approved_artifacts(&mut tx, &row, &proof).await? != artifacts
        {
            return Err(delivery_gate_error("Approved artifacts changed."));
        }
        let expected = row.revision;
        row.revision += 1;
        row.authorized_by = actor.principal_id.clone();
        row.state = "AUTHORIZED".into();
        row.updated_at_ms = ctx.now;
        row.reason = canonical(&audit_reason(&input.reason))?;
        if !tx.reauthorize_delivery(&row, expected).await? {
            return Err(delivery_gate_error("Delivery changed."));
        }
        let result = delivery_dto(&row)?;
        let event=ctx.event(&row.project_id,"DELIVERY",&row.id,"OBSERVED_DELIVERY_REAUTHORIZED",json!({"observed_sha":row.observed_sha,"previous_authorized_by":initial.authorized_by,"reason":audit_reason(&input.reason)}));
        let response = ctx.finish(&mut tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }
}
