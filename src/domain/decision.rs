use super::*;

/// Decision invariants and atomic persistence decisions.
#[derive(Clone)]
pub struct DecisionDomain {
    pub(super) store: Arc<dyn ControlStore>,
}
impl DecisionDomain {
    pub async fn decision_resolve(
        &self,
        actor: &AuthContext,
        input: DecisionResolve,
    ) -> ControlResult<ApiSuccess<DecisionResult>> {
        let mut tx = self.store.begin_write().await?;
        authorize(&mut tx, actor, &input.project_id, &["OWNER"]).await?;
        key(&input.idempotency_key)?;
        bounded_nonempty(&input.reason, 4096, "reason")?;
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_decision_resolve",
            &input.idempotency_key,
            &input,
        )?;
        if let Some(r) = context.replay(&mut tx).await? {
            tx.commit().await?;
            return Ok(r);
        }
        let mut d = tx
            .decision(&input.project_id, &input.decision_id)
            .await?
            .ok_or_else(not_found)?;
        let expected = positive_integer(&input.expected_revision, "expected_revision")?;
        if d.revision != expected {
            return Err(conflict(d.revision));
        }
        if d.state != "OPEN" {
            return Err(error(ErrorCode::InvalidTransition, "Decision is not open."));
        }
        let mut w = tx
            .work_row(&d.project_id, &d.work_item_id)
            .await?
            .ok_or_else(internal)?;
        let run = tx
            .run_by_id(&d.project_id, &d.run_id)
            .await?
            .ok_or_else(internal)?;
        if w.state != "NEEDS_INPUT"
            || !matches!(run.state.as_str(), "ACTIVE" | "PAUSED")
            || !tx
                .pending_item_reconciliation(&d.project_id, &w.id)
                .await?
                .is_empty()
        {
            return Err(error(
                ErrorCode::InvalidTransition,
                "Decision cannot resume current work.",
            ));
        }
        let options: Vec<DecisionOption> =
            serde_json::from_str(&d.options_json).map_err(|_| internal())?;
        let answer = match (&input.option_id, &input.free_text) {
            (Some(id), None) if options.iter().any(|o| &o.id == id) => json!({"option_id":id}),
            (None, Some(value)) if d.allow_free_text => {
                bounded_nonempty(value, 8192, "free_text")?;
                json!({"free_text":value})
            }
            _ => return Err(invalid("decision_response")),
        };
        d.state = "RESOLVED".into();
        d.response_json = Some(canonical(&answer)?);
        d.resolved_by = Some(actor.principal_id.clone());
        d.revision += 1;
        d.resolved_at_ms = Some(context.now);
        if !tx.resolve_decision(&d, expected).await? {
            return Err(conflict(expected));
        }
        let rev = w.revision;
        w.revision += 1;
        w.state = "QUEUED".into();
        w.block_reason = Some("RETRY_AUTHORIZED".into());
        w.available_at_ms = context.now;
        if !tx.set_work_control(&w, rev, context.now, None).await? {
            return Err(conflict(rev));
        }
        let result = DecisionResult {
            decision: decision_dto(&d)?,
            work_item: Some(assemble_work(&mut tx, &w).await?),
        };
        let event=context.event(&d.project_id,"DECISION",&d.id,"DECISION_RESOLVED",json!({"reason":audit_reason(&input.reason),"response_digest":digest(canonical(&answer)?.as_bytes())}));
        let response = context.finish(&mut tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }
    pub async fn decision_list(
        &self,
        actor: &AuthContext,
        input: DecisionList,
    ) -> ControlResult<ListPage<Decision>> {
        let mut tx = self.store.begin_read().await?;
        authorize(&mut tx, actor, &input.project_id, &[]).await?;
        let state = input.status.map(enum_text).transpose()?;
        let cursor = CursorPage::new(
            &mut tx,
            actor,
            "decision_list",
            &(
                &input.project_id,
                &input.run_id,
                &input.work_item_id,
                &state,
            ),
            input.limit,
            input.cursor.as_deref(),
        )
        .await?;
        let rows = tx
            .decisions_page(&input, state.as_deref(), &cursor.position, cursor.limit + 1)
            .await?;
        let result = cursor.finish(
            rows,
            |r| PagePosition {
                time: r.created_at_ms,
                id: r.id.clone(),
            },
            decision_dto,
        )?;
        tx.commit().await?;
        Ok(result)
    }
}
