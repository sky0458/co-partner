use super::*;
impl RequirementDomain {
    pub async fn web_requirement_archive(
        &self,
        actor: &AuthContext,
        input: crate::contracts::web_admin::ArchiveRequirement,
    ) -> ControlResult<ApiSuccess<Value>> {
        let mut tx = self.store.begin_write().await?;
        authorize(&mut tx, actor, &input.project_id, &["OWNER", "EDITOR"]).await?;
        key(&input.idempotency_key)?;
        bounded_nonempty(&input.reason, 4096, "reason")?;
        let cx = WriteContext::new(
            actor,
            Some(&input.project_id),
            "web_requirement_archive",
            &input.idempotency_key,
            &input,
        )?;
        if let Some(r) = cx.replay(&mut tx).await? {
            tx.commit().await?;
            return Ok(r);
        }
        let row = tx
            .requirement(&input.project_id, &input.requirement_id)
            .await?
            .ok_or_else(not_found)?;
        let expected = positive_integer(&input.expected_revision, "expected_revision")?;
        if row.revision != expected {
            return Err(conflict(row.revision));
        }
        if tx
            .latest_run(&row.project_id, &row.id, None)
            .await?
            .is_some_and(|r| matches!(r.state.as_str(), "ACTIVE" | "PAUSED" | "CANCELLING"))
        {
            return Err(error(
                ErrorCode::InvalidTransition,
                "Cancel and independently reconcile the active Run before archiving.",
            ));
        }
        if !tx
            .web_requirement_archive(
                &row.project_id,
                &row.id,
                &actor.principal_id,
                input.archived,
                expected,
                cx.now,
            )
            .await?
        {
            return Err(conflict(expected));
        }
        let event = cx.event(
            &row.project_id,
            "REQUIREMENT",
            &row.id,
            if input.archived {
                "REQUIREMENT_ARCHIVED"
            } else {
                "REQUIREMENT_RESTORED"
            },
            json!({"revision":(expected+1).to_string(),"reason":audit_reason(&input.reason)}),
        );
        let response = cx
            .finish(
                &mut tx,
                json!({"id":row.id,"archived":input.archived,"revision":(expected+1).to_string()}),
                event,
            )
            .await?;
        tx.commit().await?;
        Ok(response)
    }
}
