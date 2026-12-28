use super::*;
impl ProjectDomain {
    /// Disable new scheduling/delivery eligibility without directly changing existing leases.
    pub async fn project_set_enabled(
        &self,
        actor: &AuthContext,
        input: ProjectSetEnabled,
    ) -> ControlResult<ApiSuccess<Project>> {
        let mut tx = self.store.begin_write().await?;
        authorize(&mut tx, actor, &input.project_id, &["OWNER"]).await?;
        key(&input.idempotency_key)?;
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_project_set_enabled",
            &input.idempotency_key,
            &input,
        )?;
        if let Some(result) = context.replay(&mut tx).await? {
            tx.commit().await?;
            return Ok(result);
        }
        bounded_nonempty(&input.reason, 4096, "reason")?;
        let expected = positive_integer(&input.expected_revision, "expected_revision")?;
        let mut row = tx.project(&input.project_id).await?.ok_or_else(not_found)?;
        if row.revision != expected {
            return Err(conflict(row.revision));
        }
        if !input.enabled {
            invalidate_manual_authorizations(&mut tx, &context, Some(&row.id), None).await?;
        }
        row.enabled = input.enabled;
        row.revision = row.revision.checked_add(1).ok_or_else(internal)?;
        row.updated_at_ms = context.now;
        if !tx.replace_project_state(&row, expected).await? {
            return Err(conflict(expected));
        }
        let result = project_dto(&row)?;
        let event = context.event(
            &row.id,
            "PROJECT",
            &row.id,
            "PROJECT_ENABLED_CHANGED",
            json!({"enabled":row.enabled,"revision":row.revision.to_string(),"reason":audit_reason(&input.reason)}),
        );
        let response = context.finish(&mut tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }
}
