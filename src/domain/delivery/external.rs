use super::*;
impl DeliveryDomain {
    /// Observe an external result, persist the factual receipt even when current
    /// authorization/evidence is no longer sufficient to accept the run.
    pub(in crate::domain::delivery) async fn confirm_external_delivery(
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
        let revision = positive_integer(&input.expected_revision, "expected_revision")?;
        if !matches!(initial.state.as_str(), "AUTHORIZED" | "UNKNOWN")
            || initial.revision != revision
        {
            return Err(delivery_gate_error(
                "External delivery intent is not current.",
            ));
        }
        if input.outcome == DeliveryOutcome::Failed {
            return self
                .reconcile_external_no_effect(actor, input, initial)
                .await;
        }
        let mut pre = self.store.begin_read().await?;
        authorize(&mut pre, actor, &input.project_id, &["OWNER"]).await?;
        check_delivery_capabilities(&mut pre, actor, &input.project_id, &initial.run_id).await?;
        let project = pre
            .project(&input.project_id)
            .await?
            .ok_or_else(not_found)?;
        let bound = pre
            .run_by_id(&project.id, &initial.run_id)
            .await?
            .ok_or_else(not_found)?;
        let project = scoped_project(project, &bound.repository_base_json)?;
        let op = pre
            .delivery_operation(&initial.project_id, &initial.id)
            .await?
            .ok_or_else(internal)?;
        pre.commit().await?;
        let previous: Value = serde_json::from_str(&op.1).map_err(|_| internal())?;
        let artifacts: Vec<String> =
            serde_json::from_value(previous["expected_artifact_sha256"].clone())
                .map_err(|_| internal())?;
        let authorized_at = previous["authorized_at_ms"].as_i64().ok_or_else(internal)?;
        let mode: DeliveryMode =
            serde_json::from_value(json!(initial.mode)).map_err(|_| internal())?;
        let mut observed = None;
        let mut proof = None;
        if input.outcome == DeliveryOutcome::Accepted {
            let manager = self.delivery_manager.as_ref().ok_or_else(|| {
                delivery_gate_error("Trusted external delivery manager required.")
            })?;
            let fact = if mode == DeliveryMode::VerifiedMerge {
                if input.external_ref.is_some() {
                    return Err(invalid("external_ref"));
                }
                manager
                    .observe_merge(
                        &project.repository_url,
                        &initial.target_ref,
                        &initial.expected_target_sha,
                        &initial.candidate_sha,
                    )
                    .await?
            } else {
                let release_id = input
                    .external_ref
                    .as_deref()
                    .and_then(|v| v.strip_prefix("github-release:"))
                    .ok_or_else(|| invalid("external_ref"))?;
                manager
                    .observe_release(
                        &project.repository_url,
                        &initial.target_ref,
                        &initial.expected_target_sha,
                        &initial.candidate_sha,
                        &crate::manager::ReleaseExpectation {
                            release_id: release_id.into(),
                            authorized_at_ms: authorized_at,
                            artifact_sha256: artifacts.clone(),
                        },
                    )
                    .await?
            };
            if fact.repository_url != project.repository_url
                || fact.target_ref != initial.target_ref
                || fact.expected_target_sha != initial.expected_target_sha
                || fact.candidate_sha != initial.candidate_sha
                || fact.artifact_digests != artifacts
                || !(matches!(fact.observed_sha.len(), 40 | 64)
                    && fact
                        .observed_sha
                        .bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()))
            {
                return Err(delivery_gate_error("Trusted delivery proof mismatch."));
            }
            // Independent durable observation before potentially slow current CI/Git checks.
            // A crash/timeout/revocation after this commit cannot erase an actual external effect.
            let mut fact_tx = self.store.begin_write().await?;
            let mut fact_row = fact_tx
                .delivery(&initial.project_id, &initial.id)
                .await?
                .ok_or_else(not_found)?;
            if fact_row.candidate_epoch != initial.candidate_epoch
                || fact_row.candidate_sha != initial.candidate_sha
                || fact_row.mode != initial.mode
                || fact_row.target_ref != initial.target_ref
                || fact_row.expected_target_sha != initial.expected_target_sha
            {
                return Err(delivery_gate_error("Observed effect scope changed."));
            }
            let current_op = fact_tx
                .delivery_operation(&initial.project_id, &initial.id)
                .await?
                .ok_or_else(internal)?;
            if current_op.0 == "SUCCEEDED" {
                if current_op.2.as_ref() != Some(&fact.provider_ref) {
                    return Err(delivery_gate_error(
                        "Conflicting historical external effect.",
                    ));
                }
            } else {
                fact_row.updated_at_ms = Utc::now().timestamp_millis();
                let summary = canonical(
                    &json!({"expected_artifact_sha256":artifacts,"authorized_at_ms":authorized_at,"observed_sha":fact.observed_sha,"provider_ref":fact.provider_ref,"fact":"OBSERVED","observed_at_ms":fact_row.updated_at_ms}),
                )?;
                if !fact_tx
                    .record_delivery_operation(
                        &fact_row,
                        "SUCCEEDED",
                        Some(&fact.provider_ref),
                        &summary,
                    )
                    .await?
                {
                    return Err(delivery_gate_error("External operation identity changed."));
                }
                fact_tx
                    .insert_event(&ctx.event(
                        &initial.project_id,
                        "DELIVERY",
                        &initial.id,
                        "EXTERNAL_FACT_RECORDED",
                        json!({"provider_ref":fact.provider_ref,"observed_sha":fact.observed_sha}),
                    ))
                    .await?;
            }
            fact_tx.commit().await?;
            // An invalid caller assertion must not override independently observed fact.
            if input.observed_sha.as_ref() == Some(&fact.observed_sha)
                && initial.state == "AUTHORIZED"
            {
                proof = self
                    .delivery_proof(
                        actor,
                        &initial.project_id,
                        &initial.run_id,
                        &initial.candidate_sha,
                        &fact.observed_sha,
                        mode,
                    )
                    .await
                    .ok();
            }
            if proof.is_some() {
                let check = if mode == DeliveryMode::VerifiedMerge {
                    manager
                        .observe_merge(
                            &project.repository_url,
                            &initial.target_ref,
                            &initial.expected_target_sha,
                            &initial.candidate_sha,
                        )
                        .await
                } else {
                    let release_id = input
                        .external_ref
                        .as_deref()
                        .and_then(|v| v.strip_prefix("github-release:"))
                        .ok_or_else(|| invalid("external_ref"))?;
                    manager
                        .observe_release(
                            &project.repository_url,
                            &initial.target_ref,
                            &initial.expected_target_sha,
                            &initial.candidate_sha,
                            &crate::manager::ReleaseExpectation {
                                release_id: release_id.into(),
                                authorized_at_ms: authorized_at,
                                artifact_sha256: artifacts.clone(),
                            },
                        )
                        .await
                };
                if check.as_ref().ok() != Some(&fact) {
                    proof = None;
                }
            }
            observed = Some(fact);
        } else if input.observed_sha.is_some()
            || input.external_ref.is_some()
            || !input.evidence_ids.is_empty()
        {
            return Err(invalid("observed_sha"));
        }
        let mut tx = self.store.begin_write().await?;
        let still_authorized = authorize(&mut tx, actor, &input.project_id, &["OWNER"])
            .await
            .is_ok()
            && check_delivery_capabilities(&mut tx, actor, &input.project_id, &initial.run_id)
                .await
                .is_ok();
        if !still_authorized && observed.is_none() {
            return Err(error(
                ErrorCode::Forbidden,
                "Owner authorization no longer current.",
            ));
        }
        if let Some(result) = ctx.replay(&mut tx).await? {
            if !still_authorized {
                return Err(error(
                    ErrorCode::Forbidden,
                    "Owner authorization no longer current.",
                ));
            }
            tx.commit().await?;
            return Ok(result);
        }
        let mut row = tx
            .delivery(&initial.project_id, &initial.id)
            .await?
            .ok_or_else(not_found)?;
        let unchanged = row == initial;
        if !unchanged
            && (row.mode != initial.mode
                || row.candidate_sha != initial.candidate_sha
                || row.candidate_epoch != initial.candidate_epoch
                || row.expected_target_sha != initial.expected_target_sha
                || row.target_ref != initial.target_ref
                || !matches!(row.state.as_str(), "AUTHORIZED" | "UNKNOWN"))
        {
            return Err(delivery_gate_error(
                "Delivery scope changed during observation.",
            ));
        }
        let settle_revision = row.revision;
        let mut can_accept = false;
        if let Some(p) = proof.as_ref() {
            can_accept = still_authorized
                && p.item.candidate_epoch == row.candidate_epoch
                && p.item.id == row.work_item_id
                && unchanged
                && delivery_gate(self.resource_manager.as_deref(), &mut tx, p)
                    .await
                    .is_ok()
                && tx
                    .roles(&row.project_id, &row.authorized_by)
                    .await?
                    .iter()
                    .any(|r| r == "OWNER")
                && tx
                    .principal(&row.authorized_by)
                    .await?
                    .is_some_and(|p| p.enabled);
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
        let ids: BTreeSet<_> = input.evidence_ids.iter().collect();
        if ids.len() != input.evidence_ids.len()
            || ids.len() > 1000
            || ids.iter().any(|id| {
                !evidence.iter().any(|e| {
                    &e.id == *id && e.verification == "VERIFIED" && head_matches(e, &heads)
                })
            })
        {
            can_accept = false;
        }
        if mode == DeliveryMode::VerifiedRelease
            && if let Some(p) = proof.as_ref() {
                approved_artifacts(&mut tx, &row, p).await.ok().as_ref() != Some(&artifacts)
            } else {
                true
            }
        {
            can_accept = false;
        }
        row.revision += 1;
        row.updated_at_ms = ctx.now;
        row.state = if can_accept { "ACCEPTED" } else { "UNKNOWN" }.into();
        if let Some(fact) = observed {
            row.observed_sha = Some(fact.observed_sha);
            row.external_ref = Some(fact.provider_ref);
        } else {
            let current_op = tx
                .delivery_operation(&row.project_id, &row.id)
                .await?
                .ok_or_else(internal)?;
            if current_op.0 == "SUCCEEDED" {
                let summary: Value = serde_json::from_str(&current_op.1).map_err(|_| internal())?;
                row.observed_sha = summary["observed_sha"].as_str().map(str::to_owned);
                row.external_ref = current_op.2;
            } else if !tx
                .record_delivery_operation(&row, "UNKNOWN", None, &current_op.1)
                .await?
            {
                return Err(delivery_gate_error("External operation changed."));
            }
        }
        let current_run = tx
            .run_by_id(&row.project_id, &row.run_id)
            .await?
            .ok_or_else(internal)?;
        let cancelled_effect = still_authorized
            && current_run.state == "CANCELLING"
            && row.observed_sha.is_some()
            && row.external_ref.is_some();
        if cancelled_effect {
            can_accept = false;
            row.state = "CANCELLED".into();
        }
        row.reason = canonical(&audit_reason(&input.reason))?;
        row.confirmed_by = (can_accept || cancelled_effect).then(|| actor.principal_id.clone());
        row.ended_at_ms = (can_accept || cancelled_effect).then_some(ctx.now);
        if can_accept {
            let p = proof.as_ref().ok_or_else(internal)?;
            for e in evidence
                .iter()
                .filter(|e| e.verification == "VERIFIED" && head_matches(e, &heads))
            {
                tx.link_delivery_evidence(&row, &e.id).await?;
            }
            if !tx.finish_delivery_run(&p.run, &p.item, ctx.now).await? {
                return Err(delivery_gate_error("Run changed."));
            }
        }
        if !tx.settle_delivery(&row, settle_revision).await? {
            return Err(delivery_gate_error("Delivery changed."));
        }
        let mut run = tx
            .run_by_id(&row.project_id, &row.run_id)
            .await?
            .ok_or_else(internal)?;
        if cancelled_effect
            && tx
                .pending_run_reconciliation(&row.project_id, &row.run_id)
                .await?
                .is_empty()
        {
            let rev = run.revision;
            run.revision += 1;
            run.state = "CANCELLED".into();
            run.ended_at_ms = Some(ctx.now);
            if !tx.set_run_control(&run, rev, ctx.now).await? {
                return Err(delivery_gate_error(
                    "Run changed before cancellation completion.",
                ));
            }
        }
        let result = DeliveryResult {
            delivery: delivery_dto(&row)?,
            run: run_dto(&run)?,
        };
        let event=ctx.event(&row.project_id,"DELIVERY",&row.id,if cancelled_effect{"EXTERNAL_EFFECT_AFTER_CANCELLATION"}else{"EXTERNAL_DELIVERY_OBSERVED"},json!({"state":row.state,"observed_sha":row.observed_sha,"provider_ref":row.external_ref,"accepted":can_accept,"cancelled_effect":cancelled_effect}));
        let response = ctx.finish(&mut tx, result, event).await?;
        tx.commit().await?;
        if !still_authorized {
            return Err(error(
                ErrorCode::Forbidden,
                "Owner authorization no longer current.",
            ));
        }
        Ok(response)
    }
}
