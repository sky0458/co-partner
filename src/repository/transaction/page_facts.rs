//! Bounded projections for the current keyset page, on the caller's read snapshot.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub struct WorkFacts {
    pub dependencies: Vec<(String, Option<String>, String)>,
    pub attempts: Vec<(String, String, i64)>,
    pub live_execution: Option<String>,
}

#[derive(Default)]
pub struct WorkPageFacts {
    pub items: BTreeMap<String, WorkFacts>,
    pub runs: BTreeMap<String, (String, PolicyRow)>,
    pub contributions: BTreeSet<String>,
    pub review_approvals: BTreeSet<String>,
}

impl SqliteTransaction {
    /// Resolve only this page's facts, retaining the original per-work dependency order.
    pub async fn work_page_facts(
        &mut self,
        project: &str,
        items: &[WorkRow],
        eligible_actor: Option<&str>,
    ) -> ControlResult<WorkPageFacts> {
        let mut facts = WorkPageFacts::default();
        if items.is_empty() {
            return Ok(facts);
        }
        let ids = serde_json::to_string(&items.iter().map(|w| &w.id).collect::<Vec<_>>())
            .map_err(|_| internal_storage_encoding())?;
        let dependencies = sqlx::query_as::<_, (String, String, Option<String>, String)>(
            "SELECT d.work_item_id,p.id,p.candidate_sha,p.state
             FROM work_item_dependencies d JOIN work_items p
               ON p.project_id=d.project_id AND p.run_id=d.run_id AND p.id=d.depends_on_id
             WHERE d.project_id=? AND d.work_item_id IN (SELECT value FROM json_each(?))
             ORDER BY d.work_item_id,p.id",
        )
        .bind(project)
        .bind(&ids)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(storage)?;
        for (item, id, sha, state) in dependencies {
            facts
                .items
                .entry(item)
                .or_default()
                .dependencies
                .push((id, sha, state));
        }
        let attempts=sqlx::query_as::<_,(String,String,String,i64,Option<String>)>(
            "SELECT work_item_id,phase,state,COUNT(*),MAX(CASE WHEN state IN ('LEASED','RUNNING') THEN id END)
             FROM executions WHERE project_id=? AND work_item_id IN (SELECT value FROM json_each(?))
             GROUP BY work_item_id,phase,state")
            .bind(project).bind(&ids).fetch_all(&mut *self.tx).await.map_err(storage)?;
        for (item, phase, state, count, live) in attempts {
            let row = facts.items.entry(item).or_default();
            row.attempts.push((phase, state, count));
            if live.is_some() {
                row.live_execution = live;
            }
        }
        let Some(actor) = eligible_actor else {
            return Ok(facts);
        };
        let runs=sqlx::query(
            "SELECT DISTINCT r.id AS run_id,r.state AS run_state,p.*
             FROM work_items w JOIN requirement_runs r ON r.id=w.run_id AND r.project_id=w.project_id
             JOIN project_policies p ON p.project_id=r.project_id AND p.version=r.policy_version
             WHERE w.project_id=? AND w.id IN (SELECT value FROM json_each(?))")
            .bind(project).bind(&ids).fetch_all(&mut *self.tx).await.map_err(storage)?;
        for row in runs {
            facts.runs.insert(
                row.try_get("run_id").map_err(storage)?,
                (row.try_get("run_state").map_err(storage)?, policy_row(row)?),
            );
        }
        if items
            .iter()
            .any(|r| matches!(r.phase.as_str(), "REVIEW" | "VALIDATE"))
        {
            facts.contributions=sqlx::query_scalar(
                "WITH RECURSIVE ancestors(root,run_id,id) AS (
                   SELECT id,run_id,id FROM work_items WHERE project_id=? AND phase IN ('REVIEW','VALIDATE')
                     AND id IN (SELECT value FROM json_each(?))
                   UNION SELECT a.root,a.run_id,d.depends_on_id FROM ancestors a
                     JOIN work_item_dependencies d ON d.project_id=? AND d.run_id=a.run_id AND d.work_item_id=a.id)
                 SELECT DISTINCT a.root FROM ancestors a JOIN candidates c
                   ON c.project_id=? AND c.work_item_id=a.id WHERE c.created_by=?")
                .bind(project).bind(&ids).bind(project).bind(project).bind(actor)
                .fetch_all(&mut *self.tx).await.map_err(storage)?.into_iter().collect();
        }
        if items.iter().any(|r| r.phase == "VALIDATE") {
            facts.review_approvals = sqlx::query_scalar(
                "SELECT DISTINCT w.id FROM work_items w JOIN reviews r ON r.project_id=w.project_id AND r.work_item_id=w.id AND r.candidate_epoch=w.candidate_epoch
                 WHERE w.project_id=? AND w.phase='VALIDATE' AND w.id IN (SELECT value FROM json_each(?)) AND r.reviewer_id=? AND r.verdict='APPROVE'")
                .bind(project).bind(&ids).bind(actor).fetch_all(&mut *self.tx).await.map_err(storage)?.into_iter().collect();
        }
        Ok(facts)
    }
}
