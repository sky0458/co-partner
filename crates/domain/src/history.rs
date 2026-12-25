//! Manual external history independent from executable control-plane state.
use super::*;
use co_partner_contracts::{
    history::*,
    observer::{Observation, ObservationPage, Topic},
};
#[derive(Clone, Serialize)]
struct PlannedProject {
    old: Option<HistoricalProjectRow>,
    existing_project_id: Option<String>,
    existing_revision: Option<i64>,
    create_project: bool,
    trusted_repository: bool,
    existing_tasks: Vec<Option<String>>,
}
#[derive(Serialize)]
struct CommittedProject {
    history_id: String,
    linked_project_id: Option<String>,
    key: String,
    task_ids: Vec<String>,
}
fn history_error() -> ControlError {
    error(ErrorCode::RevisionConflict,"History changed or conflicts with an immutable fact. Reload preview; no records overwritten.")
}
fn external_key(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-'))
}
fn known_time(s: &str, now: i64) -> ControlResult<i64> {
    if s.len() > 48 {
        return Err(invalid("evidence timestamp"));
    }
    let ms = DateTime::parse_from_rfc3339(s)
        .map_err(|_| invalid("evidence timestamp"))?
        .timestamp_millis();
    if ms > now + 300_000 || ms < 0 {
        return Err(invalid("evidence timestamp"));
    }
    Ok(ms)
}
fn evidence_link(s: &str) -> bool {
    s.len() <= 2048
        && url::Url::parse(s).is_ok_and(|u| {
            u.scheme() == "https"
                && u.host_str().is_some()
                && u.username().is_empty()
                && u.password().is_none()
                && u.query().is_none()
                && u.fragment().is_none()
                && !s.chars().any(char::is_control)
        })
}
fn validate_batch(batch: &HistoryBatch, now: i64) -> ControlResult<String> {
    if !canonical_uuid(&batch.batch_id) || batch.projects.is_empty() || batch.projects.len() > 20 {
        return Err(invalid("history batch"));
    }
    let mut projects = BTreeSet::new();
    let mut count = 0;
    for p in &batch.projects {
        if !external_key(&p.key)
            || p.key
                .bytes()
                .any(|b| !b.is_ascii_lowercase() && !b.is_ascii_digit() && b != b'-')
            || !projects.insert(&p.key)
            || !canonical_uuid(&p.owner_principal_id)
        {
            return Err(invalid("history project"));
        }
        bounded_nonempty(&p.name, 512, "history project name")?;
        if let Some(r) = p.repository_url.as_deref() {
            if r.len() > 2048 {
                return Err(invalid("repository_url"));
            }
            validate_repository_ref(r, "refs/heads/main")?
        }
        let mut tasks = BTreeSet::new();
        count += p.tasks.len();
        if count > 200 {
            return Err(invalid("history task count"));
        }
        for t in &p.tasks {
            if !external_key(&t.key) || !tasks.insert(&t.key) {
                return Err(invalid("history task key"));
            }
            bounded_nonempty(&t.title, 512, "historical title")?;
            bounded_nonempty(&t.source, 1024, "history source")?;
            if t.notes.len() > 4096
                || t.notes.contains('\0')
                || t.source.contains('\0')
                || t.title.contains('\0')
            {
                return Err(invalid("history text"));
            }
            let e = known_time(&t.evidence_at, now)?;
            if let Some(c) = t.completed_at.as_deref() {
                if t.external_status != ExternalStatus::Completed || known_time(c, now)? > e {
                    return Err(invalid("external completion time"));
                }
            }
            if t.source_url.as_deref().is_some_and(|s| !evidence_link(s))
                || t.ci_url.as_deref().is_some_and(|s| !evidence_link(s))
            {
                return Err(invalid("evidence URL"));
            }
            if t.commit_sha.as_deref().is_some_and(|s| {
                !matches!(s.len(), 40 | 64)
                    || !s
                        .bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            }) {
                return Err(invalid("commit_sha"));
            }
        }
    }
    let body = canonical(batch)?;
    if body.len() > 480 * 1024 {
        return Err(invalid("history batch too large"));
    }
    Ok(digest(body.as_bytes()))
}
impl ControlDomain {
    async fn history_admin(
        &self,
        tx: &mut dyn ControlTransaction,
        actor: &AuthContext,
    ) -> ControlResult<()> {
        authenticate(tx, actor).await?;
        let native = self.native_oauth.as_ref().ok_or_else(not_found)?;
        if actor.web_session_id.is_none() {
            return Err(error(
                ErrorCode::AuthenticationRequired,
                "Browser session required.",
            ));
        }
        if !actor.global_admin
            || tx
                .native_admin_current(&actor.principal_id, &native.profile().issuer)
                .await?
                != Some(true)
        {
            return Err(error(
                ErrorCode::Forbidden,
                "An authenticated native human administrator is required.",
            ));
        }
        Ok(())
    }
    async fn history_edit_access(
        &self,
        tx: &mut dyn ControlTransaction,
        actor: &AuthContext,
        p: &HistoricalProjectRow,
    ) -> ControlResult<()> {
        if let Some(id) = p.linked_project_id.as_deref() {
            authorize(tx, actor, id, &["OWNER"]).await?
        } else if p.owner_principal_id != actor.principal_id && p.created_by != actor.principal_id {
            return Err(not_found());
        }
        Ok(())
    }
    /// Exact original idempotency subject and digest are checked by the caller.
    /// A deliberate delegated project creation never grants the administrator
    /// permission to see project or historical facts. When the creator has never
    /// held any project membership, only acknowledge its own successful batch.
    async fn history_receipt_access(
        &self,
        tx: &mut dyn ControlTransaction,
        actor: &AuthContext,
        receipt: &Value,
    ) -> ControlResult<bool> {
        let batch = receipt["batch_id"].as_str().ok_or_else(internal)?;
        let mut limited = false;
        for p in receipt["projects"].as_array().ok_or_else(internal)? {
            let id = p["history_id"].as_str().ok_or_else(internal)?;
            let row = tx.history_project_id(id).await?.ok_or_else(not_found)?;
            match self.history_edit_access(tx, actor, &row).await {
                Ok(()) => {}
                Err(e) => {
                    if !matches!(e.code, ErrorCode::NotFound | ErrorCode::Forbidden)
                        || row.owner_principal_id == actor.principal_id
                        || row.created_by != actor.principal_id
                        || row.linked_batch_id.as_deref() != Some(batch)
                    {
                        return Err(e);
                    }
                    let Some(project) = row.linked_project_id.as_deref() else {
                        return Err(e);
                    };
                    if !tx
                        .history_delegated_creation_receipt(project, batch, &actor.principal_id)
                        .await?
                    {
                        return Err(e);
                    }
                    limited = true;
                }
            }
        }
        Ok(limited)
    }
    fn history_limited_receipt(batch: &str, digest: &str) -> Value {
        json!({"batch_id":batch,"kind":"HISTORICAL_IMPORTED","success":true,"receipt_limited":true,"request_digest":digest})
    }
    async fn history_plan(
        &self,
        tx: &mut dyn ControlTransaction,
        actor: &AuthContext,
        batch: &HistoryBatch,
    ) -> ControlResult<Vec<PlannedProject>> {
        let mut out = Vec::new();
        let mut linked = BTreeSet::new();
        for p in &batch.projects {
            if !tx.native_login_active(&p.owner_principal_id).await? {
                return Err(invalid("owner_principal_id"));
            }
            let previous = tx.history_project_key(&p.key).await?;
            if let Some(old) = previous.as_ref() {
                self.history_edit_access(tx, actor, old).await?;
                if old.name != p.name
                    || old.repository_url != p.repository_url
                    || old.owner_principal_id != p.owner_principal_id
                {
                    return Err(history_error());
                }
            }
            let trusted = p.repository_url.as_ref().is_some_and(|r| {
                self.git
                    .as_ref()
                    .is_some_and(|g| g.trusted_repositories().contains(r))
            });
            let mut existing_id = None;
            let mut existing_revision = None;
            let mut create = false;
            match &p.link {
                HistoryLink::Metadata => {
                    if previous
                        .as_ref()
                        .is_some_and(|v| v.linked_project_id.is_some())
                        || tx.history_project_slug(&p.key).await?.is_some()
                    {
                        return Err(history_error());
                    }
                }
                HistoryLink::Existing { project_id } => {
                    if !canonical_uuid(project_id) || !linked.insert(project_id.clone()) {
                        return Err(invalid("linked project"));
                    }
                    authorize(tx, actor, project_id, &["OWNER"]).await?;
                    let actual = tx.project(project_id).await?.ok_or_else(not_found)?;
                    if actual.slug != p.key
                        || Some(&actual.repository_url) != p.repository_url.as_ref()
                        || !tx
                            .roles(project_id, &p.owner_principal_id)
                            .await?
                            .contains(&"OWNER".into())
                    {
                        return Err(history_error());
                    }
                    if previous
                        .as_ref()
                        .and_then(|v| v.linked_project_id.as_deref())
                        .is_some_and(|id| id != project_id)
                        || tx
                            .history_project_link(project_id)
                            .await?
                            .is_some_and(|v| previous.as_ref().is_none_or(|old| v.id != old.id))
                    {
                        return Err(history_error());
                    }
                    existing_id = Some(actual.id);
                    existing_revision = Some(actual.revision);
                }
                HistoryLink::CreateTrusted { target_ref, policy } => {
                    if !trusted {
                        return Err(error(ErrorCode::Forbidden,"Only operator-registered repository may create an operational project."));
                    }
                    if previous
                        .as_ref()
                        .is_some_and(|v| v.linked_project_id.is_some())
                        || tx.history_project_slug(&p.key).await?.is_some()
                    {
                        return Err(history_error());
                    }
                    let input = history_registration(batch, p, target_ref, policy)?;
                    validate_project(&input)?;
                    validate_policy(&input.policy)?;
                    create = true;
                }
            }
            let mut existing_tasks = Vec::new();
            for task in &p.tasks {
                let old = if let Some(old) = previous.as_ref() {
                    tx.history_task_key(&old.id, &task.key).await?
                } else {
                    None
                };
                if let Some(row) = old.as_ref() {
                    if row.payload_json != canonical(task)? {
                        return Err(history_error());
                    }
                }
                existing_tasks.push(old.map(|r| r.id));
            }
            out.push(PlannedProject {
                old: previous,
                existing_project_id: existing_id,
                existing_revision,
                create_project: create,
                trusted_repository: trusted,
                existing_tasks,
            });
        }
        Ok(out)
    }
    pub async fn history_preview(
        &self,
        actor: &AuthContext,
        batch: HistoryBatch,
    ) -> ControlResult<Value> {
        let now = Utc::now().timestamp_millis();
        let hash = validate_batch(&batch, now)?;
        let mut tx = self.store.begin_write().await?;
        self.history_admin(&mut *tx, actor).await?;
        if let Some(receipt) = tx.history_batch(&batch.batch_id).await? {
            if receipt.actor_id != actor.principal_id || receipt.request_digest != hash {
                return Err(history_error());
            }
            let value: Value =
                serde_json::from_str(&receipt.result_json).map_err(|_| internal())?;
            let limited = self.history_receipt_access(&mut *tx, actor, &value).await?;
            tx.commit().await?;
            return Ok(
                json!({"alreadyImported":true,"receipt":if limited {Self::history_limited_receipt(&batch.batch_id,&hash)} else {value}}),
            );
        }
        let plan = self.history_plan(&mut *tx, actor, &batch).await?;
        let id = new_id();
        let expiry = now + 600_000;
        tx.history_add_preview(
            &HistoryPreviewRow {
                id: id.clone(),
                actor_id: actor.principal_id.clone(),
                batch_id: batch.batch_id.clone(),
                request_digest: hash.clone(),
                plan_digest: digest(canonical(&plan)?.as_bytes()),
                expires_at_ms: expiry,
                consumed_at_ms: None,
            },
            now,
        )
        .await?;
        let projects=batch.projects.iter().zip(plan.iter()).map(|(p,v)|json!({"key":p.key,"name":p.name,"owner_principal_id":p.owner_principal_id,"repository_url":p.repository_url,"history_exists":v.old.is_some(),"linked_project_id":v.existing_project_id,"create_project":v.create_project,"trusted_repository":v.trusted_repository,"new_tasks":v.existing_tasks.iter().filter(|t|t.is_none()).count(),"unchanged_tasks":v.existing_tasks.iter().filter(|t|t.is_some()).count(),"tasks":p.tasks.iter().zip(v.existing_tasks.iter()).map(|(t,old)|json!({"key":t.key,"disposition":if old.is_some(){"UNCHANGED"}else{"NEW"}})).collect::<Vec<_>>() })).collect::<Vec<_>>();
        tx.commit().await?;
        Ok(
            json!({"preview_id":id,"digest":hash,"expires_at_ms":expiry,"kind":"HISTORICAL_IMPORTED","projects":projects}),
        )
    }
    pub async fn history_commit(
        &self,
        actor: &AuthContext,
        input: HistoryCommit,
    ) -> ControlResult<Value> {
        let now = Utc::now().timestamp_millis();
        if !canonical_uuid(&input.preview_id) {
            return Err(invalid("preview_id"));
        }
        let batch = &input.batch;
        let hash = validate_batch(batch, now)?;
        let mut tx = self.store.begin_write().await?;
        self.history_admin(&mut *tx, actor).await?;
        if let Some(receipt) = tx.history_batch(&batch.batch_id).await? {
            if receipt.actor_id != actor.principal_id || receipt.request_digest != hash {
                return Err(history_error());
            }
            let result: Value =
                serde_json::from_str(&receipt.result_json).map_err(|_| internal())?;
            let limited = self
                .history_receipt_access(&mut *tx, actor, &result)
                .await?;
            tx.commit().await?;
            return Ok(if limited {
                Self::history_limited_receipt(&batch.batch_id, &hash)
            } else {
                result
            });
        }
        let preview = tx
            .history_preview(&input.preview_id)
            .await?
            .ok_or_else(history_error)?;
        if preview.actor_id != actor.principal_id
            || preview.batch_id != batch.batch_id
            || preview.request_digest != hash
            || preview.expires_at_ms <= now
            || preview.consumed_at_ms.is_some()
        {
            return Err(history_error());
        }
        let plan = self.history_plan(&mut *tx, actor, batch).await?;
        if digest(canonical(&plan)?.as_bytes()) != preview.plan_digest
            || !tx.history_consume_preview(&preview.id, now).await?
        {
            return Err(history_error());
        }
        let results: Vec<_> = batch
            .projects
            .iter()
            .zip(plan.iter())
            .map(|(p, v)| CommittedProject {
                history_id: v.old.as_ref().map(|r| r.id.clone()).unwrap_or_else(new_id),
                linked_project_id: if v.create_project {
                    Some(new_id())
                } else {
                    v.existing_project_id.clone()
                },
                key: p.key.clone(),
                task_ids: v
                    .existing_tasks
                    .iter()
                    .map(|r| r.clone().unwrap_or_else(new_id))
                    .collect(),
            })
            .collect();
        let added = plan
            .iter()
            .map(|v| v.existing_tasks.iter().filter(|r| r.is_none()).count())
            .sum::<usize>();
        let receipt = json!({"batch_id":batch.batch_id,"kind":"HISTORICAL_IMPORTED","new_tasks":added,"imported_by":actor.principal_id,"imported_at_ms":now,"projects":results});
        tx.history_add_batch(&HistoryBatchRow {
            id: batch.batch_id.clone(),
            actor_id: actor.principal_id.clone(),
            request_digest: hash.clone(),
            result_json: canonical(&receipt)?,
            created_at_ms: now,
        })
        .await?;
        for ((p, v), r) in batch.projects.iter().zip(plan.iter()).zip(results.iter()) {
            if let HistoryLink::CreateTrusted { target_ref, policy } = &p.link {
                let register = history_registration(batch, p, target_ref, policy)?;
                let id = r.linked_project_id.clone().ok_or_else(internal)?;
                register_project_rows(&mut *tx, actor, &register, id.clone(), now).await?;
                tx.insert_event(&EventRow {
                    project_id: Some(id.clone()),
                    aggregate_type: "PROJECT".into(),
                    aggregate_id: id,
                    event_type: "PROJECT_REGISTERED".into(),
                    actor_id: actor.principal_id.clone(),
                    request_id: actor.request_id.clone(),
                    payload: json!({"policy_version":"1","history_import_batch":batch.batch_id}),
                    occurred_at_ms: now,
                })
                .await?;
            }
            if let Some(old) = v.old.as_ref() {
                if old.linked_project_id.is_none() {
                    if let Some(id) = r.linked_project_id.as_deref() {
                        if !tx
                            .history_attach_project(&old.id, id, &batch.batch_id)
                            .await?
                        {
                            return Err(history_error());
                        }
                    }
                }
            } else {
                tx.history_add_project(&HistoricalProjectRow {
                    id: r.history_id.clone(),
                    key: p.key.clone(),
                    name: p.name.clone(),
                    repository_url: p.repository_url.clone(),
                    owner_principal_id: p.owner_principal_id.clone(),
                    linked_project_id: r.linked_project_id.clone(),
                    linked_batch_id: r.linked_project_id.as_ref().map(|_| batch.batch_id.clone()),
                    created_by: actor.principal_id.clone(),
                    batch_id: batch.batch_id.clone(),
                    imported_at_ms: now,
                })
                .await?;
            }
            for ((t, old), id) in p
                .tasks
                .iter()
                .zip(v.existing_tasks.iter())
                .zip(r.task_ids.iter())
            {
                if old.is_none() {
                    tx.history_add_task(&HistoricalTaskRow {
                        id: id.clone(),
                        history_project_id: r.history_id.clone(),
                        key: t.key.clone(),
                        external_status: t.external_status.as_str().into(),
                        payload_json: canonical(t)?,
                        batch_id: batch.batch_id.clone(),
                        imported_by: actor.principal_id.clone(),
                        imported_at_ms: now,
                        revision: 1,
                        archived_at_ms: None,
                    })
                    .await?;
                }
            }
        }
        let limited = self
            .history_receipt_access(&mut *tx, actor, &receipt)
            .await?;
        tx.commit().await?;
        Ok(if limited {
            Self::history_limited_receipt(&batch.batch_id, &hash)
        } else {
            receipt
        })
    }
    pub async fn history_archive(
        &self,
        actor: &AuthContext,
        input: HistoryArchive,
    ) -> ControlResult<Value> {
        if !canonical_uuid(&input.operation_id) || !canonical_uuid(&input.task_id) {
            return Err(invalid("history archive"));
        }
        bounded_nonempty(&input.reason, 512, "archive reason")?;
        let expected = positive_integer(&input.expected_revision, "expected_revision")?;
        let hash = digest(canonical(&input)?.as_bytes());
        let mut tx = self.store.begin_write().await?;
        self.history_admin(&mut *tx, actor).await?;
        let task = tx
            .history_task_id(&input.task_id)
            .await?
            .ok_or_else(not_found)?;
        let project = tx
            .history_project_id(&task.history_project_id)
            .await?
            .ok_or_else(not_found)?;
        self.history_edit_access(&mut *tx, actor, &project).await?;
        if let Some(e) = tx.history_archive_event(&input.operation_id).await? {
            if e.actor_id != actor.principal_id || e.request_digest != hash {
                return Err(history_error());
            }
            tx.commit().await?;
            return Ok(
                json!({"id":e.task_id,"revision":e.revision.to_string(),"archived":e.archived}),
            );
        }
        if task.revision != expected || task.archived_at_ms.is_some() == input.archived {
            return Err(history_error());
        }
        let rev = expected.checked_add(1).ok_or_else(internal)?;
        let row = HistoryArchiveRow {
            operation_id: input.operation_id,
            task_id: task.id,
            actor_id: actor.principal_id.clone(),
            request_digest: hash,
            reason: input.reason,
            archived: input.archived,
            revision: rev,
            created_at_ms: Utc::now().timestamp_millis(),
        };
        if !tx.history_archive_task(&row, expected).await? {
            return Err(history_error());
        }
        tx.commit().await?;
        Ok(json!({"id":row.task_id,"revision":rev.to_string(),"archived":row.archived}))
    }
    pub(super) async fn observe_history(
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
        authenticate(&mut *tx, actor).await?;
        let native = self.native_oauth.as_ref().ok_or_else(not_found)?;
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
fn history_registration(
    batch: &HistoryBatch,
    p: &HistoricalProjectInput,
    target_ref: &str,
    policy: &Policy,
) -> ControlResult<ProjectRegister> {
    Ok(ProjectRegister {
        idempotency_key: batch.batch_id.clone(),
        slug: p.key.clone(),
        name: p.name.clone(),
        repository_url: p
            .repository_url
            .clone()
            .ok_or_else(|| invalid("repository_url"))?,
        target_ref: target_ref.into(),
        owner_principal_id: p.owner_principal_id.clone(),
        policy: policy.clone(),
    })
}
