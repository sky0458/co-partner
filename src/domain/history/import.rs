use super::*;
impl HistoryDomain {
    async fn history_plan(
        &self,
        tx: &mut SqliteTransaction,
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
        self.history_admin(&mut tx, actor).await?;
        if let Some(receipt) = tx.history_batch(&batch.batch_id).await? {
            if receipt.actor_id != actor.principal_id || receipt.request_digest != hash {
                return Err(history_error());
            }
            let value: Value =
                serde_json::from_str(&receipt.result_json).map_err(|_| internal())?;
            let limited = self.history_receipt_access(&mut tx, actor, &value).await?;
            tx.commit().await?;
            return Ok(
                json!({"alreadyImported":true,"receipt":if limited {Self::history_limited_receipt(&batch.batch_id,&hash)} else {value}}),
            );
        }
        let plan = self.history_plan(&mut tx, actor, &batch).await?;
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
        self.history_admin(&mut tx, actor).await?;
        if let Some(receipt) = tx.history_batch(&batch.batch_id).await? {
            if receipt.actor_id != actor.principal_id || receipt.request_digest != hash {
                return Err(history_error());
            }
            let result: Value =
                serde_json::from_str(&receipt.result_json).map_err(|_| internal())?;
            let limited = self.history_receipt_access(&mut tx, actor, &result).await?;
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
        let plan = self.history_plan(&mut tx, actor, batch).await?;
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
                register_project_rows(&mut tx, actor, &register, id.clone(), now).await?;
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
            .history_receipt_access(&mut tx, actor, &receipt)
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
        self.history_admin(&mut tx, actor).await?;
        let task = tx
            .history_task_id(&input.task_id)
            .await?
            .ok_or_else(not_found)?;
        let project = tx
            .history_project_id(&task.history_project_id)
            .await?
            .ok_or_else(not_found)?;
        self.history_edit_access(&mut tx, actor, &project).await?;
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
}
