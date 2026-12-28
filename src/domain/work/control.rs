use super::*;
impl WorkDomain {
    pub async fn work_item_pause(
        &self,
        actor: &AuthContext,
        input: WorkControl,
    ) -> ControlResult<ApiSuccess<WorkItem>> {
        self.control_work(actor, input, "pause").await
    }
    pub async fn work_item_resume(
        &self,
        actor: &AuthContext,
        input: WorkControl,
    ) -> ControlResult<ApiSuccess<WorkItem>> {
        self.control_work(actor, input, "resume").await
    }
    pub async fn work_item_cancel(
        &self,
        actor: &AuthContext,
        input: WorkControl,
    ) -> ControlResult<ApiSuccess<WorkItem>> {
        self.control_work(actor, input, "cancel").await
    }
    pub(in crate::domain::work) async fn control_work(
        &self,
        actor: &AuthContext,
        input: WorkControl,
        action: &str,
    ) -> ControlResult<ApiSuccess<WorkItem>> {
        let mut tx = self.store.begin_write().await?;
        let roles = if action == "cancel" {
            vec!["OWNER"]
        } else {
            vec!["OWNER", "DISPATCHER"]
        };
        authorize(&mut tx, actor, &input.project_id, &roles).await?;
        key(&input.idempotency_key)?;
        bounded_nonempty(&input.reason, 4096, "reason")?;
        let tool = match action {
            "pause" => "co_partner_work_item_pause",
            "resume" => "co_partner_work_item_resume",
            "cancel" => "co_partner_work_item_cancel",
            _ => return Err(internal()),
        };
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            tool,
            &input.idempotency_key,
            &input,
        )?;
        if let Some(r) = context.replay(&mut tx).await? {
            tx.commit().await?;
            return Ok(r);
        }
        let mut w = tx
            .work_row(&input.project_id, &input.work_item_id)
            .await?
            .ok_or_else(not_found)?;
        let expected = positive_integer(&input.expected_revision, "expected_revision")?;
        if w.revision != expected {
            return Err(conflict(w.revision));
        }
        let run = tx
            .run_by_id(&w.project_id, &w.run_id)
            .await?
            .ok_or_else(internal)?;
        if !matches!(run.state.as_str(), "ACTIVE" | "PAUSED")
            || matches!(w.state.as_str(), "DONE" | "CANCELLED")
        {
            return Err(error(
                ErrorCode::InvalidTransition,
                "Work item cannot transition.",
            ));
        }
        let live: Vec<_> = tx
            .live_executions(None, Some(&w.project_id))
            .await?
            .into_iter()
            .filter(|e| e.work_item_id == w.id)
            .collect();
        if action != "cancel" && !live.is_empty() {
            return Err(error(
                ErrorCode::ActiveExecution,
                "Active lease cannot be paused or resumed.",
            ));
        }
        match action {
            "pause" => {
                if !tx
                    .pending_item_reconciliation(&w.project_id, &w.id)
                    .await?
                    .is_empty()
                {
                    return Err(error(
                        ErrorCode::ReconciliationRequired,
                        "Pending reconciliation cannot be paused; pause the run instead.",
                    ));
                }

                if !matches!(w.state.as_str(), "QUEUED" | "RETRY_WAIT" | "BLOCKED") {
                    return Err(error(
                        ErrorCode::InvalidTransition,
                        "Work item cannot be paused.",
                    ));
                }
                w.paused_from = Some(w.state.clone());
                w.state = "PAUSED".into();
                w.revision += 1;
                if !tx.set_work_control(&w, expected, context.now, None).await? {
                    return Err(conflict(expected));
                }
            }
            "resume" => {
                if !matches!(w.state.as_str(), "PAUSED" | "RETRY_WAIT" | "BLOCKED") {
                    return Err(error(
                        ErrorCode::InvalidTransition,
                        "Work item cannot resume.",
                    ));
                }
                if !tx
                    .pending_item_reconciliation(&w.project_id, &w.id)
                    .await?
                    .is_empty()
                    || tx.count_open_item_decisions(&w.project_id, &w.id).await? > 0
                {
                    return Err(error(
                        ErrorCode::ReconciliationRequired,
                        "Open reconciliation or decision prevents resume.",
                    ));
                }
                let deps = tx
                    .dependency_outputs(&w.project_id, &w.run_id, &w.id)
                    .await?;
                if deps
                    .iter()
                    .any(|(_, sha, state)| state != "DONE" || sha.is_none())
                {
                    return Err(error(
                        ErrorCode::DependencyUnmet,
                        "Dependency is not complete.",
                    ));
                }
                if !tx
                    .project(&w.project_id)
                    .await?
                    .ok_or_else(not_found)?
                    .enabled
                {
                    return Err(error(ErrorCode::InvalidTransition, "Project disabled."));
                }
                let prior = w.paused_from.take().unwrap_or(w.state.clone());
                if prior == "BLOCKED" {
                    if w.block_reason.as_deref() == Some("RETRY_POLICY_CONFLICT") {
                        let frozen = policy_dto(
                            &tx.policy(&w.project_id, run.policy_version)
                                .await?
                                .ok_or_else(internal)?,
                        )?
                        .policy;
                        let project = tx.project(&w.project_id).await?.ok_or_else(not_found)?;
                        let current = policy_dto(
                            &tx.policy(&w.project_id, project.policy_version)
                                .await?
                                .ok_or_else(internal)?,
                        )?
                        .policy;
                        let ex = tx
                            .latest_execution(&w.project_id, &w.id)
                            .await?
                            .ok_or_else(internal)?;
                        if ex.reconciliation_state != "RESOLVED" {
                            return Err(error(
                                ErrorCode::ReconciliationRequired,
                                "Latest attempt is not reconciled.",
                            ));
                        }
                        let delay =
                            retry_delay(&frozen.retry, &current.retry, ex.attempt_no, &ex.id)
                                .ok_or_else(|| {
                                    error(
                                        ErrorCode::InvalidTransition,
                                        "Retry policy windows remain incompatible.",
                                    )
                                })?;
                        w.state = "RETRY_WAIT".into();
                        w.available_at_ms = context.now + delay;
                        w.block_reason = Some("RETRY_AUTHORIZED".into());
                    } else if w.state == "PAUSED" {
                        w.state = "BLOCKED".into();
                    } else {
                        return Err(error(
                            ErrorCode::InvalidTransition,
                            "Blocked reason must be resolved by its dedicated workflow.",
                        ));
                    }
                } else {
                    w.state = if prior == "RETRY_WAIT" && w.available_at_ms > context.now {
                        "RETRY_WAIT"
                    } else {
                        "QUEUED"
                    }
                    .into();
                }
                w.revision += 1;
                if !tx.set_work_control(&w, expected, context.now, None).await? {
                    return Err(conflict(expected));
                }
            }
            "cancel" => {
                revoke_executions(&mut tx, &context, live).await?;
                w = tx
                    .work_row(&w.project_id, &w.id)
                    .await?
                    .ok_or_else(internal)?;
                cancel_work(&mut tx, &context, &mut w).await?;
                if w.role == "ANCHOR" {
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
                }
            }
            _ => return Err(internal()),
        }
        let result = assemble_work(&mut tx, &w).await?;
        let event = context.event(
            &w.project_id,
            "WORK_ITEM",
            &w.id,
            "WORK_CONTROL_CHANGED",
            json!({"action":action,"state":w.state,"reason":audit_reason(&input.reason)}),
        );
        let response = context.finish(&mut tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }
}
