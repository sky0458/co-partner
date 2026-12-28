use super::*;
impl DeliveryDomain {
    /// Manual owner acceptance is an authorization record, not a merge or release.
    pub async fn delivery_prepare(
        &self,
        actor: &AuthContext,
        input: DeliveryPrepare,
    ) -> ControlResult<ApiSuccess<Delivery>> {
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_delivery_prepare",
            &input.idempotency_key,
            &input,
        )?;
        key(&input.idempotency_key)?;
        bounded_nonempty(&input.reason, 4096, "reason")?;
        let mut read = self.store.begin_read().await?;
        authorize(&mut read, actor, &input.project_id, &["OWNER"]).await?;
        check_delivery_capabilities(&mut read, actor, &input.project_id, &input.run_id).await?;
        if let Some(r) = context.replay(&mut read).await? {
            read.commit().await?;
            return Ok(r);
        }
        let run = read
            .run_by_id(&input.project_id, &input.run_id)
            .await?
            .ok_or_else(not_found)?;
        if run.revision != positive_integer(&input.expected_revision, "expected_revision")? {
            return Err(error(ErrorCode::RevisionConflict, "Run revision changed."));
        }
        let open = read.open_delivery(&input.project_id, &run.id).await?;
        if let Some(d) = open {
            read.commit().await?;
            if d.state == "UNKNOWN"
                && d.mode != "MANUAL_ACCEPT"
                && d.observed_sha.is_some()
                && d.external_ref.is_some()
            {
                return self.reauthorize_observed_delivery(actor, input, d).await;
            }
            return Err(delivery_gate_error(
                "An unresolved authorization already exists.",
            ));
        }
        read.commit().await?;
        let proof = self
            .delivery_proof(
                actor,
                &input.project_id,
                &run.id,
                &input.candidate_sha,
                &input.expected_target_sha,
                input.mode,
            )
            .await?;
        let mut no_effect_token = None;
        if input.mode != DeliveryMode::ManualAccept {
            let manager = self.delivery_manager.as_ref().ok_or_else(|| {
                delivery_gate_error("Trusted external delivery provider required.")
            })?;
            if !manager.supports_mode(input.mode) {
                return Err(delivery_gate_error(
                    "Trusted authority does not support requested mode.",
                ));
            }
            manager
                .verify_target(
                    &proof.project.repository_url,
                    &proof.project.target_ref,
                    &input.expected_target_sha,
                    &input.candidate_sha,
                )
                .await?;
            if input.mode == DeliveryMode::VerifiedMerge {
                no_effect_token = manager
                    .capture_no_effect_token(
                        &proof.project.repository_url,
                        &proof.project.target_ref,
                        &input.expected_target_sha,
                        &input.candidate_sha,
                    )
                    .await?;
            }
        }
        let mut tx = self.store.begin_write().await?;
        authorize(&mut tx, actor, &input.project_id, &["OWNER"]).await?;
        check_delivery_capabilities(&mut tx, actor, &input.project_id, &input.run_id).await?;
        if let Some(r) = context.replay(&mut tx).await? {
            tx.commit().await?;
            return Ok(r);
        }
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_delivery_prepare",
            &input.idempotency_key,
            &input,
        )?;
        delivery_gate(self.resource_manager.as_deref(), &mut tx, &proof).await?;
        if proof.run.revision != positive_integer(&input.expected_revision, "expected_revision")? {
            return Err(error(ErrorCode::RevisionConflict, "Run revision changed."));
        }
        if tx
            .open_delivery(&input.project_id, &run.id)
            .await?
            .is_some()
        {
            return Err(delivery_gate_error(
                "An unresolved authorization already exists.",
            ));
        }
        let row = DeliveryRow {
            id: new_id(),
            project_id: input.project_id.clone(),
            run_id: run.id.clone(),
            work_item_id: proof.item.id.clone(),
            candidate_epoch: proof.item.candidate_epoch,
            candidate_sha: input.candidate_sha,
            target_ref: proof.project.target_ref.clone(),
            expected_target_sha: input.expected_target_sha,
            mode: enum_text(input.mode)?,
            state: "AUTHORIZED".into(),
            authorized_by: actor.principal_id.clone(),
            confirmed_by: None,
            external_ref: None,
            observed_sha: None,
            reason: canonical(&audit_reason(&input.reason))?,
            revision: 1,
            created_at_ms: context.now,
            updated_at_ms: context.now,
            ended_at_ms: None,
        };
        tx.insert_delivery(&row).await?;
        if input.mode != DeliveryMode::ManualAccept {
            let artifacts = if input.mode == DeliveryMode::VerifiedRelease {
                approved_artifacts(&mut tx, &row, &proof).await?
            } else {
                vec![]
            };
            let summary = canonical(
                &json!({"expected_artifact_sha256":artifacts,"authorized_at_ms":row.created_at_ms,"no_effect_token":no_effect_token}),
            )?;
            let hash=digest(canonical(&json!({"project_id":row.project_id,"run_id":row.run_id,"candidate_epoch":row.candidate_epoch,"candidate_sha":row.candidate_sha,"target_ref":row.target_ref,"expected_target_sha":row.expected_target_sha,"mode":row.mode,"authorization":summary}))?.as_bytes());
            tx.insert_delivery_operation(&row, &hash, &summary).await?;
        }
        let result = delivery_dto(&row)?;
        let event=context.event(&row.project_id,"DELIVERY",&row.id,"DELIVERY_AUTHORIZED",json!({"mode":row.mode,"candidate_sha":row.candidate_sha,"reason":audit_reason(&input.reason)}));
        let response = context.finish(&mut tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }
}
