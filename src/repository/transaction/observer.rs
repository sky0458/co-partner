//! Bounded read-only projections; every invocation runs inside the domain authorization transaction.
use super::{storage, SqliteTransaction};
use crate::contracts::{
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

impl SqliteTransaction {
    pub(super) async fn observer_read(
        &mut self,
        actor: &str,
        admin: bool,
        q: &Observation,
        now: i64,
    ) -> ControlResult<ObservationPage> {
        let n = i64::from(q.limit);
        let offset = n * i64::from(q.page);
        let result = match q.topic {
            Topic::ManageProject | Topic::ManageMembers | Topic::ManageRequirement => {
                let p = q.project.as_deref().ok_or_else(absent)?;
                let rel = match q.topic {
                    Topic::ManageProject => "SELECT json_object('id',p.id,'label',p.name,'slug',p.slug,'revision',CAST(p.revision AS TEXT),'policyVersion',p.policy_version,'enabled',p.enabled,'repository',p.repository_url,'baseRef',p.target_ref,'policy',json(s.policy_json)) AS row FROM projects p JOIN project_policies s ON p.id=s.project_id AND p.policy_version=s.version WHERE p.id=?1 AND ?2 IS NULL",
                    Topic::ManageMembers => "SELECT json_object('id',u.id,'label',u.display_name,'kind',u.kind,'enabled',u.enabled,'engine',ep.engine,'model',ep.model_label,'roles',json(coalesce((SELECT json_group_array(role) FROM (SELECT role FROM project_members n WHERE n.project_id=?1 AND n.principal_id=u.id AND n.revoked_at_ms IS NULL ORDER BY role)),'[]'))) AS row FROM principals u LEFT JOIN executor_profiles ep ON ep.principal_id=u.id WHERE EXISTS(SELECT 1 FROM project_members m WHERE m.project_id=?1 AND m.principal_id=u.id AND m.revoked_at_ms IS NULL) AND ?2 IS NULL ORDER BY u.kind DESC,u.display_name,u.id",
                    Topic::ManageRequirement => "SELECT json_object('id',r.id,'label',v.title,'revision',CAST(r.revision AS TEXT),'version',CAST(r.head_version AS TEXT),'archived',r.archived_at_ms IS NOT NULL,'priority',v.priority,'base',json(v.repository_base_json),'criteria',json(v.acceptance_json),'references',json(v.references_json),'body',v.body_markdown) AS row FROM requirements r JOIN requirement_versions v ON v.project_id=r.project_id AND v.requirement_id=r.id AND v.version=r.head_version WHERE r.project_id=?1 AND r.id=?2",
                    _ => unreachable!(),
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
            Topic::HistoryProjects
            | Topic::HistoryTasks
            | Topic::HistoryDetail
            | Topic::WebSessions
            | Topic::ManageClients
            | Topic::ManageKeys
            | Topic::ManageClientInvitations => return Err(invalid_row()),
            Topic::Projects => {
                // Single-project queries include the full target_ref; list queries bound it at 4KiB.
                let ref_expr = if q.project.is_some() {
                    "p.target_ref AS ref, 0 AS refPaged"
                } else {
                    "CASE WHEN length(CAST(p.target_ref AS BLOB))<=4096 THEN p.target_ref ELSE NULL END AS ref, length(CAST(p.target_ref AS BLOB))>4096 AS refPaged"
                };
                let rel = format!(
                    "SELECT p.id,p.slug,p.name AS label,p.repository_url AS repository,p.enabled,p.revision,p.policy_version,{ref_expr} FROM projects p WHERE EXISTS(SELECT 1 FROM project_members m WHERE m.principal_id=?1 AND m.project_id=p.id AND m.revoked_at_ms IS NULL) AND (?2 IS NULL OR p.id=?2) AND (?3 IS NULL OR instr(lower(p.name),lower(?3))>0 OR instr(lower(p.slug),lower(?3))>0)"
                );
                let sql = format!(
                    "WITH d AS MATERIALIZED (SELECT * FROM ({rel}) ORDER BY label,id LIMIT ?4 OFFSET ?5) \
                     SELECT json_object(\
                      'id',id,'slug',slug,'label',label,'repository',repository,'enabled',enabled,\
                      'revision',CAST(revision AS TEXT),'policyVersion',policy_version,\
                      'ref',ref,'refPaged',refPaged,\
                      'requirements',(SELECT count(*) FROM requirements r WHERE r.project_id=d.id AND r.archived_at_ms IS NULL),\
                      'active',(SELECT count(*) FROM requirement_runs u WHERE u.project_id=d.id AND u.state IN ('ACTIVE','PAUSED','CANCELLING')),\
                      'done',(SELECT count(*) FROM requirement_runs u JOIN requirements r ON r.id=u.requirement_id AND r.project_id=u.project_id AND r.head_version=u.requirement_version WHERE u.project_id=d.id AND r.archived_at_ms IS NULL AND u.state='DONE'),\
                      'externalCompleted',(SELECT count(*) FROM requirement_external_closures c JOIN requirements r ON (r.project_id,r.id,r.head_version)=(c.project_id,c.requirement_id,c.requirement_version) WHERE c.project_id=d.id AND c.disposition='EXTERNAL_COMPLETED' AND r.archived_at_ms IS NULL),\
                      'superseded',(SELECT count(*) FROM requirement_external_closures c JOIN requirements r ON (r.project_id,r.id,r.head_version)=(c.project_id,c.requirement_id,c.requirement_version) WHERE c.project_id=d.id AND c.disposition='SUPERSEDED' AND r.archived_at_ms IS NULL),\
                      'members',(SELECT count(DISTINCT m.principal_id) FROM project_members m WHERE m.project_id=d.id AND m.revoked_at_ms IS NULL),\
                      'inflight',(SELECT count(*) FROM executions e WHERE e.project_id=d.id AND e.state IN ('LEASED','RUNNING') AND min(e.lease_expires_at_ms,e.hard_deadline_ms)>?6)\
                     ) FROM d ORDER BY label,id"
                );
                let raw = sqlx::query_scalar(&sql)
                    .bind(actor)
                    .bind(&q.project)
                    .bind(&q.keyword)
                    .bind(n)
                    .bind(offset)
                    .bind(now)
                    .fetch_all(&mut *self.tx)
                    .await
                    .map_err(storage)?;
                let total: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM ({rel})"))
                    .bind(actor)
                    .bind(&q.project)
                    .bind(&q.keyword)
                    .fetch_one(&mut *self.tx)
                    .await
                    .map_err(storage)?;
                ObservationPage {
                    rows: decode(raw)?,
                    meta: json!({"total":total}),
                }
            }
            Topic::Executors => {
                // Use the same set for membership, nested project descriptors and live leases.
                // An unrestricted administrator can also see executors that have no projects.
                let permitted = if admin {
                    "SELECT id AS project_id FROM projects WHERE (?2 IS NULL OR id=?2)"
                } else {
                    "SELECT DISTINCT project_id FROM project_members WHERE principal_id=?1 AND revoked_at_ms IS NULL AND (?2 IS NULL OR project_id=?2)"
                };
                let assigned = "EXISTS(SELECT 1 FROM project_members pm JOIN permitted v ON v.project_id=pm.project_id WHERE pm.principal_id=p.id AND pm.revoked_at_ms IS NULL)";
                let scope = if admin && q.project.is_none() {
                    "1"
                } else {
                    assigned
                };
                let rel = format!(
                    "SELECT p.id,p.display_name AS label,p.enabled,ep.engine,ep.model_label AS model,\
                     coalesce(ep.capabilities_json,'[]') AS capabilities,CAST(ep.revision AS TEXT) AS profileRevision,ep.enabled AS profileEnabled \
                     FROM principals p LEFT JOIN executor_profiles ep ON ep.principal_id=p.id \
                     WHERE p.kind='EXECUTOR' AND {scope} \
                     AND (?3 IS NULL OR p.id=?3) \
                     AND (?4 IS NULL OR instr(lower(p.display_name),lower(?4))>0 OR instr(p.id,?4)>0 OR instr(lower(coalesce(ep.engine,'')),lower(?4))>0) \
                     AND (?5 IS NULL OR (?5='ENABLED_EXECUTOR' AND p.enabled=1))"
                );
                let sql = format!(
                    "WITH permitted AS MATERIALIZED ({permitted}), d AS MATERIALIZED (SELECT * FROM ({rel}) ORDER BY enabled DESC,label,id LIMIT ?6 OFFSET ?7) \
                     SELECT json_object(\
                      'id',id,'label',label,'enabled',enabled,'engine',engine,'model',model,\
                      'capabilities',json(capabilities),'profileRevision',profileRevision,'profileEnabled',profileEnabled,\
                      'inflight',(SELECT count(*) FROM executions e WHERE e.principal_id=d.id AND e.state IN ('LEASED','RUNNING') AND min(e.lease_expires_at_ms,e.hard_deadline_ms)>?8 AND e.project_id IN (SELECT project_id FROM permitted)),\
                      'projects',json(coalesce((SELECT json_group_array(json_object('projectId',pr.id,'projectName',pr.name,'roles',json(coalesce((SELECT json_group_array(m2.role ORDER BY m2.role) FROM project_members m2 WHERE m2.project_id=pr.id AND m2.principal_id=d.id AND m2.revoked_at_ms IS NULL),'[]')))) FROM projects pr JOIN permitted v ON v.project_id=pr.id WHERE EXISTS(SELECT 1 FROM project_members m WHERE m.project_id=pr.id AND m.principal_id=d.id AND m.revoked_at_ms IS NULL)),'[]'))\
                     ) FROM d ORDER BY enabled DESC,label,id"
                );
                let raw = sqlx::query_scalar(&sql)
                    .bind(actor)
                    .bind(&q.project)
                    .bind(&q.agent)
                    .bind(&q.keyword)
                    .bind(&q.status)
                    .bind(n)
                    .bind(offset)
                    .bind(now)
                    .fetch_all(&mut *self.tx)
                    .await
                    .map_err(storage)?;
                let total: i64 = sqlx::query_scalar(&format!(
                    "WITH permitted AS MATERIALIZED ({permitted}) SELECT count(*) FROM ({rel})"
                ))
                .bind(actor)
                .bind(&q.project)
                .bind(&q.agent)
                .bind(&q.keyword)
                .bind(&q.status)
                .fetch_one(&mut *self.tx)
                .await
                .map_err(storage)?;
                ObservationPage {
                    rows: decode(raw)?,
                    meta: json!({"total":total}),
                }
            }
            Topic::Tasks => {
                let cte = include_str!("observer/tasks.sql");
                let order = match q.sort {
                    Ordering::Recent => "updated_at_ms DESC,id",
                    Ordering::Priority => "priority DESC,updated_at_ms DESC,id",
                    Ordering::Title => "title COLLATE NOCASE,id",
                };
                // Status and phase do not depend on version text for off-page drafts. On
                // a recent, unfiltered list they can be counted exactly without projecting
                // every draft. Other sorts, filters and boards keep their full selection.
                let recent = q.sort == Ordering::Recent
                    && !q.board
                    && q.status.is_none()
                    && q.priority.is_none()
                    && q.priority_band.is_none()
                    && q.stage.is_none()
                    && q.agent.is_none()
                    && q.keyword.is_none();
                let (matches, source) = if recent {
                    (include_str!("observer/recent_task_keys.sql"),
                        "candidate_keys k CROSS JOIN requirements r ON (r.project_id,r.id)=(k.project_id,k.id)")
                } else if q.keyword.is_some() {
                    ("matches AS MATERIALIZED (SELECT v.project_id,v.requirement_id AS id,v.version FROM permitted pm CROSS JOIN requirement_versions v ON v.project_id=pm.project_id WHERE instr(lower(v.title),lower(?4))>0 UNION SELECT r.project_id,r.id,r.head_version FROM permitted pm CROSS JOIN requirements r ON r.project_id=pm.project_id WHERE r.external_ref IS NOT NULL AND instr(lower(r.external_ref),lower(?4))>0),",
                     "matches hit CROSS JOIN requirements r ON (r.project_id,r.id,r.head_version)=(hit.project_id,hit.id,hit.version)")
                } else {
                    (
                        "",
                        "permitted pm CROSS JOIN requirements r ON pm.project_id=r.project_id",
                    )
                };
                let pick = if recent {
                    "picked AS MATERIALIZED (SELECT f.* FROM filtered f JOIN recent_page k ON (f.project_id,f.id)=(k.project_id,k.id) ORDER BY f.updated_at_ms DESC,f.id)".into()
                } else if q.board {
                    format!(
                        "ranked AS (SELECT *, ROW_NUMBER() OVER(PARTITION BY stage ORDER BY attention DESC, {order}) AS rn FROM filtered), \
                         picked AS MATERIALIZED (SELECT * FROM ranked WHERE rn<=?7 ORDER BY CASE stage WHEN 'TODO' THEN 1 WHEN 'DEVELOP' THEN 2 WHEN 'VALIDATE' THEN 3 WHEN 'REVIEW' THEN 4 WHEN 'DELIVER' THEN 5 ELSE 6 END, rn)"
                    )
                } else {
                    format!(
                        "picked AS MATERIALIZED (SELECT * FROM filtered ORDER BY {order} LIMIT ?7 OFFSET ?8)"
                    )
                };
                let query = cte
                    .replace("__MATCHES__", matches)
                    .replace("__SOURCE__", source)
                    .replace("__PICK__", &pick)
                    .replace("__FACET_FILTER__", "(?6 IS NULL OR status=?6 OR (?6='ATTENTION' AND attention)) AND (?12 IS NULL OR stage=?12)")
                    .replace("__DRAFT_SUPPLEMENT__", if recent {
                        "UNION ALL SELECT 'DRAFT','TODO',0,gap FROM (SELECT n - (SELECT count(*) FROM records) AS gap FROM visible_total) WHERE gap>0"
                    } else { "" });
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
                    .bind(q.include_archived)
                    .bind(&q.priority_band)
                    .bind(&q.stage)
                    .fetch_one(&mut *self.tx)
                    .await
                    .map_err(storage)?;
                let mut page: ObservationPage =
                    serde_json::from_str(&raw).map_err(|_| invalid_row())?;
                page.meta["board"] = json!(q.board);
                page
            }
            Topic::Inbox => {
                let raw: String = sqlx::query_scalar(include_str!("observer/inbox.sql"))
                    .bind(actor)
                    .bind(n)
                    .bind(offset)
                    .bind(&q.project)
                    .fetch_one(&mut *self.tx)
                    .await
                    .map_err(storage)?;
                serde_json::from_str(&raw).map_err(|_| invalid_row())?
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
                if serde_json::to_vec(&rows).map_err(|_| invalid_row())?.len()
                    > DETAIL_MAX_WIRE_BYTES
                {
                    return Err(invalid_row());
                }
                let roles: Vec<String> = sqlx::query_scalar(
                    "SELECT role FROM project_members WHERE project_id=? AND principal_id=? AND revoked_at_ms IS NULL ORDER BY role",
                )
                .bind(&q.project)
                .bind(actor)
                .fetch_all(&mut *self.tx)
                .await
                .map_err(storage)?;
                let policy_json: Option<String> = sqlx::query_scalar(
                    "SELECT s.policy_json FROM projects p JOIN project_policies s ON p.id=s.project_id AND p.policy_version=s.version WHERE p.id=?",
                )
                .bind(&q.project)
                .fetch_optional(&mut *self.tx)
                .await
                .map_err(storage)?;
                let allowed_delivery_modes = policy_json
                    .and_then(|s| serde_json::from_str::<Value>(&s).ok())
                    .and_then(|v| v.get("delivery")?.get("allowed_modes").cloned())
                    .unwrap_or_else(|| json!([]));
                ObservationPage {
                    rows,
                    meta: json!({
                        "more": more,
                        "bodyVersion": version.to_string(),
                        "actorRoles": roles,
                        "allowedDeliveryModes": allowed_delivery_modes,
                    }),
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
