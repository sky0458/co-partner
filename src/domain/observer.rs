use super::*;

/// Observer invariants and atomic persistence decisions.
#[derive(Clone)]
pub struct ObserverDomain {
    pub(super) store: Arc<dyn ControlStore>,
    pub(super) identity: Option<Arc<crate::repository::LocalIdentityStore>>,
    pub(super) git: Option<Arc<dyn TrustedGit>>,
}
impl ObserverDomain {
    pub async fn wait_observation(&self, seen: u64) -> u64 {
        self.store.wait_observation(seen).await
    }
    pub async fn observation_stamp(&self, actor: &AuthContext) -> ControlResult<(i64, i64)> {
        let mut tx = self.store.begin_read().await?;
        authenticate(&mut tx, actor).await?;
        tx.observation_stamp(&actor.principal_id).await
    }
    pub async fn observe(
        &self,
        actor: &AuthContext,
        q: &crate::contracts::observer::Observation,
    ) -> ControlResult<crate::contracts::observer::ObservationPage> {
        use crate::contracts::observer::Topic;
        let valid_limit = if q.board {
            q.topic == Topic::Tasks
                && q.stage.is_none()
                && q.page == 0
                && (1..=50).contains(&q.limit)
        } else {
            (1..=100).contains(&q.limit)
        };
        if !valid_limit
            || q.page > 100_000
            || q.priority.is_some_and(|v| v > 100)
            || q.priority_band
                .as_deref()
                .is_some_and(|b| !matches!(b, "HIGH" | "MEDIUM" | "LOW"))
            || q.stage.as_deref().is_some_and(|s| {
                q.topic != Topic::Tasks
                    || !matches!(
                        s,
                        "TODO" | "DEVELOP" | "VALIDATE" | "REVIEW" | "DELIVER" | "DONE"
                    )
            })
            || (q.include_archived && q.topic != Topic::Tasks)
            || q.keyword.as_ref().is_some_and(|v| v.len() > 200)
            || q.agent.as_ref().is_some_and(|v| !canonical_uuid(v))
            || q.status.as_deref().is_some_and(|s| {
                if q.topic == Topic::Executors {
                    s != "ENABLED_EXECUTOR"
                } else {
                    !matches!(
                        s,
                        "DRAFT"
                            | "READY"
                            | "ACTIVE"
                            | "PAUSED"
                            | "CANCELLING"
                            | "CANCELLED"
                            | "DONE"
                            | "EXTERNAL_COMPLETED"
                            | "SUPERSEDED"
                            | "ATTENTION"
                    )
                }
            })
        {
            return Err(invalid("query"));
        }
        if matches!(q.topic, Topic::Detail | Topic::Body)
            && (q.project.is_none() || !q.requirement.as_deref().is_some_and(canonical_uuid))
        {
            return Err(invalid("requirement"));
        }
        if q.topic == Topic::Body {
            let version = q.version.as_deref().ok_or_else(|| invalid("version"))?;
            positive_integer(version, "version")?;
        } else if q.version.is_some() {
            return Err(invalid("version"));
        }
        if matches!(
            q.topic,
            Topic::WebSessions
                | Topic::ManageClients
                | Topic::ManageKeys
                | Topic::ManageClientInvitations
        ) {
            if q.project.is_some() || q.requirement.is_some() {
                return Err(invalid("management_query"));
            }
            let p = self.identity.as_ref().ok_or_else(not_found)?;
            let sid = actor.web_session_id.as_deref().ok_or_else(|| {
                error(
                    ErrorCode::AuthenticationRequired,
                    "Browser session required.",
                )
            })?;
            let result = if q.topic == Topic::WebSessions {
                p.web_sessions(sid, &actor.principal_id, actor.global_admin, q)
                    .await
            } else {
                p.management_read(sid, &actor.principal_id, actor.global_admin, q)
                    .await
            };
            return result.map_err(|_| {
                error(
                    ErrorCode::Forbidden,
                    "Management observation requires the authorized human scope.",
                )
            });
        }
        let mut tx = self.store.begin_read().await?;
        if matches!(
            q.topic,
            Topic::ManageProject | Topic::ManageMembers | Topic::ManageRequirement
        ) {
            let project = q.project.as_deref().ok_or_else(|| invalid("project"))?;
            if q.topic == Topic::ManageRequirement
                && (!q.requirement.as_deref().is_some_and(canonical_uuid) || q.limit != 1)
            {
                return Err(invalid("requirement"));
            }
            if q.topic != Topic::ManageRequirement && q.requirement.is_some() {
                return Err(invalid("requirement"));
            }
            authorize(
                &mut tx,
                actor,
                project,
                if matches!(q.topic, Topic::ManageProject | Topic::ManageMembers) {
                    &["OWNER"]
                } else {
                    &["OWNER", "EDITOR"]
                },
            )
            .await?;
            if !tx
                .principal(&actor.principal_id)
                .await?
                .is_some_and(|p| p.kind == "HUMAN")
            {
                return Err(error(ErrorCode::Forbidden, "Human management required."));
            }
            let mut page = tx
                .observe(
                    &actor.principal_id,
                    actor.global_admin,
                    q,
                    Utc::now().timestamp_millis(),
                )
                .await?;
            let project_row = if matches!(q.topic, Topic::ManageProject | Topic::ManageRequirement)
            {
                Some(tx.project(project).await?.ok_or_else(not_found)?)
            } else {
                None
            };
            tx.commit().await?;
            if let Some(p) = project_row {
                let urls = self.git.as_ref().map_or_else(Vec::new, |g| {
                    g.trusted_repositories()
                        .into_iter()
                        .filter(|r| {
                            g.allows_binding(project, r)
                                && validate_repository_ref(r, "refs/heads/main").is_ok()
                        })
                        .collect::<Vec<_>>()
                });
                let head = self.trusted_head(&p.repository_url, &p.target_ref).await;
                if q.topic == Topic::ManageProject {
                    for row in &mut page.rows {
                        row["boundRepositories"] = json!(urls);
                        row["trustedHead"] = json!(head);
                    }
                } else {
                    page.meta["boundRepositories"] = json!(urls);
                    page.meta["defaultRepository"] = json!(p.repository_url);
                    page.meta["defaultBaseRef"] = json!(p.target_ref);
                    page.meta["trustedHead"] = json!(head);
                }
            }
            return Ok(page);
        }
        if let Some(project) = &q.project {
            authorize(&mut tx, actor, project, &[]).await?;
        } else {
            authenticate(&mut tx, actor).await?;
        }
        let mut page = tx
            .observe(
                &actor.principal_id,
                actor.global_admin,
                q,
                Utc::now().timestamp_millis(),
            )
            .await?;
        if q.topic == Topic::Detail {
            let project = q.project.as_deref().ok_or_else(internal)?;
            let id = q.requirement.as_deref().ok_or_else(internal)?;
            let requirement = tx.requirement(project, id).await?.ok_or_else(not_found)?;
            let head_run = tx
                .latest_run(project, id, Some(requirement.head_version))
                .await?;
            let closure = tx
                .external_closure(project, id, requirement.head_version)
                .await?;
            let status = if let Some(c) = closure.as_ref() {
                derived(&c.disposition, false)?
            } else if let Some(run) = head_run.as_ref() {
                derived(&run.state, run.has_execution)?
            } else {
                RequirementStatus::Draft
            };
            let owner = tx
                .roles(project, &actor.principal_id)
                .await?
                .iter()
                .any(|r| r == "OWNER")
                && tx
                    .principal(&actor.principal_id)
                    .await?
                    .is_some_and(|p| p.kind == "HUMAN");
            let eligible = owner
                && external_closure_target(
                    &mut tx,
                    &requirement,
                    head_run.as_ref(),
                    closure.is_some(),
                )
                .await?
                .is_some();
            page.meta["currentHeadStatus"] = json!(enum_text(status)?);
            page.meta["currentRunRevision"] =
                json!(head_run.as_ref().map(|r| r.revision.to_string()));
            page.meta["externalClosureEligible"] = json!(eligible);
        }
        let project_for_head = if matches!(q.topic, Topic::Detail | Topic::Projects) {
            if let Some(project) = q.project.as_deref() {
                tx.project(project).await?
            } else {
                None
            }
        } else {
            None
        };
        tx.commit().await?;
        if q.topic == Topic::Projects && actor.global_admin {
            page.meta["trustedRepositories"] =
                json!(self.git.as_ref().map_or_else(Vec::new, |g| {
                    g.trusted_repositories()
                        .into_iter()
                        .filter(|r| validate_repository_ref(r, "refs/heads/main").is_ok())
                        .collect::<Vec<_>>()
                }));
        }
        if let Some(p) = project_for_head {
            let head = self.trusted_head(&p.repository_url, &p.target_ref).await;
            if q.topic == Topic::Detail {
                page.meta["trustedHead"] = json!(head);
            } else if q.topic == Topic::Projects {
                for row in &mut page.rows {
                    row["trustedHead"] = json!(head);
                }
            }
        }
        // Key warnings are account-wide, not project data. They follow all project entries
        // in the logical inbox; count all eligible rows, fetch only this page's remainder.
        if q.topic == Topic::Inbox && q.project.is_none() && actor.global_admin {
            if let (Some(id_store), Some(sid)) =
                (self.identity.as_ref(), actor.web_session_id.as_deref())
            {
                let entries = page.meta["total"].as_u64().ok_or_else(internal)?;
                let offset = (u64::from(q.limit) * u64::from(q.page)).saturating_sub(entries);
                let room = q.limit.saturating_sub(page.rows.len() as u32);
                let (keys, total) = id_store
                    .expiring_keys_page(sid, &actor.principal_id, room, offset)
                    .await
                    .map_err(|_| error(ErrorCode::Forbidden, "Inbox authorization unavailable."))?;
                page.rows.extend(keys);
                page.meta["total"] = json!(entries + total);
                if total > 0 {
                    page.meta["counts"]["expiringKey"] = json!(total);
                }
            }
        }
        Ok(page)
    }
    pub(super) async fn trusted_head(
        &self,
        repository: &str,
        target_ref: &str,
    ) -> Option<crate::manager::TrustedHead> {
        let g = self.git.as_ref()?;
        g.head_commit(repository, target_ref).await.ok()
    }
}
