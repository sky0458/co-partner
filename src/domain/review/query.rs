use super::*;
impl ReviewDomain {
    pub async fn review_list(
        &self,
        actor: &AuthContext,
        input: ReviewList,
    ) -> ControlResult<ListPage<Review>> {
        let mut tx = self.store.begin_read().await?;
        authorize(&mut tx, actor, &input.project_id, &[]).await?;
        let cursor = CursorPage::new(
            &mut tx,
            actor,
            "review_list",
            &(&input.project_id, &input.work_item_id, &input.target_sha),
            input.limit,
            input.cursor.as_deref(),
        )
        .await?;
        let rows = tx
            .reviews_page(&input, &cursor.position, cursor.limit + 1)
            .await?;
        let page = cursor.finish(
            rows,
            |r| PagePosition {
                time: r.created_at_ms,
                id: r.id.clone(),
            },
            |r| Ok(r.clone()),
        )?;
        let ids: Vec<_> = page.items.iter().map(|r| r.id.as_str()).collect();
        let mut reported = BTreeMap::<String, Vec<String>>::new();
        let mut resolved = BTreeMap::<String, Vec<String>>::new();
        for (review, relation, finding) in tx.page_finding_links(&input.project_id, &ids).await? {
            match relation.as_str() {
                "REPORTED" => reported.entry(review).or_default().push(finding),
                "RESOLVED" => resolved.entry(review).or_default().push(finding),
                _ => continue,
            }
        }
        let mut items = Vec::new();
        for r in page.items {
            items.push(Review {
                id: r.id.clone(),
                project_id: r.project_id.clone(),
                execution_id: r.execution_id,
                work_item_id: r.work_item_id,
                candidate_epoch: r.candidate_epoch.to_string(),
                target_sha: r.target_sha,
                reviewer_id: r.reviewer_id,
                verdict: serde_json::from_value(Value::String(r.verdict))
                    .map_err(|_| internal())?,
                summary: r.summary,
                criterion_results: serde_json::from_str(&r.criterion_results_json)
                    .map_err(|_| internal())?,
                finding_ids: reported.remove(&r.id).unwrap_or_default(),
                resolved_finding_ids: resolved.remove(&r.id).unwrap_or_default(),
                created_at: dt(r.created_at_ms)?,
            });
        }
        tx.commit().await?;
        Ok(ListPage {
            items,
            next_cursor: page.next_cursor,
        })
    }
    pub async fn finding_list(
        &self,
        actor: &AuthContext,
        input: FindingList,
    ) -> ControlResult<ListPage<Finding>> {
        let mut tx = self.store.begin_read().await?;
        authorize(&mut tx, actor, &input.project_id, &[]).await?;
        let state = input.status.map(enum_text).transpose()?;
        let severity = input.severity.map(enum_text).transpose()?;
        let cursor = CursorPage::new(
            &mut tx,
            actor,
            "finding_list",
            &(&input.project_id, &input.work_item_id, &state, &severity),
            input.limit,
            input.cursor.as_deref(),
        )
        .await?;
        let rows = tx
            .findings_page(
                &input,
                state.as_deref(),
                severity.as_deref(),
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
            finding_dto,
        )?;
        tx.commit().await?;
        Ok(result)
    }
}
