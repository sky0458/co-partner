use super::*;
impl ExecutionDomain {
    /// Resolve a stopped local execution only on explicit bounded owner evidence.
    /// Unknown or observed external effects remain blocked until a trusted adapter settles them.
    pub async fn execution_reconcile(
        &self,
        actor: &AuthContext,
        input: ExecutionReconcile,
    ) -> ControlResult<ApiSuccess<ReconcileResult>> {
        let mut tx = self.store.begin_write().await?;
        authorize(&mut tx, actor, &input.project_id, &["OWNER", "VERIFIER"]).await?;
        key(&input.idempotency_key)?;
        bounded_nonempty(&input.reason, 4096, "reason")?;
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_execution_reconcile",
            &input.idempotency_key,
            &input,
        )?;
        if let Some(r) = context.replay(&mut tx).await? {
            tx.commit().await?;
            return Ok(r);
        }
        let mut ex = tx
            .execution_row(&input.project_id, &input.execution_id)
            .await?
            .ok_or_else(not_found)?;
        if ex.principal_id == actor.principal_id {
            return Err(error(
                ErrorCode::Forbidden,
                "Independent cessation reconciliation is required.",
            ));
        }
        if ex.reconciliation_state != "PENDING" || matches!(ex.state.as_str(), "LEASED" | "RUNNING")
        {
            return Err(error(
                ErrorCode::InvalidTransition,
                "Only an ended pending execution can reconcile.",
            ));
        }
        let mut w = tx
            .work_row(&ex.project_id, &ex.work_item_id)
            .await?
            .ok_or_else(internal)?;
        let mut run = tx
            .run_by_id(&ex.project_id, &w.run_id)
            .await?
            .ok_or_else(internal)?;
        let ids: BTreeSet<_> = input.evidence_ids.iter().collect();
        if ids.len() != input.evidence_ids.len() || ids.len() > 100 {
            return Err(invalid("evidence_ids"));
        }
        let safe = matches!(
            input.outcome,
            ReconcileOutcome::Stopped | ReconcileOutcome::NoEffect
        );
        if safe {
            authorize(&mut tx, actor, &input.project_id, &["OWNER"]).await?;
            if ex.external_ref.is_some() {
                return Err(error(ErrorCode::ReconciliationRequired,"Reported external reference requires independently trusted provider reconciliation."));
            }
            let ended = ex.ended_at_ms.ok_or_else(internal)?;
            if tx
                .pending_external_operations(&ex.project_id, &ex.id)
                .await?
                > 0
            {
                return Err(error(
                    ErrorCode::ReconciliationRequired,
                    "Unresolved external operation requires a trusted provider.",
                ));
            }
            let expected = enum_text(input.outcome)?;
            if ids.is_empty() {
                return Err(error(
                    ErrorCode::EvidenceRequired,
                    "Explicit owner reconciliation evidence required.",
                ));
            }
            for id in &ids {
                let e = tx
                    .evidence_row(&ex.project_id, id)
                    .await?
                    .ok_or_else(not_found)?;
                let metadata: Value =
                    serde_json::from_str(&e.metadata_json).map_err(|_| internal())?;
                if e.execution_id.as_ref() != Some(&ex.id)
                    || e.created_by == ex.principal_id
                    || e.work_item_id != w.id
                    || e.candidate_epoch != ex.candidate_epoch
                    || e.candidate_sha != ex.candidate_sha
                    || e.kind != "RECONCILIATION"
                    || e.source != "MANUAL_ATTEST"
                    || e.conclusion != "PASS"
                    || metadata["manual_reconciliation_outcome"].as_str() != Some(expected.as_str())
                    || e.created_at_ms < ended
                    || metadata["reconciliation_binding"] != json!([ex.id, ex.fence, ended])
                    || !tx
                        .principal(&e.created_by)
                        .await?
                        .is_some_and(|p| p.enabled)
                    || !tx
                        .roles(&ex.project_id, &e.created_by)
                        .await?
                        .iter()
                        .any(|r| r == "OWNER")
                {
                    return Err(error(ErrorCode::EvidenceUnverified,"Explicit authorized evidence does not establish the named reconciliation outcome."));
                }
            }
            if !tx
                .mark_execution_reconciled(
                    &ex.project_id,
                    &ex.id,
                    &expected,
                    &actor.principal_id,
                    context.now,
                )
                .await?
            {
                return Err(error(
                    ErrorCode::InvalidTransition,
                    "Execution reconciliation changed.",
                ));
            }
            ex.reconciliation_state = "RESOLVED".into();
            tx.release_execution_resources(
                &ex.project_id,
                &ex.id,
                context.now,
                "INDEPENDENT_MANUAL_RECONCILIATION",
            )
            .await?;
            if w.state == "BLOCKED"
                && w.block_reason.as_deref() == Some("RECONCILIATION_REQUIRED")
                && matches!(run.state.as_str(), "ACTIVE" | "PAUSED")
                && tx
                    .pending_item_reconciliation(&ex.project_id, &w.id)
                    .await?
                    .is_empty()
            {
                let expect = w.revision;
                w.revision += 1;
                if ex.outcome_code.as_deref() == Some("FATAL_RECONCILIATION_REQUIRED") {
                    w.block_reason = Some("FATAL_FAILURE".into());
                } else {
                    let frozen = policy_dto(
                        &tx.policy(&ex.project_id, run.policy_version)
                            .await?
                            .ok_or_else(internal)?,
                    )?
                    .policy;
                    let project = tx.project(&ex.project_id).await?.ok_or_else(not_found)?;
                    let current = policy_dto(
                        &tx.policy(&ex.project_id, project.policy_version)
                            .await?
                            .ok_or_else(internal)?,
                    )?
                    .policy;
                    let delay = retry_delay(&frozen.retry, &current.retry, ex.attempt_no, &ex.id);
                    w.state = if delay.is_some() {
                        "RETRY_WAIT"
                    } else {
                        "BLOCKED"
                    }
                    .into();
                    w.available_at_ms = context.now + delay.unwrap_or(0);
                    w.block_reason = Some(
                        if delay.is_some() {
                            "RETRY_AUTHORIZED"
                        } else {
                            "RETRY_POLICY_CONFLICT"
                        }
                        .into(),
                    );
                    if ex.outcome_code.as_deref() == Some("CODE_DEFECT_RECONCILIATION_REQUIRED") {
                        w.phase = "DEVELOP".into();
                        if w.candidate_epoch > 0 && delay.is_some() {
                            w.block_reason = Some("FIX_REQUIRED".into());
                        }
                    }
                    if attempt_budget_exhausted(&mut tx, &w, &frozen, &current).await? {
                        w.state = "BLOCKED".into();
                        w.available_at_ms = context.now;
                        w.block_reason = Some("ATTEMPT_LIMIT_REACHED".into());
                    }
                }
                if !tx.set_work_control(&w, expect, context.now, None).await? {
                    return Err(conflict(expect));
                }
            }
            if run.state == "CANCELLING"
                && tx
                    .pending_run_reconciliation(&run.project_id, &run.id)
                    .await?
                    .is_empty()
            {
                let expect = run.revision;
                run.revision += 1;
                run.state = "CANCELLED".into();
                run.ended_at_ms = Some(context.now);
                if !tx.set_run_control(&run, expect, context.now).await? {
                    return Err(conflict(expect));
                }
            }
        } else if !ids.is_empty() {
            // A caller may report uncertainty but cannot resolve external effects with arbitrary identifiers.
            return Err(error(
                ErrorCode::EvidenceUnverified,
                "External effect evidence needs a configured trusted provider.",
            ));
        }
        let result = ReconcileResult {
            reconciliation_state: ex.reconciliation_state.clone(),
            execution: execution_dto(&ex)?,
            work_item: assemble_work(&mut tx, &w).await?,
            run: run_dto(&run)?,
        };
        let event=context.event(&ex.project_id,"EXECUTION",&ex.id,"EXECUTION_RECONCILIATION_RECORDED",json!({"outcome":input.outcome,"status":ex.reconciliation_state,"evidence_ids":input.evidence_ids,"reason":audit_reason(&input.reason)}));
        let response = context.finish(&mut tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }
}
