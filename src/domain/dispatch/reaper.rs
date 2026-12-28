use super::*;
impl DispatchDomain {
    /// Trusted internal schedule: bounded lease expiry sweep. No external resource is released.
    /// Competing processes serialize and re-read expired rows under the write transaction.
    pub async fn reap_expired(&self) -> ControlResult<(usize, usize)> {
        let now = Utc::now().timestamp_millis();
        let after = self
            .reaper_position
            .lock()
            .map_err(|_| internal())?
            .clone()
            .unwrap_or(PagePosition {
                time: i64::MIN,
                id: String::new(),
            });
        let mut read = self.store.begin_read().await?;
        let pending = read.expired_executions(now, &after, 128).await?;
        read.commit().await?;
        *self.reaper_position.lock().map_err(|_| internal())? = if pending.len() == 128 {
            pending.last().map(|r| PagePosition {
                time: r.lease_expires_at_ms,
                id: r.id.clone(),
            })
        } else {
            None
        };
        let mut expired = 0;
        let mut deferred = 0;
        for observed in pending {
            // Per-row transaction isolates malformed facts; later rows and pages keep being checked.
            // Any inconsistency rolls back and retains its resources, never grants a replacement.
            let result: ControlResult<bool> = async {
                let actor = AuthContext {
                    principal_id: LEASE_REAPER_PRINCIPAL.into(),
                    global_admin: false,
                    request_id: new_id(),
                    web_session_id: None,
                };
                let mut tx = self.store.begin_write().await?;
                if !tx
                    .principal(LEASE_REAPER_PRINCIPAL)
                    .await?
                    .is_some_and(|p| p.enabled && p.kind == "SYSTEM")
                {
                    return Err(internal());
                }
                let context = WriteContext::new(
                    &actor,
                    None,
                    "internal_lease_reaper",
                    "internal-reaper",
                    &json!({}),
                )?;
                let Some(ex) = tx.execution_row(&observed.project_id, &observed.id).await? else {
                    return Err(internal());
                };
                if matches!(ex.state.as_str(), "LEASED" | "RUNNING")
                    && ex.lease_expires_at_ms <= context.now
                {
                    expire_live_execution(&mut tx, &context, &ex).await?;
                    tx.commit().await?;
                    Ok(true)
                } else {
                    tx.commit().await?;
                    Ok(false)
                }
            }
            .await;
            match result {
                Ok(true) => expired += 1,
                Ok(false) => {}
                Err(_) => deferred += 1,
            }
        }
        if let Some(git) = &self.git {
            let mut read = self.store.begin_read().await?;
            let rows = read
                .workspace_retirements(Utc::now().timestamp_millis())
                .await?;
            read.commit().await?;
            for (proj, id) in rows {
                // Global lock order: persisted write authority -> repository mutex ->
                // cross-process directory lock. Never acquire SQLite while a Git
                // lock is held. Revalidate stale scan rows under the write txn;
                // another process cannot prepare or reclassify this worktree.
                let mut t = self.store.begin_write().await?;
                let Some((url, work_ref, attempts)) = t
                    .workspace_retirement(&proj, &id, Utc::now().timestamp_millis())
                    .await?
                else {
                    t.commit().await?;
                    continue;
                };
                let result = git.retire_workspace(&proj, &url, &work_ref).await;
                match result {
                    Ok(()) => t.workspace_phase(&proj, &id, "RETIRED", None).await?,
                    Err(e) if e.retryable => {
                        // Backoff starts at the actual failed attempt, not the
                        // potentially old timestamp of the initial expiry sweep.
                        t.workspace_cleanup_defer(
                            &proj,
                            &id,
                            attempts,
                            Utc::now().timestamp_millis(),
                        )
                        .await?
                    }
                    Err(_) => t.workspace_phase(&proj, &id, "RETAINED", None).await?,
                }
                t.commit().await?;
            }
        }
        Ok((expired, deferred))
    }
}
