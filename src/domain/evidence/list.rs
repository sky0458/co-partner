use super::*;
impl EvidenceDomain {
    pub async fn evidence_list(
        &self,
        actor: &AuthContext,
        input: EvidenceList,
    ) -> ControlResult<ListPage<Evidence>> {
        let mut tx = self.store.begin_read().await?;
        authorize(&mut tx, actor, &input.project_id, &[]).await?;
        let kind = input.kind.map(enum_text).transpose()?;
        let verification = input.verification.map(enum_text).transpose()?;
        let cursor = CursorPage::new(
            &mut tx,
            actor,
            "evidence_list",
            &(
                &input.project_id,
                &input.work_item_id,
                &input.execution_id,
                &input.candidate_sha,
                &kind,
                &verification,
            ),
            input.limit,
            input.cursor.as_deref(),
        )
        .await?;
        let rows = tx
            .evidence_page(
                &input,
                kind.as_deref(),
                verification.as_deref(),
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
            evidence_dto,
        )?;
        tx.commit().await?;
        Ok(result)
    }
}

impl EvidenceDomain {
    /// The interactive reviewer sees only verified evidence for the assignment.
    pub async fn verified_for_review(
        &self,
        actor: &AuthContext,
        project_id: String,
        work: String,
        candidate_sha: Option<String>,
        cursor: Option<String>,
    ) -> ControlResult<ListPage<Evidence>> {
        self.evidence_list(
            actor,
            EvidenceList {
                project_id,
                limit: Some(100),
                cursor,
                work_item_id: Some(work),
                execution_id: None,
                candidate_sha,
                kind: None,
                verification: Some(EvidenceVerification::Verified),
            },
        )
        .await
    }
}
