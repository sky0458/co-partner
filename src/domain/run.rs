use super::*;

/// Run invariants and atomic persistence decisions.
#[derive(Clone)]
pub struct RunDomain {
    pub(super) store: Arc<dyn ControlStore>,
}
impl RunDomain {
    pub async fn requirement_pause(
        &self,
        actor: &AuthContext,
        input: RunControl,
    ) -> ControlResult<ApiSuccess<Run>> {
        self.set_run_paused(actor, input, true).await
    }
    pub async fn requirement_resume(
        &self,
        actor: &AuthContext,
        input: RunControl,
    ) -> ControlResult<ApiSuccess<Run>> {
        self.set_run_paused(actor, input, false).await
    }
    pub(super) async fn set_run_paused(
        &self,
        actor: &AuthContext,
        input: RunControl,
        pause: bool,
    ) -> ControlResult<ApiSuccess<Run>> {
        let mut tx = self.store.begin_write().await?;
        authorize(&mut tx, actor, &input.project_id, &["OWNER", "DISPATCHER"]).await?;
        key(&input.idempotency_key)?;
        bounded_nonempty(&input.reason, 4096, "reason")?;
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            if pause {
                "co_partner_requirement_pause"
            } else {
                "co_partner_requirement_resume"
            },
            &input.idempotency_key,
            &input,
        )?;
        if let Some(r) = context.replay(&mut tx).await? {
            tx.commit().await?;
            return Ok(r);
        }
        let mut run = tx
            .run_by_id(&input.project_id, &input.run_id)
            .await?
            .ok_or_else(not_found)?;
        let expected = positive_integer(&input.expected_revision, "expected_revision")?;
        if run.revision != expected {
            return Err(conflict(run.revision));
        }
        if pause && run.state != "ACTIVE" || !pause && run.state != "PAUSED" {
            return Err(error(
                ErrorCode::InvalidTransition,
                "Run cannot transition.",
            ));
        }
        if !pause
            && !tx
                .project(&input.project_id)
                .await?
                .ok_or_else(not_found)?
                .enabled
        {
            return Err(error(ErrorCode::InvalidTransition, "Project disabled."));
        }
        run.state = if pause { "PAUSED" } else { "ACTIVE" }.into();
        run.revision += 1;
        if !tx.set_run_control(&run, expected, context.now).await? {
            return Err(conflict(expected));
        }
        let result = run_dto(&run)?;
        let event = context.event(
            &run.project_id,
            "RUN",
            &run.id,
            if pause { "RUN_PAUSED" } else { "RUN_RESUMED" },
            json!({"reason":audit_reason(&input.reason)}),
        );
        let response = context.finish(&mut tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }
    pub async fn requirement_cancel(
        &self,
        actor: &AuthContext,
        input: RunControl,
    ) -> ControlResult<ApiSuccess<RunCancelResult>> {
        let mut tx = self.store.begin_write().await?;
        authorize(&mut tx, actor, &input.project_id, &["OWNER"]).await?;
        key(&input.idempotency_key)?;
        bounded_nonempty(&input.reason, 4096, "reason")?;
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_requirement_cancel",
            &input.idempotency_key,
            &input,
        )?;
        if let Some(r) = context.replay(&mut tx).await? {
            tx.commit().await?;
            return Ok(r);
        }
        let mut run = tx
            .run_by_id(&input.project_id, &input.run_id)
            .await?
            .ok_or_else(not_found)?;
        let expected = positive_integer(&input.expected_revision, "expected_revision")?;
        if run.revision != expected {
            return Err(conflict(run.revision));
        }
        if !matches!(run.state.as_str(), "ACTIVE" | "PAUSED") {
            return Err(error(
                ErrorCode::InvalidTransition,
                "Run cannot be cancelled.",
            ));
        }
        let items = tx.run_items(&run.project_id, &run.id).await?;
        let ids: BTreeSet<_> = items.iter().map(|w| w.id.clone()).collect();
        let live = tx
            .live_executions(None, Some(&run.project_id))
            .await?
            .into_iter()
            .filter(|e| ids.contains(&e.work_item_id))
            .collect();
        revoke_executions(&mut tx, &context, live).await?;
        for mut w in tx.run_items(&run.project_id, &run.id).await? {
            if !matches!(w.state.as_str(), "DONE" | "CANCELLED") {
                cancel_work(&mut tx, &context, &mut w).await?;
            }
        }
        if let Some(mut d) = tx.open_delivery(&run.project_id, &run.id).await? {
            if d.state == "AUTHORIZED" {
                let rev = d.revision;
                let manual = d.mode == "MANUAL_ACCEPT";
                d.state = if manual { "CANCELLED" } else { "UNKNOWN" }.into();
                d.revision += 1;
                d.ended_at_ms = manual.then_some(context.now);
                d.updated_at_ms = context.now;
                if !tx.settle_delivery(&d, rev).await? {
                    return Err(conflict(rev));
                }
            }
        }
        let pending = tx
            .pending_run_reconciliation(&run.project_id, &run.id)
            .await?;
        run.state = if pending.is_empty() {
            "CANCELLED"
        } else {
            "CANCELLING"
        }
        .into();
        run.revision += 1;
        run.ended_at_ms = if pending.is_empty() {
            Some(context.now)
        } else {
            None
        };
        if !tx.set_run_control(&run, expected, context.now).await? {
            return Err(conflict(expected));
        }
        let result = RunCancelResult {
            run: run_dto(&run)?,
            outstanding_reconciliation_ids: pending,
        };
        let event = context.event(
            &run.project_id,
            "RUN",
            &run.id,
            "RUN_CANCEL_REQUESTED",
            json!({"state":run.state,"reason":audit_reason(&input.reason)}),
        );
        let response = context.finish(&mut tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }
}
