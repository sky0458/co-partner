use super::*;
impl DeliveryDomain {
    pub async fn delivery_confirm(
        &self,
        actor: &AuthContext,
        input: DeliveryConfirm,
    ) -> ControlResult<ApiSuccess<DeliveryResult>> {
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_delivery_confirm",
            &input.idempotency_key,
            &input,
        )?;
        key(&input.idempotency_key)?;
        bounded_nonempty(&input.reason, 4096, "reason")?;
        {
            let mut read = self.store.begin_read().await?;
            authorize(&mut read, actor, &input.project_id, &["OWNER"]).await?;
            if let Some(d) = read.delivery(&input.project_id, &input.delivery_id).await? {
                check_delivery_capabilities(&mut read, actor, &input.project_id, &d.run_id).await?;
            }
            if let Some(result) = context.replay(&mut read).await? {
                read.commit().await?;
                return Ok(result);
            }
            let row = read
                .delivery(&input.project_id, &input.delivery_id)
                .await?
                .ok_or_else(not_found)?;
            read.commit().await?;
            if row.mode != "MANUAL_ACCEPT" {
                return self.confirm_external_delivery(actor, input, row).await;
            }
        }
        if input.outcome == DeliveryOutcome::Unknown {
            return Err(delivery_gate_error("MANUAL_ACCEPT cannot produce unknown external side effects; use FAILED or ACCEPTED."));
        }
        if input.external_ref.is_some() {
            return Err(delivery_gate_error(
                "Unverified external references are not accepted for manual delivery.",
            ));
        }
        let mut read = self.store.begin_read().await?;
        authorize(&mut read, actor, &input.project_id, &["OWNER"]).await?;
        if let Some(d) = read.delivery(&input.project_id, &input.delivery_id).await? {
            check_delivery_capabilities(&mut read, actor, &input.project_id, &d.run_id).await?;
        }
        if let Some(r) = context.replay(&mut read).await? {
            read.commit().await?;
            return Ok(r);
        }
        let initial = read
            .delivery(&input.project_id, &input.delivery_id)
            .await?
            .ok_or_else(not_found)?;
        if initial.mode != "MANUAL_ACCEPT" || initial.state != "AUTHORIZED" {
            return Err(delivery_gate_error(
                "Current manual authorization required.",
            ));
        }
        if initial.revision != positive_integer(&input.expected_revision, "expected_revision")? {
            return Err(error(
                ErrorCode::RevisionConflict,
                "Delivery revision changed.",
            ));
        }
        read.commit().await?;
        let proof = if input.outcome == DeliveryOutcome::Accepted {
            if input.observed_sha.as_ref() != Some(&initial.candidate_sha) {
                return Err(error(
                    ErrorCode::CandidateMismatch,
                    "Manual acceptance must explicitly name the authorized candidate.",
                ));
            }
            Some(
                self.delivery_proof(
                    actor,
                    &input.project_id,
                    &initial.run_id,
                    &initial.candidate_sha,
                    &initial.expected_target_sha,
                    DeliveryMode::ManualAccept,
                )
                .await?,
            )
        } else {
            if input.observed_sha.is_some() || !input.evidence_ids.is_empty() {
                return Err(invalid("evidence_ids"));
            }
            None
        };
        let mut tx = self.store.begin_write().await?;
        authorize(&mut tx, actor, &input.project_id, &["OWNER"]).await?;
        if let Some(d) = tx.delivery(&input.project_id, &input.delivery_id).await? {
            check_delivery_capabilities(&mut tx, actor, &input.project_id, &d.run_id).await?;
        }
        if let Some(r) = context.replay(&mut tx).await? {
            tx.commit().await?;
            return Ok(r);
        }
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_delivery_confirm",
            &input.idempotency_key,
            &input,
        )?;
        let mut row = tx
            .delivery(&input.project_id, &input.delivery_id)
            .await?
            .ok_or_else(not_found)?;
        if row != initial {
            return Err(delivery_gate_error("Delivery changed during verification."));
        }
        let mut run = tx
            .run_by_id(&row.project_id, &row.run_id)
            .await?
            .ok_or_else(internal)?;
        let expected = row.revision;
        row.revision = expected.checked_add(1).ok_or_else(internal)?;
        row.state = enum_text(input.outcome)?;
        row.confirmed_by = Some(actor.principal_id.clone());
        row.observed_sha = input.observed_sha;
        row.reason = canonical(&audit_reason(&input.reason))?;
        row.updated_at_ms = context.now;
        row.ended_at_ms = if input.outcome == DeliveryOutcome::Unknown {
            None
        } else {
            Some(context.now)
        };
        if let Some(proof) = proof {
            delivery_gate(self.resource_manager.as_deref(), &mut tx, &proof).await?;
            if !tx
                .roles(&row.project_id, &row.authorized_by)
                .await?
                .iter()
                .any(|r| r == "OWNER")
                || !tx
                    .principal(&row.authorized_by)
                    .await?
                    .is_some_and(|p| p.enabled)
            {
                return Err(delivery_gate_error(
                    "Original authorization no longer valid.",
                ));
            }
            let evidence = tx
                .candidate_evidence(
                    &row.project_id,
                    &row.work_item_id,
                    row.candidate_epoch,
                    &row.candidate_sha,
                )
                .await?;
            let heads = tx
                .provider_heads(
                    &row.project_id,
                    &row.work_item_id,
                    row.candidate_epoch,
                    &row.candidate_sha,
                )
                .await?;
            let ids: BTreeSet<_> = input.evidence_ids.iter().cloned().collect();
            if ids.len() != input.evidence_ids.len() || ids.len() > 1000 {
                return Err(invalid("evidence_ids"));
            }
            for id in &ids {
                if !evidence
                    .iter()
                    .any(|e| &e.id == id && e.verification == "VERIFIED" && head_matches(e, &heads))
                {
                    return Err(delivery_gate_error(
                        "Delivery evidence is not current and independently verified.",
                    ));
                }
            }
            // Persist the evidence actually used, regardless of whether the owner lists it.
            for e in evidence
                .iter()
                .filter(|e| e.verification == "VERIFIED" && head_matches(e, &heads))
            {
                tx.link_delivery_evidence(&row, &e.id).await?;
            }
            if !tx
                .finish_delivery_run(&proof.run, &proof.item, context.now)
                .await?
            {
                return Err(delivery_gate_error("Run changed before completion."));
            }
            run = tx
                .run_by_id(&row.project_id, &row.run_id)
                .await?
                .ok_or_else(internal)?;
        }
        if !tx.settle_delivery(&row, expected).await? {
            return Err(delivery_gate_error("Delivery changed before commit."));
        }
        let result = DeliveryResult {
            delivery: delivery_dto(&row)?,
            run: run_dto(&run)?,
        };
        let event=context.event(&row.project_id,"DELIVERY",&row.id,"DELIVERY_CONFIRMED",json!({"state":row.state,"mode":row.mode,"observed_sha":row.observed_sha,"reason":audit_reason(&input.reason)}));
        let response = context.finish(&mut tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }
}
