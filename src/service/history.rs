use super::*;
#[derive(Clone)]
pub struct HistoryService {
    pub(super) domain: HistoryDomain,
}
impl HistoryService {
    pub async fn history_preview(
        &self,
        actor: &AuthContext,
        input: crate::contracts::history::HistoryBatch,
    ) -> ControlResult<serde_json::Value> {
        self.domain.history_preview(actor, input).await
    }
    pub async fn history_commit(
        &self,
        actor: &AuthContext,
        input: crate::contracts::history::HistoryCommit,
    ) -> ControlResult<serde_json::Value> {
        self.domain.history_commit(actor, input).await
    }
    pub async fn history_archive(
        &self,
        actor: &AuthContext,
        input: crate::contracts::history::HistoryArchive,
    ) -> ControlResult<serde_json::Value> {
        self.domain.history_archive(actor, input).await
    }
}
