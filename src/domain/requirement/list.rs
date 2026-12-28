use super::*;
impl RequirementDomain {
    pub async fn requirement_list(
        &self,
        actor: &AuthContext,
        input: RequirementList,
    ) -> ControlResult<ListPage<Requirement>> {
        let mut tx = self.store.begin_read().await?;
        authorize(&mut tx, actor, &input.project_id, &[]).await?;
        if input.priority.is_some_and(|p| p > 100) {
            return Err(invalid("priority"));
        }
        let updated = input
            .updated_since
            .as_ref()
            .map(|v| {
                DateTime::parse_from_rfc3339(v)
                    .map(|d| d.timestamp_millis())
                    .map_err(|_| invalid("updated_since"))
            })
            .transpose()?;
        let cursor = CursorPage::new(
            &mut tx,
            actor,
            "requirement_list",
            &(
                &input.project_id,
                &input.status,
                &input.external_ref,
                &input.priority,
                updated,
            ),
            input.limit,
            input.cursor.as_deref(),
        )
        .await?;
        let rows = tx
            .requirements_page(&input, updated, &cursor.position, cursor.limit + 1)
            .await?;
        let page = cursor.finish(
            rows,
            |r| PagePosition {
                time: r.created_at_ms,
                id: r.id.clone(),
            },
            |r| Ok(r.clone()),
        )?;
        let dispositions = tx
            .external_closure_dispositions(&input.project_id, &page.items)
            .await?;
        let mut items = Vec::new();
        for r in page.items {
            let head = tx
                .version(&r.project_id, &r.id, r.head_version)
                .await?
                .ok_or_else(internal)?;
            let run = tx
                .latest_run(&r.project_id, &r.id, Some(r.head_version))
                .await?;
            let head_status = dispositions
                .get(&r.id)
                .map(|s| derived(s, false))
                .transpose()?;
            let dto = requirement_result_with_closure(
                &r,
                &head,
                &head,
                run.as_ref(),
                run.as_ref(),
                head_status,
                None,
            )?
            .requirement;
            if input.status.is_none_or(|v| v == dto.derived_status) {
                items.push(dto);
            }
        }
        tx.commit().await?;
        Ok(ListPage {
            items,
            next_cursor: page.next_cursor,
        })
    }
    pub async fn requirement_history(
        &self,
        actor: &AuthContext,
        input: RequirementHistory,
    ) -> ControlResult<HistoryPage> {
        let mut tx = self.store.begin_read().await?;
        authorize(&mut tx, actor, &input.project_id, &[]).await?;
        tx.requirement(&input.project_id, &input.requirement_id)
            .await?
            .ok_or_else(not_found)?;
        let cursor = CursorPage::new(
            &mut tx,
            actor,
            "requirement_history",
            &(&input.project_id, &input.requirement_id, &input.kind),
            input.limit,
            input.cursor.as_deref(),
        )
        .await?;
        let page = match input.kind {
            HistoryKind::Versions => {
                let rows = tx
                    .versions_page(
                        &input.project_id,
                        &input.requirement_id,
                        &cursor.position,
                        cursor.limit + 1,
                    )
                    .await?;
                let p = cursor.finish(
                    rows,
                    |r| PagePosition {
                        time: r.version,
                        id: String::new(),
                    },
                    version_dto,
                )?;
                HistoryPage::Versions {
                    items: p.items,
                    next_cursor: p.next_cursor,
                }
            }
            HistoryKind::Runs => {
                let rows = tx
                    .runs_page(
                        &input.project_id,
                        &input.requirement_id,
                        &cursor.position,
                        cursor.limit + 1,
                    )
                    .await?;
                let p = cursor.finish(
                    rows,
                    |r| PagePosition {
                        time: r.run_no,
                        id: r.id.clone(),
                    },
                    run_dto,
                )?;
                HistoryPage::Runs {
                    items: p.items,
                    next_cursor: p.next_cursor,
                }
            }
        };
        tx.commit().await?;
        Ok(page)
    }
}
