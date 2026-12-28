use super::*;
impl ReviewDomain {
    /// Independent REVIEW settlement; immutable verdict, criterion evidence and findings.
    /// Explicitly interactive review: no executor or impersonated identity may enter.
    pub async fn check_human_reviewer(
        &self,
        actor: &AuthContext,
        project: &str,
    ) -> ControlResult<()> {
        let mut tx = self.store.begin_read().await?;
        authorize(&mut tx, actor, project, &["REVIEWER"]).await?;
        if !tx
            .principal(&actor.principal_id)
            .await?
            .is_some_and(|p| p.enabled && p.kind == "HUMAN")
            || !tx
                .executor_profile(&actor.principal_id)
                .await?
                .is_some_and(|p| p.enabled && p.engine == HUMAN_REVIEW)
        {
            return Err(error(
                ErrorCode::Forbidden,
                "An independently enrolled human reviewer is required.",
            ));
        }
        tx.commit().await
    }
}

impl ReviewDomain {
    /// Restrict acceptance criteria to this assignment in original requirement order.
    pub fn assigned_criteria(
        item: &WorkItem,
        criteria: Vec<AcceptanceCriterion>,
    ) -> Vec<AcceptanceCriterion> {
        criteria
            .into_iter()
            .filter(|c| item.criterion_ids.contains(&c.id))
            .collect()
    }
}
