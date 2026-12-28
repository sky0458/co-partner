use super::*;
impl RequirementDomain {
    /// Retrieve current or explicitly requested immutable content and its matching run.
    pub async fn requirement_get(
        &self,
        actor: &AuthContext,
        input: RequirementGet,
    ) -> ControlResult<RequirementResult> {
        let mut tx = self.store.begin_read().await?;
        authorize(&mut tx, actor, &input.project_id, &[]).await?;
        let row = tx
            .requirement(&input.project_id, &input.requirement_id)
            .await?
            .ok_or_else(not_found)?;
        let head = tx
            .version(&row.project_id, &row.id, row.head_version)
            .await?
            .ok_or_else(internal)?;
        let head_run = tx
            .latest_run(&row.project_id, &row.id, Some(row.head_version))
            .await?;
        let version_requested = input
            .version
            .as_deref()
            .map(|v| positive_integer(v, "version"))
            .transpose()?;
        let explicit_run = if let Some(run_id) = input.run_id {
            Some(
                tx.run(&row.project_id, &row.id, &run_id)
                    .await?
                    .ok_or_else(not_found)?,
            )
        } else {
            None
        };
        let selected = match (&explicit_run, version_requested) {
            (Some(run), Some(version)) if run.requirement_version != version => {
                return Err(invalid("version/run_id"))
            }
            (Some(run), _) => run.requirement_version,
            (None, Some(version)) => version,
            (None, None) => row.head_version,
        };
        let version = if selected == row.head_version {
            head.clone()
        } else {
            tx.version(&row.project_id, &row.id, selected)
                .await?
                .ok_or_else(not_found)?
        };
        let selected_run = if explicit_run.is_some() {
            explicit_run
        } else if selected == row.head_version {
            head_run.clone()
        } else {
            tx.latest_run(&row.project_id, &row.id, Some(selected))
                .await?
        };
        let head_closure = tx
            .external_closure(&row.project_id, &row.id, row.head_version)
            .await?;
        let selected_closure = if selected == row.head_version {
            head_closure.clone()
        } else {
            tx.external_closure(&row.project_id, &row.id, selected)
                .await?
        };
        let head_status = head_closure
            .as_ref()
            .map(|c| derived(&c.disposition, false))
            .transpose()?;
        let result = requirement_result_with_closure(
            &row,
            &head,
            &version,
            head_run.as_ref(),
            selected_run.as_ref(),
            head_status,
            selected_closure.as_ref(),
        )?;
        tx.commit().await?;
        Ok(result)
    }
}
