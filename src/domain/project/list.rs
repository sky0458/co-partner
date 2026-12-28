use super::*;
impl ProjectDomain {
    pub async fn project_list(
        &self,
        actor: &AuthContext,
        input: ProjectList,
    ) -> ControlResult<ListPage<Project>> {
        let mut tx = self.store.begin_read().await?;
        authenticate(&mut tx, actor).await?;
        let cursor = CursorPage::new(
            &mut tx,
            actor,
            "project_list",
            &input.enabled,
            input.limit,
            input.cursor.as_deref(),
        )
        .await?;
        let rows = tx
            .projects_page(
                &actor.principal_id,
                input.enabled,
                &cursor.position,
                cursor.limit + 1,
            )
            .await?;
        let result = cursor.finish(
            rows,
            |r| PagePosition {
                time: r.created_at_ms,
                id: r.id.clone(),
            },
            project_dto,
        )?;
        tx.commit().await?;
        Ok(result)
    }
}
