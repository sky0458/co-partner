//! Bounded read-only projections; every invocation runs inside the domain authorization transaction.
use super::{storage, SqliteControlTransaction};
use co_partner_contracts::{
    observer::{Observation, ObservationPage, Ordering, Topic},
    v1::{ControlError, ControlResult, ErrorCode},
};
use serde_json::{json, Value};
fn invalid_row() -> ControlError {
    ControlError {
        code: ErrorCode::InternalError,
        message: "Observation unavailable.".into(),
        retryable: false,
        details: Default::default(),
    }
}
const BODY_PAGE_CHARS: usize = 8192;
// Detail rows are limited by their legal source field bounds (largest: 8192 bytes
// escaped to at most 6x, plus row metadata). A large Git target reference is
// explicitly split in SQL. Grouping by cumulative wire bytes may straddle one
// row at a boundary, so leave one whole row and framing/delta overhead.
const DETAIL_GROUP_WIRE_BYTES: i64 = 512 * 1024;
const DETAIL_MAX_WIRE_BYTES: usize = 640 * 1024;
fn absent() -> ControlError {
    ControlError {
        code: ErrorCode::NotFound,
        message: "Requirement revision unavailable.".into(),
        retryable: false,
        details: Default::default(),
    }
}
fn decode(raw: Vec<String>) -> ControlResult<Vec<Value>> {
    raw.iter()
        .map(|row| serde_json::from_str(row).map_err(|_| invalid_row()))
        .collect()
}
fn text_page(text: &str, page: u32, mut meta: Value) -> ControlResult<ObservationPage> {
    // Rust Unicode scalar iteration preserves NUL and every multibyte character.
    // 8192 scalars fit < 64KiB of JSON even for control characters escaped as six bytes.
    let total_pages = text.chars().count().div_ceil(BODY_PAGE_CHARS).max(1);
    let page = page as usize;
    if page >= total_pages {
        return Err(absent());
    }
    let fragment: String = text
        .chars()
        .skip(page * BODY_PAGE_CHARS)
        .take(BODY_PAGE_CHARS)
        .collect();
    meta["bodyPageCount"] = json!(total_pages);
    let id = meta["bodyVersion"].as_str().map_or_else(
        || format!("project-ref:{page}"),
        |version| format!("body:{version}:{page}"),
    );
    Ok(ObservationPage {
        rows: vec![json!({"id":id,"text":fragment})],
        meta,
    })
}
impl SqliteControlTransaction {
    pub(super) async fn observer_read(
        &mut self,
        actor: &str,
        q: &Observation,
        now: i64,
    ) -> ControlResult<ObservationPage> {
        let n = i64::from(q.limit);
        let offset = n * i64::from(q.page);
        let result = match q.topic {
            Topic::ManageProject
            | Topic::ManageMembers
            | Topic::ManageRequirements
            | Topic::ManageRequirement
            | Topic::ManageReconcile
            | Topic::ManageDecisions => {
                // Domain has already required OWNER/EDITOR membership where appropriate.
                let p = q.project.as_deref().ok_or_else(absent)?;
                let rel=match q.topic {
                    Topic::ManageProject=>"SELECT json_object('id',p.id,'label',p.name,'slug',p.slug,'revision',CAST(p.revision AS TEXT),'enabled',p.enabled,'repository',p.repository_url,'baseRef',p.target_ref,'policy',json(s.policy_json)) AS row FROM projects p JOIN project_policies s ON p.id=s.project_id AND p.policy_version=s.version WHERE p.id=?1 AND ?2 IS NULL",
                    Topic::ManageMembers=>"SELECT json_object('id',u.id,'label',u.display_name,'kind',u.kind,'enabled',u.enabled,'roles',json(coalesce((SELECT json_group_array(role) FROM (SELECT role FROM project_members n WHERE n.project_id=?1 AND n.principal_id=u.id AND n.revoked_at_ms IS NULL ORDER BY role)),'[]'))) AS row FROM principals u WHERE EXISTS(SELECT 1 FROM project_members m WHERE m.project_id=?1 AND m.principal_id=u.id) AND ?2 IS NULL ORDER BY u.display_name,u.id",
                    Topic::ManageRequirements=>"SELECT json_object('id',r.id,'label',v.title,'revision',CAST(r.revision AS TEXT),'version',CAST(r.head_version AS TEXT),'archived',r.archived_at_ms IS NOT NULL,'priority',v.priority,'runId',x.id,'runState',x.state,'runRevision',CAST(x.revision AS TEXT),'base',json(v.repository_base_json)) AS row FROM requirements r JOIN requirement_versions v ON v.project_id=r.project_id AND v.requirement_id=r.id AND v.version=r.head_version LEFT JOIN requirement_runs x ON x.id=(SELECT a.id FROM requirement_runs a WHERE a.project_id=r.project_id AND a.requirement_id=r.id ORDER BY run_no DESC LIMIT 1) WHERE r.project_id=?1 AND ?2 IS NULL ORDER BY r.updated_at_ms DESC,r.id",
                    Topic::ManageReconcile=>"SELECT json_object('id',e.id,'label',w.title,'state',e.state,'run',w.run_id,'item',w.id,'candidateEpoch',CAST(e.candidate_epoch AS TEXT),'candidateSha',e.candidate_sha,'principal',e.principal_id,'ended',e.ended_at_ms,'external',e.external_ref IS NOT NULL) AS row FROM executions e JOIN work_items w ON w.id=e.work_item_id AND w.project_id=e.project_id WHERE e.project_id=?1 AND ?2 IS NULL AND e.reconciliation_state='PENDING' ORDER BY e.ended_at_ms,e.id",
                    Topic::ManageDecisions=>"SELECT json_object('id',d.id,'label',d.question,'revision',CAST(d.revision AS TEXT),'options',json(d.options_json),'freeText',d.allow_free_text,'run',d.run_id,'item',d.work_item_id) AS row FROM decisions d WHERE d.project_id=?1 AND ?2 IS NULL AND d.state='OPEN' ORDER BY d.created_at_ms,d.id",
                    Topic::ManageRequirement=>"SELECT json_object('id',r.id,'label',v.title,'revision',CAST(r.revision AS TEXT),'version',CAST(r.head_version AS TEXT),'archived',r.archived_at_ms IS NOT NULL,'priority',v.priority,'base',json(v.repository_base_json),'criteria',json(v.acceptance_json),'references',json(v.references_json),'body',v.body_markdown) AS row FROM requirements r JOIN requirement_versions v ON v.project_id=r.project_id AND v.requirement_id=r.id AND v.version=r.head_version WHERE r.project_id=?1 AND r.id=?2",
                    _=>unreachable!()
                };
                let rows: Vec<String> =
                    sqlx::query_scalar(&format!("SELECT row FROM ({rel}) LIMIT ?3 OFFSET ?4"))
                        .bind(p)
                        .bind(&q.requirement)
                        .bind(n)
                        .bind(offset)
                        .fetch_all(&mut *self.tx)
                        .await
                        .map_err(storage)?;
                let total: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM ({rel})"))
                    .bind(p)
                    .bind(&q.requirement)
                    .fetch_one(&mut *self.tx)
                    .await
                    .map_err(storage)?;
                ObservationPage {
                    rows: decode(rows)?,
                    meta: json!({"total":total}),
                }
            }
            Topic::HistoryProjects | Topic::HistoryTasks | Topic::HistoryDetail => {
                return Err(invalid_row())
            }
            Topic::WebSessions
            | Topic::ManageMe
            | Topic::ManageUsers
            | Topic::ManageClients
            | Topic::ManageInvites
            | Topic::ManageKeys
            | Topic::ManageClientInvitations => return Err(invalid_row()),
            Topic::Projects | Topic::Agents => {
                let rel = if q.topic == Topic::Projects {
                    "SELECT p.id,p.name AS label,p.enabled, CASE WHEN length(CAST(p.target_ref AS BLOB))<=4096 THEN p.target_ref ELSE NULL END AS ref, length(CAST(p.target_ref AS BLOB))>4096 AS refPaged,NULL AS model FROM projects p WHERE EXISTS(SELECT 1 FROM project_members m WHERE m.principal_id=?1 AND m.project_id=p.id AND m.revoked_at_ms IS NULL) AND (?2 IS NULL OR p.id=?2) AND ?3 IS NULL"
                } else {
                    "SELECT DISTINCT p.id,p.display_name AS label,(p.enabled AND ep.enabled) AS enabled,ep.engine AS ref,0 AS refPaged,ep.model_label AS model FROM executor_profiles ep JOIN principals p ON p.id=ep.principal_id JOIN project_members pm ON pm.principal_id=p.id AND pm.revoked_at_ms IS NULL AND pm.role IN ('DEVELOPER','VALIDATOR','REVIEWER') WHERE EXISTS(SELECT 1 FROM project_members me WHERE me.project_id=pm.project_id AND me.principal_id=?1 AND me.revoked_at_ms IS NULL) AND (?2 IS NULL OR pm.project_id=?2) AND (?3 IS NULL OR p.id=?3)"
                };
                // Limit the directory before looking up per-row counts. Executor totals may
                // only cover visible projects, even when an agent also belongs to other teams.
                let (requirements, inflight) = if q.topic == Topic::Projects {
                    ("(SELECT count(*) FROM requirements r WHERE r.project_id=d.id)",
                     "(SELECT count(*) FROM executions e WHERE e.project_id=d.id AND e.state IN ('LEASED','RUNNING') AND min(e.lease_expires_at_ms,e.hard_deadline_ms)>?6)")
                } else {
                    ("NULL",
                     "(SELECT count(*) FROM executions e WHERE e.principal_id=d.id AND e.state IN ('LEASED','RUNNING') AND min(e.lease_expires_at_ms,e.hard_deadline_ms)>?6 AND (?2 IS NULL OR e.project_id=?2) AND EXISTS(SELECT 1 FROM project_members me WHERE me.project_id=e.project_id AND me.principal_id=?1 AND me.revoked_at_ms IS NULL))")
                };
                let sql=format!("WITH d AS MATERIALIZED (SELECT * FROM ({rel}) ORDER BY label,id LIMIT ?4 OFFSET ?5) SELECT json_object('id',id,'label',label,'enabled',enabled,'ref',ref,'refPaged',refPaged,'model',model,'requirements',{requirements},'inflight',{inflight}) FROM d ORDER BY label,id");
                let raw = sqlx::query_scalar(&sql)
                    .bind(actor)
                    .bind(&q.project)
                    .bind(&q.agent)
                    .bind(n)
                    .bind(offset)
                    .bind(now)
                    .fetch_all(&mut *self.tx)
                    .await
                    .map_err(storage)?;
                // The filtered agent list already subscribes to this project's
                // authorization. Include its visibility in that same snapshot,
                // rather than opening a ninth WS subscription just to watch an ID.
                let (total, available): (i64, Option<bool>) = sqlx::query_as(&format!(
                    "SELECT (SELECT count(*) FROM ({rel})), CASE WHEN ?4 AND ?2 IS NOT NULL THEN EXISTS(SELECT 1 FROM projects p WHERE p.id=?2 AND p.enabled=1 AND EXISTS(SELECT 1 FROM project_members m WHERE m.project_id=p.id AND m.principal_id=?1 AND m.revoked_at_ms IS NULL)) END"
                ))
                .bind(actor)
                .bind(&q.project)
                .bind(&q.agent)
                .bind(q.topic == Topic::Agents)
                .fetch_one(&mut *self.tx)
                .await
                .map_err(storage)?;
                let mut meta = json!({"total":total});
                if let Some(available) = available {
                    meta["selectedProjectAvailable"] = json!(available);
                }
                ObservationPage {
                    rows: decode(raw)?,
                    meta,
                }
            }
            Topic::Tasks => {
                let cte = include_str!("observer/tasks.sql");
                let order = match q.sort {
                    Ordering::Recent => "updated_at_ms DESC,id",
                    Ordering::Priority => "priority DESC,updated_at_ms DESC,id",
                    Ordering::Title => "title COLLATE NOCASE,id",
                };
                // Search title and external ID independently. This avoids looking up the
                // current revision of every requirement before evaluating a selective term.
                // SQLite CROSS JOIN preserves this selective order instead of scanning all
                // requirements first and then probing a tiny materialized match set.
                let (matches, source) = if q.keyword.is_some() {
                    ("matches AS MATERIALIZED (SELECT v.project_id,v.requirement_id AS id,v.version FROM permitted pm CROSS JOIN requirement_versions v ON v.project_id=pm.project_id WHERE instr(lower(v.title),lower(?4))>0 UNION SELECT r.project_id,r.id,r.head_version FROM permitted pm CROSS JOIN requirements r ON r.project_id=pm.project_id WHERE r.external_ref IS NOT NULL AND instr(lower(r.external_ref),lower(?4))>0),",
                     "matches hit CROSS JOIN requirements r ON (r.project_id,r.id,r.head_version)=(hit.project_id,hit.id,hit.version)")
                } else {
                    (
                        "",
                        "permitted pm CROSS JOIN requirements r ON pm.project_id=r.project_id",
                    )
                };
                let query = cte
                    .replace("__ORDER__", order)
                    .replace("__MATCHES__", matches)
                    .replace("__SOURCE__", source);
                let raw: String = sqlx::query_scalar(&query)
                    .bind(actor)
                    .bind(&q.project)
                    .bind(q.priority.map(i64::from))
                    .bind(&q.keyword)
                    .bind(&q.agent)
                    .bind(&q.status)
                    .bind(n)
                    .bind(offset)
                    .bind(now)
                    .fetch_one(&mut *self.tx)
                    .await
                    .map_err(storage)?;
                serde_json::from_str(&raw).map_err(|_| invalid_row())?
            }
            Topic::ProjectRef => {
                // Registered target refs are immutable and reject NUL. SQLite can select the
                // requested Unicode slice without allocating the full arbitrarily long value.
                let offset = i64::from(q.page) * BODY_PAGE_CHARS as i64;
                let (chars, fragment): (i64, String) = sqlx::query_as(
                    "SELECT length(target_ref),substr(target_ref,?+1,?) FROM projects WHERE id=?",
                )
                .bind(offset)
                .bind(BODY_PAGE_CHARS as i64)
                .bind(&q.project)
                .fetch_optional(&mut *self.tx)
                .await
                .map_err(storage)?
                .ok_or_else(absent)?;
                let pages = (chars.max(1) as usize).div_ceil(BODY_PAGE_CHARS);
                if q.page as usize >= pages {
                    return Err(absent());
                }
                ObservationPage {
                    rows: vec![json!({"id":format!("project-ref:{}",q.page),"text":fragment})],
                    meta: json!({"bodyPageCount":pages}),
                }
            }
            Topic::ActiveAgents => {
                let version = q
                    .version
                    .as_deref()
                    .ok_or_else(absent)?
                    .parse::<i64>()
                    .map_err(|_| absent())?;
                let head: Option<i64> = sqlx::query_scalar(
                    "SELECT head_version FROM requirements WHERE project_id=? AND id=?",
                )
                .bind(&q.project)
                .bind(&q.requirement)
                .fetch_optional(&mut *self.tx)
                .await
                .map_err(storage)?;
                if head != Some(version) {
                    return Err(absent());
                }
                let active = "SELECT p.id,p.display_name AS label,COUNT(*) AS inflight FROM requirement_runs r JOIN work_items w ON (w.project_id,w.run_id)=(r.project_id,r.id) JOIN executions e ON (e.project_id,e.work_item_id)=(w.project_id,w.id) JOIN principals p ON p.id=e.principal_id WHERE r.project_id=?1 AND r.requirement_id=?2 AND r.requirement_version=?3 AND r.id=(SELECT x.id FROM requirement_runs x WHERE x.project_id=?1 AND x.requirement_id=?2 AND x.requirement_version=?3 ORDER BY x.run_no DESC LIMIT 1) AND e.state IN ('LEASED','RUNNING') AND min(e.lease_expires_at_ms,e.hard_deadline_ms)>?4 GROUP BY p.id,p.display_name";
                let raw: Vec<String> = sqlx::query_scalar(&format!("SELECT json_object('id',id,'label',label,'inflight',inflight) FROM ({active}) ORDER BY label,id LIMIT ?5 OFFSET ?6"))
                    .bind(&q.project).bind(&q.requirement).bind(version).bind(now).bind(n).bind(offset).fetch_all(&mut *self.tx).await.map_err(storage)?;
                let total: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM ({active})"))
                    .bind(&q.project)
                    .bind(&q.requirement)
                    .bind(version)
                    .bind(now)
                    .fetch_one(&mut *self.tx)
                    .await
                    .map_err(storage)?;
                ObservationPage {
                    rows: decode(raw)?,
                    meta: json!({"total":total,"bodyVersion":version.to_string()}),
                }
            }
            Topic::Detail => {
                let version: i64 = sqlx::query_scalar(
                    "SELECT head_version FROM requirements WHERE project_id=? AND id=?",
                )
                .bind(&q.project)
                .bind(&q.requirement)
                .fetch_optional(&mut *self.tx)
                .await
                .map_err(storage)?
                .ok_or_else(absent)?;
                let raw: Vec<(String, bool)> = sqlx::query_as(include_str!("observer/detail.sql"))
                    .bind(&q.project)
                    .bind(&q.requirement)
                    .bind(now)
                    .bind(n)
                    .bind(i64::from(q.page))
                    .bind(DETAIL_GROUP_WIRE_BYTES)
                    .fetch_all(&mut *self.tx)
                    .await
                    .map_err(storage)?;
                let more = raw.first().is_some_and(|(_, more)| *more);
                let rows = decode(raw.into_iter().map(|(row, _)| row).collect())?;
                // Check the actual encoding, not character counts; malformed or unbounded
                // storage content is an explicit error rather than an oversized WS frame.
                if serde_json::to_vec(&rows).map_err(|_| invalid_row())?.len()
                    > DETAIL_MAX_WIRE_BYTES
                {
                    return Err(invalid_row());
                }
                ObservationPage {
                    rows,
                    meta: json!({"more":more, "bodyVersion":version.to_string()}),
                }
            }
            Topic::Body => {
                // A revision is immutable; reject an obsolete head instead of returning a
                // different revision. The authorization check and this read share the same transaction.
                let version = q
                    .version
                    .as_deref()
                    .ok_or_else(absent)?
                    .parse::<i64>()
                    .map_err(|_| absent())?;
                let body: String = sqlx::query_scalar("SELECT v.body_markdown FROM requirements r JOIN requirement_versions v ON (v.project_id,v.requirement_id,v.version)=(r.project_id,r.id,r.head_version) WHERE r.project_id=? AND r.id=? AND v.version=?")
                    .bind(&q.project).bind(&q.requirement).bind(version).fetch_optional(&mut *self.tx).await.map_err(storage)?.ok_or_else(absent)?;
                text_page(&body, q.page, json!({"bodyVersion":version.to_string()}))?
            }
        };
        Ok(result)
    }
}
