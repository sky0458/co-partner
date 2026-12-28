use super::*;
impl ExecutionDomain {
    pub async fn execution_list(
        &self,
        actor: &AuthContext,
        input: ExecutionList,
    ) -> ControlResult<ListPage<Execution>> {
        let mut tx = self.store.begin_read().await?;
        authorize(&mut tx, actor, &input.project_id, &[]).await?;
        let state = input.state.map(enum_text).transpose()?;
        let phase = input.phase.map(enum_text).transpose()?;
        let cursor = CursorPage::new(
            &mut tx,
            actor,
            "execution_list",
            &(
                &input.project_id,
                &input.work_item_id,
                &input.run_id,
                &state,
                &phase,
            ),
            input.limit,
            input.cursor.as_deref(),
        )
        .await?;
        let rows = tx
            .executions_page(
                &input,
                state.as_deref(),
                phase.as_deref(),
                &cursor.position,
                cursor.limit + 1,
            )
            .await?;
        let result = cursor.finish(
            rows,
            |r| PagePosition {
                time: r.leased_at_ms,
                id: r.id.clone(),
            },
            execution_dto,
        )?;
        tx.commit().await?;
        Ok(result)
    }
}
