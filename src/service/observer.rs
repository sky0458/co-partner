use super::*;
#[derive(Clone)]
pub struct ObserverService {
    pub(super) domain: ObserverDomain,
    pub(super) work: WorkDomain,
    pub(super) history: HistoryDomain,
}
impl ObserverService {
    pub async fn wait_observation(&self, seen: u64) -> u64 {
        self.domain.wait_observation(seen).await
    }
    pub async fn observation_stamp(&self, actor: &AuthContext) -> ControlResult<(i64, i64)> {
        self.domain.observation_stamp(actor).await
    }
    pub async fn observe(
        &self,
        actor: &AuthContext,
        q: &crate::contracts::observer::Observation,
    ) -> ControlResult<crate::contracts::observer::ObservationPage> {
        use crate::contracts::observer::Topic;
        let mut page = match q.topic {
            Topic::HistoryProjects | Topic::HistoryTasks | Topic::HistoryDetail => {
                self.history.observe_history(actor, q).await?
            }
            _ => self.domain.observe(actor, q).await?,
        };
        if let (crate::contracts::observer::Topic::Detail, Some(project)) =
            (q.topic, q.project.as_ref())
        {
            let eligible = self
                .work
                .work_item_list(
                    actor,
                    WorkItemList {
                        project_id: project.clone(),
                        limit: Some(100),
                        cursor: None,
                        run_id: None,
                        requirement_id: q.requirement.clone(),
                        phase: None,
                        state: None,
                        eligible_only: Some(true),
                        capabilities: None,
                    },
                )
                .await?;
            page.meta["claimability"] = if !eligible.items.is_empty() {
                "ELIGIBLE"
            } else if eligible.next_cursor.is_some() {
                "UNKNOWN"
            } else {
                "NOT_ELIGIBLE"
            }
            .into();
        }
        Ok(page)
    }
}
