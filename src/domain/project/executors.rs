use super::*;
impl ProjectDomain {
    pub async fn executor_list(
        &self,
        actor: &AuthContext,
        input: ExecutorList,
    ) -> ControlResult<ListPage<PrincipalProfile>> {
        let mut tx = self.store.begin_read().await?;
        authorize(&mut tx, actor, &input.project_id, &["OWNER", "DISPATCHER"]).await?;
        let role = match input.phase {
            Some(WorkPhase::Develop) => Some("DEVELOPER"),
            Some(WorkPhase::Validate) => Some("VALIDATOR"),
            Some(WorkPhase::Review) => Some("REVIEWER"),
            Some(WorkPhase::Deliver) => return Err(invalid("phase")),
            None => None,
        };
        let cursor = CursorPage::new(
            &mut tx,
            actor,
            "executor_list",
            &(&input.project_id, &input.phase, &input.enabled),
            input.limit,
            input.cursor.as_deref(),
        )
        .await?;
        let project = tx.project(&input.project_id).await?.ok_or_else(not_found)?;
        let current = policy_dto(
            &tx.policy(&project.id, project.policy_version)
                .await?
                .ok_or_else(internal)?,
        )?
        .policy;
        let rows = tx
            .executor_page(
                &input,
                role,
                current.workflow.is_some(),
                &cursor.position,
                cursor.limit + 1,
            )
            .await?;
        let result = cursor.finish(
            rows,
            |r| PagePosition {
                time: r.created_at_ms,
                id: r.principal_id.clone(),
            },
            |r| {
                Ok(PrincipalProfile {
                    principal_id: r.principal_id.clone(),
                    kind: "EXECUTOR".into(),
                    display_name: r.display_name.clone(),
                    engine: Some(r.engine.clone()),
                    model_label: r.model_label.clone(),
                    capabilities: serde_json::from_str(&r.capabilities_json)
                        .map_err(|_| internal())?,
                    enabled: r.enabled,
                    revision: r.revision.to_string(),
                })
            },
        )?;
        tx.commit().await?;
        Ok(result)
    }
}
