use super::*;
impl HistoryDomain {
    pub async fn observe_history(
        &self,
        actor: &AuthContext,
        q: &Observation,
    ) -> ControlResult<ObservationPage> {
        if !(1..=100).contains(&q.limit)
            || q.page > 100_000
            || q.keyword.as_ref().is_some_and(|s| s.len() > 200)
            || q.version.is_some()
            || q.agent.is_some()
            || q.priority.is_some()
        {
            return Err(invalid("history query"));
        }
        match q.topic {
            Topic::HistoryProjects
                if q.project.as_deref().is_none_or(canonical_uuid)
                    && q.requirement.is_none()
                    && q.status.is_none() => {}
            Topic::HistoryTasks
                if q.project.as_deref().is_some_and(canonical_uuid)
                    && q.requirement.is_none()
                    && q.status.as_deref().is_none_or(|s| {
                        matches!(
                            s,
                            "ALL"
                                | "ARCHIVED"
                                | "COMPLETED"
                                | "CANDIDATE_DELIVERED"
                                | "DEVICE_UNVERIFIED"
                                | "PARTIAL"
                                | "UNKNOWN"
                        )
                    }) => {}
            Topic::HistoryDetail
                if q.project.as_deref().is_some_and(canonical_uuid)
                    && q.requirement.as_deref().is_some_and(canonical_uuid)
                    && q.limit == 1
                    && q.page == 0
                    && q.keyword.is_none()
                    && q.status.is_none() => {}
            _ => return Err(invalid("history query")),
        }
        let mut tx = self.store.begin_read().await?;
        authenticate(&mut tx, actor).await?;
        let native = self.identity.as_ref().ok_or_else(not_found)?;
        if actor.web_session_id.is_none() {
            return Err(error(
                ErrorCode::AuthenticationRequired,
                "Browser session required.",
            ));
        }
        if !tx.native_login_active(&actor.principal_id).await? {
            return Err(error(
                ErrorCode::Forbidden,
                "A real authenticated native human is required.",
            ));
        }
        let admin = actor.global_admin
            && tx
                .native_admin_current(&actor.principal_id, &native.profile().issuer)
                .await?
                == Some(true);
        let mut page = tx.history_observe(&actor.principal_id, admin, q).await?;
        if q.topic == Topic::HistoryProjects {
            for r in &mut page.rows {
                r["bound"] = json!(r["linkedProjectId"]
                    .as_str()
                    .zip(r["repository"].as_str())
                    .is_some_and(|(p, u)| self
                        .git
                        .as_ref()
                        .is_some_and(|g| g.allows_binding(p, u))))
            }
        }
        page.meta["admin"] = json!(admin);
        tx.commit().await?;
        Ok(page)
    }
}
