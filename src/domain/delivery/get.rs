use super::*;
impl DeliveryDomain {
    pub async fn delivery_get(
        &self,
        actor: &AuthContext,
        input: DeliveryGet,
    ) -> ControlResult<ListPage<Delivery>> {
        let mut tx = self.store.begin_read().await?;
        authorize(&mut tx, actor, &input.project_id, &[]).await?;
        tx.run_by_id(&input.project_id, &input.run_id)
            .await?
            .ok_or_else(not_found)?;
        let cursor = CursorPage::new(
            &mut tx,
            actor,
            "delivery_get",
            &(&input.project_id, &input.run_id),
            input.limit,
            input.cursor.as_deref(),
        )
        .await?;
        let rows = tx
            .deliveries_page(
                &input.project_id,
                &input.run_id,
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
            delivery_dto,
        )?;
        tx.commit().await?;
        Ok(result)
    }
}
