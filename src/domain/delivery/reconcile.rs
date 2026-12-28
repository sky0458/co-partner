use super::*;
impl DeliveryDomain {
    pub(in crate::domain::delivery) async fn reconcile_external_no_effect(
        &self,
        actor: &AuthContext,
        input: DeliveryConfirm,
        initial: DeliveryRow,
    ) -> ControlResult<ApiSuccess<DeliveryResult>> {
        let ctx = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_delivery_confirm",
            &input.idempotency_key,
            &input,
        )?;
        if input.observed_sha.is_some()
            || input.external_ref.is_some()
            || !input.evidence_ids.is_empty()
            || initial.mode != "VERIFIED_MERGE"
            || initial.observed_sha.is_some()
            || initial.external_ref.is_some()
        {
            return Err(delivery_gate_error(
                "No-effect reconciliation must not contradict observed external facts.",
            ));
        }
        let mut read = self.store.begin_read().await?;
        authorize(&mut read, actor, &input.project_id, &["OWNER"]).await?;
        if let Some(d) = read.delivery(&input.project_id, &input.delivery_id).await? {
            check_delivery_capabilities(&mut read, actor, &input.project_id, &d.run_id).await?;
        }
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
        if !matches!(op.0.as_str(), "INTENDED" | "UNKNOWN") || op.2.is_some() {
            return Err(delivery_gate_error("Actual effect already observed."));
        }
        let summary: Value = serde_json::from_str(&op.1).map_err(|_| internal())?;
        let token = summary["no_effect_token"].as_str().ok_or_else(|| {
            delivery_gate_error(
                "No trusted append-only no-effect baseline available; hold remains.",
            )
        })?;
        self.delivery_manager
            .as_ref()
            .ok_or_else(|| delivery_gate_error("Trusted reconciliation provider required."))?
            .verify_no_effect(
                &project.repository_url,
                &initial.target_ref,
                &initial.expected_target_sha,
                &initial.candidate_sha,
                token,
            )
            .await?;
        let mut tx = self.store.begin_write().await?;
        authorize(&mut tx, actor, &input.project_id, &["OWNER"]).await?;
        if let Some(d) = tx.delivery(&input.project_id, &input.delivery_id).await? {
            check_delivery_capabilities(&mut tx, actor, &input.project_id, &d.run_id).await?;
        }
        if let Some(result) = ctx.replay(&mut tx).await? {
            tx.commit().await?;
            return Ok(result);
        }
        let mut row = tx
            .delivery(&initial.project_id, &initial.id)
            .await?
            .ok_or_else(not_found)?;
        if row != initial
            || tx
                .delivery_operation(&row.project_id, &row.id)
                .await?
                .as_ref()
                != Some(&op)
        {
            return Err(delivery_gate_error("Delivery or external intent changed."));
        }
        let expected = row.revision;
        row.revision += 1;
        row.state = "FAILED".into();
        row.confirmed_by = Some(actor.principal_id.clone());
        row.updated_at_ms = ctx.now;
        row.ended_at_ms = Some(ctx.now);
        row.reason = canonical(&audit_reason(&input.reason))?;
        let summary = canonical(
            &json!({"authorization":summary,"fact":"NO_TARGET_EFFECT","observed_at_ms":ctx.now}),
        )?;
        if !tx
            .record_delivery_operation(&row, "FAILED", None, &summary)
            .await?
            || !tx.settle_delivery(&row, expected).await?
        {
            return Err(delivery_gate_error("External reconciliation changed."));
        }
        let mut run = tx
            .run_by_id(&row.project_id, &row.run_id)
            .await?
            .ok_or_else(internal)?;
        if run.state == "CANCELLING"
            && tx
                .pending_run_reconciliation(&row.project_id, &row.run_id)
                .await?
                .is_empty()
        {
            let revision = run.revision;
            run.revision += 1;
            run.state = "CANCELLED".into();
            run.ended_at_ms = Some(ctx.now);
            if !tx.set_run_control(&run, revision, ctx.now).await? {
                return Err(delivery_gate_error("Run changed."));
            }
        }
        let result = DeliveryResult {
            delivery: delivery_dto(&row)?,
            run: run_dto(&run)?,
        };
        let event = ctx.event(
            &row.project_id,
            "DELIVERY",
            &row.id,
            "EXTERNAL_NO_EFFECT_CONFIRMED",
            json!({"state":row.state,"reason":audit_reason(&input.reason)}),
        );
        let response = ctx.finish(&mut tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }
}
