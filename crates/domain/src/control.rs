//! Durable project and requirement invariants. No SQLx, HTTP, MCP or external I/O.

use chrono::{DateTime, SecondsFormat, Utc};
use co_partner_contracts::v1::{records::*, *};
use co_partner_infrastructure::{ControlStore, ControlTransaction, SummaryFacts, TrustedGit};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
use uuid::Uuid;

const REGISTER: &str = "co_partner_project_register";
const CREATE: &str = "co_partner_requirement_create";
const UPDATE: &str = "co_partner_requirement_update";

/// Owns project/requirement invariants and atomic persistence decisions.
#[derive(Clone)]
pub struct ControlDomain {
    store: Arc<dyn ControlStore>,
    git: Option<Arc<dyn TrustedGit>>,
}
impl ControlDomain {
    /// Construct the domain independently of the concrete database implementation.
    pub fn new(store: Arc<dyn ControlStore>) -> Self {
        Self { store, git: None }
    }

    pub fn with_trusted_git(mut self, git: Arc<dyn TrustedGit>) -> Self {
        self.git = Some(git);
        self
    }

    /// Trusted local deployment bootstrap, never registered as an MCP tool.
    pub async fn provision_local_human(&self, human: LocalHuman) -> ControlResult<()> {
        if !canonical_uuid(&human.id) {
            return Err(invalid("principal_id"));
        }
        bounded_nonempty(&human.issuer, 1024, "issuer")?;
        bounded_nonempty(&human.subject, 1024, "subject")?;
        bounded_nonempty(&human.display_name, 1024, "display_name")?;
        self.store
            .provision_human(
                &human.id,
                &human.issuer,
                &human.subject,
                &human.display_name,
            )
            .await
    }

    /// Trusted local operator provisions an executor identity; no tool can self-provision.
    pub async fn provision_local_executor(&self, executor: LocalExecutor) -> ControlResult<()> {
        if !canonical_uuid(&executor.id) {
            return Err(invalid("principal_id"));
        }
        bounded_nonempty(&executor.issuer, 1024, "issuer")?;
        bounded_nonempty(&executor.subject, 1024, "subject")?;
        bounded_nonempty(&executor.display_name, 1024, "display_name")?;
        self.store
            .provision_executor(
                &executor.id,
                &executor.issuer,
                &executor.subject,
                &executor.display_name,
            )
            .await
    }

    /// Register or revise a preprovisioned executor. Global admin cannot grant themselves project roles.
    pub async fn executor_register(
        &self,
        actor: &AuthContext,
        input: ExecutorRegister,
    ) -> ControlResult<ApiSuccess<PrincipalProfile>> {
        let mut tx = self.store.begin_write().await?;
        authenticate(&mut *tx, actor).await?;
        if !actor.global_admin
            || !tx
                .principal(&actor.principal_id)
                .await?
                .is_some_and(|p| p.kind == "HUMAN")
        {
            return Err(error(
                ErrorCode::Forbidden,
                "Global executor registration requires a human administrator.",
            ));
        }
        key(&input.idempotency_key)?;
        let context = WriteContext::new(
            actor,
            None,
            "co_partner_executor_register",
            &input.idempotency_key,
            &input,
        )?;
        if let Some(result) = context.replay(&mut *tx).await? {
            tx.commit().await?;
            return Ok(result);
        }
        let principal = tx
            .principal(&input.principal_id)
            .await?
            .filter(|p| p.enabled && p.kind == "EXECUTOR")
            .ok_or_else(|| invalid("principal_id"))?;
        bounded_nonempty(&input.engine, 256, "engine")?;
        if let Some(label) = &input.model_label {
            bounded_nonempty(label, 256, "model_label")?;
        }
        bounded_nonempty(&input.reason, 4096, "reason")?;
        if input.capabilities.len() > 100 {
            return Err(limit("capabilities"));
        }
        distinct_labels(&input.capabilities, "capabilities")?;
        let before = tx.executor_profile(&input.principal_id).await?;
        let expected = input
            .expected_revision
            .as_deref()
            .map(|r| positive_integer(r, "expected_revision"))
            .transpose()?;
        let revision = match (&before, expected) {
            (None, None) => 1,
            (None, Some(_)) => return Err(not_found()),
            (Some(prior), Some(r)) if prior.revision == r => {
                r.checked_add(1).ok_or_else(internal)?
            }
            (Some(prior), _) => return Err(conflict(prior.revision)),
        };
        let mut capabilities = input.capabilities.clone();
        capabilities.sort();
        let row = ExecutorProfileRow {
            principal_id: principal.id.clone(),
            engine: input.engine,
            model_label: input.model_label,
            capabilities_json: canonical(&capabilities)?,
            enabled: input.enabled,
            revision,
            updated_at_ms: context.now,
        };
        if let Some(prior) = before {
            // Security-profile changes revoke all potentially affected live attempts,
            // conservatively retaining resource reservations until independent reconciliation.
            if !row.enabled
                || prior.engine != row.engine
                || prior.capabilities_json != row.capabilities_json
            {
                let executions = tx.live_executions(Some(&principal.id), None).await?;
                revoke_executions(&mut *tx, &context, executions).await?;
            }
            if !tx.replace_executor_profile(&row, prior.revision).await? {
                return Err(conflict(prior.revision));
            }
        } else {
            tx.insert_executor_profile(&row).await?;
        }
        let result = PrincipalProfile {
            principal_id: principal.id.clone(),
            kind: principal.kind,
            display_name: principal.display_name,
            engine: Some(row.engine),
            model_label: row.model_label,
            capabilities,
            enabled: row.enabled,
            revision: row.revision.to_string(),
        };
        let mut event=context.event("","PRINCIPAL",&principal.id,"EXECUTOR_PROFILE_CHANGED",json!({"enabled":row.enabled,"revision":row.revision.to_string(),"reason":audit_reason(&input.reason)}));
        event.project_id = None;
        let response = context.finish(&mut *tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }

    /// Replace one project's member roles; safely revoke affected in-flight authorization.
    pub async fn project_member_set(
        &self,
        actor: &AuthContext,
        input: ProjectMemberSet,
    ) -> ControlResult<ApiSuccess<MembershipResult>> {
        let mut tx = self.store.begin_write().await?;
        authorize(&mut *tx, actor, &input.project_id, &["OWNER"]).await?;
        key(&input.idempotency_key)?;
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_project_member_set",
            &input.idempotency_key,
            &input,
        )?;
        if let Some(result) = context.replay(&mut *tx).await? {
            tx.commit().await?;
            return Ok(result);
        }
        bounded_nonempty(&input.reason, 4096, "reason")?;
        let expected = positive_integer(&input.expected_revision, "expected_revision")?;
        let mut project = tx.project(&input.project_id).await?.ok_or_else(not_found)?;
        if project.revision != expected {
            return Err(conflict(project.revision));
        }
        let principal = tx
            .principal(&input.principal_id)
            .await?
            .filter(|p| p.enabled || !input.enabled)
            .ok_or_else(|| invalid("principal_id"))?;
        let requested: BTreeSet<String> = input
            .roles
            .iter()
            .map(|r| role_name(*r).to_owned())
            .collect();
        if requested.len() != input.roles.len() || input.enabled && requested.is_empty() {
            return Err(invalid("roles"));
        }
        if input.enabled && requested.contains("OWNER") && principal.kind != "HUMAN" {
            return Err(invalid("roles"));
        }
        let old: BTreeSet<String> = tx
            .roles(&project.id, &principal.id)
            .await?
            .into_iter()
            .collect();
        let new = if input.enabled {
            requested
        } else {
            BTreeSet::new()
        };
        if principal.enabled
            && old.contains("OWNER")
            && !new.contains("OWNER")
            && tx.count_enabled_owners(&project.id).await? <= 1
        {
            return Err(error(
                ErrorCode::InvalidTransition,
                "The last enabled OWNER cannot be removed.",
            ));
        }
        let removed: Vec<_> = old.difference(&new).cloned().collect();
        let added: Vec<_> = new.difference(&old).cloned().collect();
        let live = tx
            .live_executions(Some(&principal.id), Some(&project.id))
            .await?;
        let affected = live
            .into_iter()
            .filter(|e| match e.phase.as_str() {
                "DEVELOP" => !new.contains("DEVELOPER"),
                "VALIDATE" => !new.contains("VALIDATOR"),
                "REVIEW" => !new.contains("REVIEWER"),
                _ => true,
            })
            .collect();
        revoke_executions(&mut *tx, &context, affected).await?;
        tx.set_member_roles(&project.id, &principal.id, &removed, &added, context.now)
            .await?;
        project.revision = project.revision.checked_add(1).ok_or_else(internal)?;
        project.updated_at_ms = context.now;
        if !tx.replace_project_state(&project, expected).await? {
            return Err(conflict(expected));
        }
        let result = MembershipResult {
            project: project_dto(&project)?,
            membership: Membership {
                principal_id: principal.id.clone(),
                roles: new
                    .iter()
                    .map(|r| role_dto(r))
                    .collect::<ControlResult<_>>()?,
                enabled: input.enabled,
            },
        };
        let event=context.event(&project.id,"PROJECT",&project.id,"PROJECT_MEMBERSHIP_CHANGED",json!({"principal_id":principal.id,"roles":new,"enabled":input.enabled,"reason":audit_reason(&input.reason)}));
        let response = context.finish(&mut *tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }

    /// Verify a locally supplied, already-provisioned principal before accepting protocol traffic.
    pub async fn check_local_identity(&self, actor: &AuthContext) -> ControlResult<()> {
        let mut tx = self.store.begin_read().await?;
        authenticate(&mut *tx, actor).await?;
        if actor.global_admin
            && !tx
                .principal(&actor.principal_id)
                .await?
                .is_some_and(|p| p.kind == "HUMAN")
        {
            return Err(error(
                ErrorCode::Forbidden,
                "Global administrator profile requires a human principal.",
            ));
        }
        tx.commit().await
    }

    /// Register a new project, policy v1 and its owner atomically.
    pub async fn project_register(
        &self,
        actor: &AuthContext,
        input: ProjectRegister,
    ) -> ControlResult<ApiSuccess<ProjectResult>> {
        let mut tx = self.store.begin_write().await?;
        authenticate(&mut *tx, actor).await?;
        if !actor.global_admin
            || !tx
                .principal(&actor.principal_id)
                .await?
                .is_some_and(|p| p.kind == "HUMAN")
        {
            return Err(error(
                ErrorCode::Forbidden,
                "Global project registration requires a human administrator.",
            ));
        }
        key(&input.idempotency_key)?;
        let context = WriteContext::new(actor, None, REGISTER, &input.idempotency_key, &input)?;
        if let Some(result) = context.replay(&mut *tx).await? {
            tx.commit().await?;
            return Ok(result);
        }
        let owner = tx
            .principal(&input.owner_principal_id)
            .await?
            .filter(|p| p.enabled && p.kind == "HUMAN")
            .ok_or_else(|| {
                error(
                    ErrorCode::InvalidArgument,
                    "The project owner must be an enabled preprovisioned human.",
                )
            })?;
        if !canonical_uuid(&owner.id) {
            return Err(invalid("owner_principal_id"));
        }
        validate_project(&input)?;
        validate_policy(&input.policy)?;
        let policy_json = canonical(&input.policy)?;
        let row = ProjectRow {
            id: new_id(),
            slug: input.slug,
            name: input.name,
            repository_url: input.repository_url,
            target_ref: input.target_ref,
            enabled: true,
            policy_version: 1,
            revision: 1,
            created_at_ms: context.now,
            updated_at_ms: context.now,
        };
        let policy_row = PolicyRow {
            project_id: row.id.clone(),
            version: 1,
            digest: digest(policy_json.as_bytes()),
            policy_json,
            created_by: actor.principal_id.clone(),
            created_at_ms: context.now,
        };
        let result = ProjectResult {
            project: project_dto(&row)?,
            policy: policy_dto(&policy_row)?,
        };
        tx.insert_project(&row).await?;
        tx.insert_policy(&policy_row).await?;
        tx.insert_owner(&row.id, &owner.id, context.now).await?;
        let event = context.event(
            &row.id,
            "PROJECT",
            &row.id,
            "PROJECT_REGISTERED",
            json!({"policy_version":"1"}),
        );
        let response = context.finish(&mut *tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }

    /// Return a project only to its presently authorized members, even for a global administrator.
    pub async fn project_get(
        &self,
        actor: &AuthContext,
        project: &str,
    ) -> ControlResult<ProjectDetails> {
        let mut tx = self.store.begin_read().await?;
        authorize(&mut *tx, actor, project, &[]).await?;
        let row = tx.project(project).await?.ok_or_else(not_found)?;
        let policy = tx
            .policy(project, row.policy_version)
            .await?
            .ok_or_else(internal)?;
        let facts = tx.summary(project).await?;
        let result = ProjectDetails {
            project: project_dto(&row)?,
            policy: policy_dto(&policy)?,
            status_summary: summary_dto(facts)?,
        };
        tx.commit().await?;
        Ok(result)
    }

    /// Append an immutable policy version, without modifying frozen run snapshots.
    pub async fn project_policy_update(
        &self,
        actor: &AuthContext,
        input: ProjectPolicyUpdate,
    ) -> ControlResult<ApiSuccess<ProjectResult>> {
        let mut tx = self.store.begin_write().await?;
        authorize(&mut *tx, actor, &input.project_id, &["OWNER"]).await?;
        key(&input.idempotency_key)?;
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_project_policy_update",
            &input.idempotency_key,
            &input,
        )?;
        if let Some(result) = context.replay(&mut *tx).await? {
            tx.commit().await?;
            return Ok(result);
        }
        bounded_nonempty(&input.reason, 4096, "reason")?;
        let expected = positive_integer(&input.expected_revision, "expected_revision")?;
        let mut row = tx.project(&input.project_id).await?.ok_or_else(not_found)?;
        if row.revision != expected {
            return Err(conflict(row.revision));
        }
        validate_policy(&input.policy)?;
        let previous = tx
            .policy(&row.id, row.policy_version)
            .await?
            .ok_or_else(internal)?;
        let old = policy_dto(&previous)?.policy;
        // A frozen quality policy is immutable, but removal of currently allowed security
        // scope cannot remain effective on a live attempt. Conservatively revoke when
        // an engine/capability/path rule is removed or the required resource set changes.
        if old
            .allowed_engines
            .iter()
            .any(|v| !input.policy.allowed_engines.contains(v))
            || old
                .allowed_capabilities
                .iter()
                .any(|v| !input.policy.allowed_capabilities.contains(v))
            || old
                .allowed_paths
                .iter()
                .any(|v| !input.policy.allowed_paths.contains(v))
            || old.resource_policy != input.policy.resource_policy
        {
            let live = tx.live_executions(None, Some(&row.id)).await?;
            revoke_executions(&mut *tx, &context, live).await?;
        }
        let policy_json = canonical(&input.policy)?;
        row.policy_version = row.policy_version.checked_add(1).ok_or_else(internal)?;
        row.revision = row.revision.checked_add(1).ok_or_else(internal)?;
        row.updated_at_ms = context.now;
        let policy = PolicyRow {
            project_id: row.id.clone(),
            version: row.policy_version,
            digest: digest(policy_json.as_bytes()),
            policy_json,
            created_by: actor.principal_id.clone(),
            created_at_ms: context.now,
        };
        tx.insert_policy(&policy).await?;
        if !tx.replace_project_state(&row, expected).await? {
            return Err(conflict(expected));
        }
        let result = ProjectResult {
            project: project_dto(&row)?,
            policy: policy_dto(&policy)?,
        };
        let event=context.event(&row.id,"PROJECT",&row.id,"PROJECT_POLICY_UPDATED",json!({"policy_version":row.policy_version.to_string(),"revision":row.revision.to_string(),"reason":audit_reason(&input.reason)}));
        let response = context.finish(&mut *tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }

    /// Disable new scheduling/delivery eligibility without directly changing existing leases.
    pub async fn project_set_enabled(
        &self,
        actor: &AuthContext,
        input: ProjectSetEnabled,
    ) -> ControlResult<ApiSuccess<Project>> {
        let mut tx = self.store.begin_write().await?;
        authorize(&mut *tx, actor, &input.project_id, &["OWNER"]).await?;
        key(&input.idempotency_key)?;
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_project_set_enabled",
            &input.idempotency_key,
            &input,
        )?;
        if let Some(result) = context.replay(&mut *tx).await? {
            tx.commit().await?;
            return Ok(result);
        }
        bounded_nonempty(&input.reason, 4096, "reason")?;
        let expected = positive_integer(&input.expected_revision, "expected_revision")?;
        let mut row = tx.project(&input.project_id).await?.ok_or_else(not_found)?;
        if row.revision != expected {
            return Err(conflict(row.revision));
        }
        row.enabled = input.enabled;
        row.revision = row.revision.checked_add(1).ok_or_else(internal)?;
        row.updated_at_ms = context.now;
        if !tx.replace_project_state(&row, expected).await? {
            return Err(conflict(expected));
        }
        let result = project_dto(&row)?;
        let event = context.event(
            &row.id,
            "PROJECT",
            &row.id,
            "PROJECT_ENABLED_CHANGED",
            json!({"enabled":row.enabled,"revision":row.revision.to_string(),"reason":audit_reason(&input.reason)}),
        );
        let response = context.finish(&mut *tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }

    /// Create a draft and its immutable first content version.
    pub async fn requirement_create(
        &self,
        actor: &AuthContext,
        input: RequirementCreate,
    ) -> ControlResult<ApiSuccess<RequirementResult>> {
        let mut tx = self.store.begin_write().await?;
        authorize(&mut *tx, actor, &input.project_id, &["OWNER", "EDITOR"]).await?;
        key(&input.idempotency_key)?;
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            CREATE,
            &input.idempotency_key,
            &input,
        )?;
        if let Some(result) = context.replay(&mut *tx).await? {
            tx.commit().await?;
            return Ok(result);
        }
        if let Some(reference) = &input.external_ref {
            bounded_nonempty(reference, 512, "external_ref")?;
        }
        let content = Content::new(
            &input.title,
            &input.body_markdown,
            &input.acceptance_criteria,
            &input.references,
            input.priority.unwrap_or(50),
        )?;
        let row = RequirementRow {
            id: new_id(),
            project_id: input.project_id.clone(),
            external_ref: input.external_ref,
            head_version: 1,
            revision: 1,
            created_by: actor.principal_id.clone(),
            created_at_ms: context.now,
            updated_at_ms: context.now,
        };
        let version = content.record(&row, 1, &actor.principal_id, context.now)?;
        let result = requirement_result(&row, &version, &version, None, None)?;
        tx.insert_requirement(&row).await?;
        tx.insert_version(&version).await?;
        let event = context.event(
            &row.project_id,
            "REQUIREMENT",
            &row.id,
            "REQUIREMENT_CREATED",
            json!({"version":"1","revision":"1"}),
        );
        let response = context.finish(&mut *tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }

    /// Atomically CAS the head and append a new version, provided no run is nonterminal.
    pub async fn requirement_update(
        &self,
        actor: &AuthContext,
        input: RequirementUpdate,
    ) -> ControlResult<ApiSuccess<RequirementResult>> {
        let mut tx = self.store.begin_write().await?;
        authorize(&mut *tx, actor, &input.project_id, &["OWNER", "EDITOR"]).await?;
        key(&input.idempotency_key)?;
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            UPDATE,
            &input.idempotency_key,
            &input,
        )?;
        if let Some(result) = context.replay(&mut *tx).await? {
            tx.commit().await?;
            return Ok(result);
        }
        bounded_nonempty(&input.reason, 4096, "reason")?;
        let expected = positive_integer(&input.expected_revision, "expected_revision")?;
        let mut row = tx
            .requirement(&input.project_id, &input.requirement_id)
            .await?
            .ok_or_else(not_found)?;
        if row.revision != expected {
            return Err(conflict(row.revision));
        }
        if tx
            .latest_run(&row.project_id, &row.id, None)
            .await?
            .is_some_and(|run| matches!(run.state.as_str(), "ACTIVE" | "PAUSED" | "CANCELLING"))
        {
            return Err(error(
                ErrorCode::PlanFrozen,
                "A nonterminal run freezes this requirement.",
            ));
        }
        let prior = tx
            .version(&row.project_id, &row.id, row.head_version)
            .await?
            .ok_or_else(internal)?;
        let old_criteria: Vec<AcceptanceCriterion> =
            serde_json::from_str(&prior.acceptance_json).map_err(|_| internal())?;
        stable_criteria(&old_criteria, &input.acceptance_criteria)?;
        let priority = input
            .priority
            .unwrap_or(u8::try_from(prior.priority).map_err(|_| internal())?);
        let content = Content::new(
            &input.title,
            &input.body_markdown,
            &input.acceptance_criteria,
            &input.references,
            priority,
        )?;
        row.head_version = row.head_version.checked_add(1).ok_or_else(internal)?;
        row.revision = row.revision.checked_add(1).ok_or_else(internal)?;
        row.updated_at_ms = context.now;
        let version = content.record(&row, row.head_version, &actor.principal_id, context.now)?;
        tx.insert_version(&version).await?;
        if !tx.replace_requirement_head(&row, expected).await? {
            return Err(conflict(expected));
        }
        let result = requirement_result(&row, &version, &version, None, None)?;
        // Avoid copying arbitrary user-written reason/description into audit event payload.
        let event = context.event(
            &row.project_id,
            "REQUIREMENT",
            &row.id,
            "REQUIREMENT_UPDATED",
            json!({"version":row.head_version.to_string(),"revision":row.revision.to_string()}),
        );
        let response = context.finish(&mut *tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }

    /// Freeze current requirement, policy and a validated full DAG in exactly one transaction.
    pub async fn requirement_activate(
        &self,
        actor: &AuthContext,
        input: RequirementActivate,
    ) -> ControlResult<ApiSuccess<ActivationResult>> {
        // Observe trusted local Git outside the write transaction, after initial authorization.
        // A committed replay keeps its original proof/envelope even if the local ref later moves.
        let proof = if let Some(git) = &self.git {
            let mut pre = self.store.begin_read().await?;
            authorize(&mut *pre, actor, &input.project_id, &["OWNER"]).await?;
            key(&input.idempotency_key)?;
            let context = WriteContext::new(
                actor,
                Some(&input.project_id),
                "co_partner_requirement_activate",
                &input.idempotency_key,
                &input,
            )?;
            if let Some(result) = context.replay(&mut *pre).await? {
                pre.commit().await?;
                return Ok(result);
            }
            let p = pre
                .project(&input.project_id)
                .await?
                .ok_or_else(not_found)?;
            if !p.enabled {
                return Err(error(ErrorCode::ProjectDisabled, "Project is disabled."));
            }
            pre.commit().await?;
            Some(
                git.verify_base(&p.repository_url, &p.target_ref, &input.base_sha)
                    .await?,
            )
        } else {
            None
        };
        let mut tx = self.store.begin_write().await?;
        // Explicit EDITOR activation delegation is not in the current deployed policy model.
        // Until such a delegation exists, only an OWNER can authorize activation.
        authorize(&mut *tx, actor, &input.project_id, &["OWNER"]).await?;
        key(&input.idempotency_key)?;
        let context = WriteContext::new(
            actor,
            Some(&input.project_id),
            "co_partner_requirement_activate",
            &input.idempotency_key,
            &input,
        )?;
        if let Some(result) = context.replay(&mut *tx).await? {
            tx.commit().await?;
            return Ok(result);
        }
        let project = tx.project(&input.project_id).await?.ok_or_else(not_found)?;
        if !project.enabled {
            return Err(error(ErrorCode::ProjectDisabled, "Project is disabled."));
        }
        let mut requirement = tx
            .requirement(&input.project_id, &input.requirement_id)
            .await?
            .ok_or_else(not_found)?;
        let expected = positive_integer(&input.expected_revision, "expected_revision")?;
        if requirement.revision != expected {
            return Err(conflict(requirement.revision));
        }
        let version = positive_integer(&input.version, "version")?;
        if version != requirement.head_version {
            return Err(error(
                ErrorCode::PlanFrozen,
                "Only the current version can be activated.",
            ));
        }
        let previous = tx
            .latest_run(&input.project_id, &input.requirement_id, None)
            .await?;
        if previous
            .as_ref()
            .is_some_and(|r| matches!(r.state.as_str(), "ACTIVE" | "PAUSED" | "CANCELLING"))
        {
            return Err(error(
                ErrorCode::PlanFrozen,
                "A nonterminal run already exists.",
            ));
        }
        if let Some(source) = input.rerun_from.as_ref() {
            if !previous.as_ref().is_some_and(|r| &r.id == source) {
                return Err(invalid("rerun_from"));
            }
        } else if previous
            .as_ref()
            .is_some_and(|r| r.requirement_version == version)
        {
            return Err(error(
                ErrorCode::InvalidTransition,
                "Explicit rerun source is required.",
            ));
        }
        if !(matches!(input.base_sha.len(), 40 | 64)
            && input
                .base_sha
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()))
        {
            return Err(invalid("base_sha"));
        }
        let content = tx
            .version(&project.id, &requirement.id, version)
            .await?
            .ok_or_else(internal)?;
        let policy_record = tx
            .policy(&project.id, project.policy_version)
            .await?
            .ok_or_else(internal)?;
        let policy = policy_dto(&policy_record)?.policy;
        let criteria: Vec<AcceptanceCriterion> =
            serde_json::from_str(&content.acceptance_json).map_err(|_| internal())?;
        if content.body_markdown.trim().is_empty()
            || criteria.is_empty()
            || criteria.iter().any(|c| c.text.trim().is_empty())
        {
            return Err(error(
                ErrorCode::PlanInvalid,
                "Activation requires complete content and acceptance criteria.",
            ));
        }
        let plan = input.plan.unwrap_or_else(|| PlanInput {
            delivery_key: "main".into(),
            items: vec![PlanItemInput {
                key: "main".into(),
                title: content.title.clone(),
                instructions: "Implement, validate and integrate the complete frozen requirement version and its acceptance criteria, supplied separately in the assignment.".into(),
                criterion_ids: criteria.iter().map(|c| c.id.clone()).collect(),
                depends_on: vec![],
                required_capabilities: Vec::new(),
                allowed_paths: policy.allowed_paths.clone(),
                resource_keys: policy.resource_policy.exclusive_keys.clone(),
            }],
        });
        validate_plan(&plan, &criteria, &policy)?;
        let ids: BTreeMap<String, String> = plan
            .items
            .iter()
            .map(|i| (i.key.clone(), new_id()))
            .collect();
        let run = RunRow {
            id: new_id(),
            project_id: project.id.clone(),
            requirement_id: requirement.id.clone(),
            requirement_version: version,
            policy_version: project.policy_version,
            run_no: previous
                .as_ref()
                .map_or(Some(1), |r| r.run_no.checked_add(1))
                .ok_or_else(internal)?,
            base_sha: input.base_sha,
            delivery_item_id: ids[&plan.delivery_key].clone(),
            state: "ACTIVE".into(),
            revision: 1,
            created_at_ms: context.now,
            ended_at_ms: None,
            has_execution: false,
            base_verified: proof.is_some(),
            policy_digest: policy_record.digest,
        };
        let resources: Vec<String> = policy
            .resource_policy
            .exclusive_keys
            .iter()
            .map(|key| canonical_resource(&project.id, key))
            .collect::<ControlResult<_>>()?;
        let mut items = Vec::with_capacity(plan.items.len());
        for item in plan.items {
            items.push(WorkItem {
                id: ids[&item.key].clone(),
                project_id: project.id.clone(),
                run_id: run.id.clone(),
                role: if item.key == plan.delivery_key {
                    WorkRole::Anchor
                } else {
                    WorkRole::Change
                },
                plan_key: item.key,
                title: item.title,
                instructions: item.instructions,
                criterion_ids: item.criterion_ids,
                dependency_ids: item.depends_on.iter().map(|key| ids[key].clone()).collect(),
                allowed_paths: item.allowed_paths,
                required_capabilities: item.required_capabilities,
                resource_keys: resources.clone(),
                phase: WorkPhase::Develop,
                state: WorkState::Queued,
                blocked_reason: None,
                paused_from: None,
                priority: u8::try_from(content.priority).map_err(|_| internal())?,
                attempt_counts: BTreeMap::from([
                    ("DEVELOP".into(), 0),
                    ("VALIDATE".into(), 0),
                    ("REVIEW".into(), 0),
                ]),
                candidate_sha: None,
                candidate_epoch: "0".into(),
                revision: "1".into(),
                available_at: dt(context.now)?,
                active_execution_id: None,
            });
        }
        tx.insert_run(&run, &actor.principal_id, input.rerun_from.as_deref())
            .await?;
        if let Some(proof) = proof.as_ref() {
            tx.record_run_base_proof(
                &run.project_id,
                &run.id,
                &proof.base_sha,
                &proof.target_sha,
                context.now,
            )
            .await?;
        }
        for item in &items {
            tx.insert_plan_item(item, context.now).await?;
        }
        for item in &items {
            for predecessor in &item.dependency_ids {
                tx.insert_plan_dependency(&project.id, &run.id, &item.id, predecessor)
                    .await?;
            }
        }
        requirement.revision = requirement.revision.checked_add(1).ok_or_else(internal)?;
        requirement.updated_at_ms = context.now;
        if !tx.replace_requirement_head(&requirement, expected).await? {
            return Err(conflict(expected));
        }
        let snapshot =
            requirement_result(&requirement, &content, &content, Some(&run), Some(&run))?;
        let result = ActivationResult {
            requirement: snapshot.requirement,
            run: run_dto(&run)?,
            work_items: items,
        };
        let event=context.event(&project.id,"RUN",&run.id,"REQUIREMENT_ACTIVATED",json!({"requirement_id":requirement.id,"version":version.to_string(),"policy_version":project.policy_version.to_string(),"base_sha_verification":if run.base_verified{"VERIFIED"}else{"UNVERIFIED"},"observed_target_sha":proof.as_ref().map(|p|&p.target_sha),"work_item_count":result.work_items.len()}));
        let response = context.finish(&mut *tx, result, event).await?;
        tx.commit().await?;
        Ok(response)
    }

    /// Retrieve current or explicitly requested immutable content and its matching run.
    pub async fn requirement_get(
        &self,
        actor: &AuthContext,
        input: RequirementGet,
    ) -> ControlResult<RequirementResult> {
        let mut tx = self.store.begin_read().await?;
        authorize(&mut *tx, actor, &input.project_id, &[]).await?;
        let row = tx
            .requirement(&input.project_id, &input.requirement_id)
            .await?
            .ok_or_else(not_found)?;
        let head = tx
            .version(&row.project_id, &row.id, row.head_version)
            .await?
            .ok_or_else(internal)?;
        let head_run = tx
            .latest_run(&row.project_id, &row.id, Some(row.head_version))
            .await?;
        let version_requested = input
            .version
            .as_deref()
            .map(|v| positive_integer(v, "version"))
            .transpose()?;
        let explicit_run = if let Some(run_id) = input.run_id {
            Some(
                tx.run(&row.project_id, &row.id, &run_id)
                    .await?
                    .ok_or_else(not_found)?,
            )
        } else {
            None
        };
        let selected = match (&explicit_run, version_requested) {
            (Some(run), Some(version)) if run.requirement_version != version => {
                return Err(invalid("version/run_id"))
            }
            (Some(run), _) => run.requirement_version,
            (None, Some(version)) => version,
            (None, None) => row.head_version,
        };
        let version = if selected == row.head_version {
            head.clone()
        } else {
            tx.version(&row.project_id, &row.id, selected)
                .await?
                .ok_or_else(not_found)?
        };
        let selected_run = if explicit_run.is_some() {
            explicit_run
        } else if selected == row.head_version {
            head_run.clone()
        } else {
            tx.latest_run(&row.project_id, &row.id, Some(selected))
                .await?
        };
        let result = requirement_result(
            &row,
            &head,
            &version,
            head_run.as_ref(),
            selected_run.as_ref(),
        )?;
        tx.commit().await?;
        Ok(result)
    }
}

fn error(code: ErrorCode, message: &str) -> ControlError {
    ControlError {
        code,
        message: message.into(),
        retryable: false,
        details: BTreeMap::new(),
    }
}
fn internal() -> ControlError {
    error(
        ErrorCode::InternalError,
        "A persistent record could not be interpreted.",
    )
}
fn not_found() -> ControlError {
    error(
        ErrorCode::NotFound,
        "The requested resource is unavailable.",
    )
}
fn invalid(field: &str) -> ControlError {
    let mut e = error(ErrorCode::InvalidArgument, "Input is invalid.");
    e.details.insert("field".into(), field.into());
    e
}
fn conflict(revision: i64) -> ControlError {
    let mut e = error(
        ErrorCode::RevisionConflict,
        "Record changed; refresh before retrying.",
    );
    e.details
        .insert("current_revision".into(), revision.to_string());
    e
}
fn limit(field: &str) -> ControlError {
    let mut e = error(
        ErrorCode::LimitExceeded,
        "Input exceeds a documented limit.",
    );
    e.details.insert("field".into(), field.into());
    e
}
fn new_id() -> String {
    Uuid::new_v4().to_string()
}
fn canonical_uuid(id: &str) -> bool {
    Uuid::parse_str(id).is_ok_and(|uuid| uuid.to_string() == id)
}
fn positive_integer(value: &str, field: &str) -> ControlResult<i64> {
    value
        .parse::<i64>()
        .ok()
        .filter(|v| *v > 0 && v.to_string() == value)
        .ok_or_else(|| invalid(field))
}
fn key(value: &str) -> ControlResult<()> {
    if (16..=128).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_graphic()) {
        Ok(())
    } else {
        Err(invalid("idempotency_key"))
    }
}
// Arbitrary free-form text can contain credentials without a recognizable prefix.
// Emit only a known operational category and summary, never arbitrary input substrings.
// The normalized digest binds the exact explanation for subsequent operator comparison.
fn role_name(role: ProjectRole) -> &'static str {
    match role {
        ProjectRole::Owner => "OWNER",
        ProjectRole::Editor => "EDITOR",
        ProjectRole::Dispatcher => "DISPATCHER",
        ProjectRole::Developer => "DEVELOPER",
        ProjectRole::Validator => "VALIDATOR",
        ProjectRole::Reviewer => "REVIEWER",
        ProjectRole::Verifier => "VERIFIER",
        ProjectRole::Reader => "READER",
    }
}
fn role_dto(role: &str) -> ControlResult<ProjectRole> {
    serde_json::from_value(Value::String(role.into())).map_err(|_| internal())
}
async fn revoke_executions(
    tx: &mut dyn ControlTransaction,
    context: &WriteContext<'_>,
    executions: Vec<LiveExecutionRow>,
) -> ControlResult<()> {
    for execution in executions {
        if !tx
            .mark_execution_revoked(&execution.project_id, &execution.id, context.now)
            .await?
            || !tx
                .mark_item_reconciliation_blocked(
                    &execution.project_id,
                    &execution.work_item_id,
                    context.now,
                )
                .await?
        {
            return Err(internal());
        }
        tx.insert_event(&context.event(&execution.project_id,"EXECUTION",&execution.id,"EXECUTION_REVOKED",json!({"work_item_id":execution.work_item_id,"reason":"AUTHORIZATION_REVOKED","reconciliation":"PENDING"}))).await?;
    }
    Ok(())
}
fn audit_reason(reason: &str) -> Value {
    let normalized = reason.split_whitespace().collect::<Vec<_>>().join(" ");
    let lower = normalized.to_ascii_lowercase();
    let (category, summary) = match lower.as_str() {
        "reduce concurrency" => ("CAPACITY", "reduce concurrency"),
        "increase concurrency" => ("CAPACITY", "increase concurrency"),
        "maintenance" => ("MAINTENANCE", "maintenance"),
        "maintenance complete" => ("MAINTENANCE", "maintenance complete"),
        "security incident" => ("SECURITY", "security incident"),
        "维护" | "例行维护" => ("MAINTENANCE", "维护"),
        "维护完成" => ("MAINTENANCE", "维护完成"),
        "降低并发" => ("CAPACITY", "降低并发"),
        "增加并发" => ("CAPACITY", "增加并发"),
        "安全事件" => ("SECURITY", "安全事件"),
        _ => ("OWNER_PROVIDED", "redacted"),
    };
    json!({"category":category,"summary":summary,"reason_sha256":digest(normalized.as_bytes())})
}
fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}
fn canonical<T: Serialize>(value: &T) -> ControlResult<String> {
    // serde_json Value uses sorted maps (preserve_order is not enabled); arrays retain order.
    serde_json::to_string(&serde_json::to_value(value).map_err(|_| internal())?)
        .map_err(|_| internal())
}
fn request_digest<T: Serialize>(input: &T) -> ControlResult<String> {
    let mut value = serde_json::to_value(input).map_err(|_| internal())?;
    value
        .as_object_mut()
        .ok_or_else(internal)?
        .remove("idempotency_key");
    Ok(digest(canonical(&value)?.as_bytes()))
}
fn dt(ms: i64) -> ControlResult<String> {
    DateTime::<Utc>::from_timestamp_millis(ms)
        .map(|time| time.to_rfc3339_opts(SecondsFormat::Millis, true))
        .ok_or_else(internal)
}
async fn authenticate(tx: &mut dyn ControlTransaction, actor: &AuthContext) -> ControlResult<()> {
    if !canonical_uuid(&actor.principal_id)
        || !tx
            .principal(&actor.principal_id)
            .await?
            .is_some_and(|p| p.enabled)
    {
        return Err(error(
            ErrorCode::AuthenticationRequired,
            "An enabled authenticated principal is required.",
        ));
    }
    Ok(())
}
async fn authorize(
    tx: &mut dyn ControlTransaction,
    actor: &AuthContext,
    project: &str,
    permitted: &[&str],
) -> ControlResult<()> {
    authenticate(tx, actor).await?;
    if !canonical_uuid(project) {
        return Err(not_found());
    }
    let roles = tx.roles(project, &actor.principal_id).await?;
    if roles.is_empty() {
        return Err(not_found());
    }
    if !permitted.is_empty() && !roles.iter().any(|role| permitted.contains(&role.as_str())) {
        return Err(error(
            ErrorCode::Forbidden,
            "The project role does not permit this operation.",
        ));
    }
    Ok(())
}

/// Domain-owned command metadata. The receipt and audit event commit with all mutations.
struct WriteContext<'a> {
    actor: &'a AuthContext,
    project: Option<&'a str>,
    tool: &'static str,
    key: &'a str,
    hash: String,
    now: i64,
}
impl<'a> WriteContext<'a> {
    fn new<T: Serialize>(
        actor: &'a AuthContext,
        project: Option<&'a str>,
        tool: &'static str,
        key: &'a str,
        input: &T,
    ) -> ControlResult<Self> {
        Ok(Self {
            actor,
            project,
            tool,
            key,
            hash: request_digest(input)?,
            now: Utc::now().timestamp_millis(),
        })
    }
    fn scope(&self) -> &str {
        self.project.unwrap_or("GLOBAL")
    }
    async fn replay<T: DeserializeOwned>(
        &self,
        tx: &mut dyn ControlTransaction,
    ) -> ControlResult<Option<ApiSuccess<T>>> {
        let Some(row) = tx
            .receipt(&self.actor.principal_id, self.scope(), self.tool, self.key)
            .await?
        else {
            return Ok(None);
        };
        if row.request_sha256 != self.hash {
            return Err(error(
                ErrorCode::IdempotencyConflict,
                "The idempotency key is already bound to different parameters.",
            ));
        }
        let response: ApiSuccess<T> =
            serde_json::from_str(&row.result_json).map_err(|_| internal())?;
        if !response.ok || response.api_version != "1" {
            return Err(internal());
        }
        Ok(Some(response))
    }
    fn event(&self, project: &str, kind: &str, id: &str, event: &str, payload: Value) -> EventRow {
        EventRow {
            project_id: Some(project.into()),
            aggregate_type: kind.into(),
            aggregate_id: id.into(),
            event_type: event.into(),
            actor_id: self.actor.principal_id.clone(),
            request_id: self.actor.request_id.clone(),
            payload,
            occurred_at_ms: self.now,
        }
    }
    async fn finish<T: Serialize>(
        &self,
        tx: &mut dyn ControlTransaction,
        result: T,
        event: EventRow,
    ) -> ControlResult<ApiSuccess<T>> {
        let response = ApiSuccess {
            api_version: "1".into(),
            request_id: self.actor.request_id.clone(),
            server_time: dt(self.now)?,
            ok: true,
            result,
        };
        tx.insert_event(&event).await?;
        let row = ReceiptRow {
            principal_id: self.actor.principal_id.clone(),
            scope_key: self.scope().into(),
            project_id: self.project.map(str::to_owned),
            tool_name: self.tool.into(),
            idempotency_key: self.key.into(),
            request_sha256: self.hash.clone(),
            result_json: canonical(&response)?,
            created_at_ms: self.now,
        };
        tx.insert_receipt(&row).await?;
        Ok(response)
    }
}

fn bounded_nonempty(value: &str, max: usize, field: &str) -> ControlResult<()> {
    if value.trim().is_empty() || value.contains('\0') {
        Err(invalid(field))
    } else if value.len() > max {
        Err(limit(field))
    } else {
        Ok(())
    }
}
fn normalized_path(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains('\\')
        && !path.contains('\0')
        && !path
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
}
fn validate_project(input: &ProjectRegister) -> ControlResult<()> {
    bounded_nonempty(&input.name, 1024, "name")?;
    bounded_nonempty(&input.slug, 128, "slug")?;
    if !input
        .slug
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err(invalid("slug"));
    }
    let url = url::Url::parse(&input.repository_url).map_err(|_| invalid("repository_url"))?;
    if !matches!(url.scheme(), "https" | "ssh")
        || url.host_str().is_none()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || (url.scheme() == "https" && !url.username().is_empty())
    {
        return Err(invalid("repository_url"));
    }
    let target = &input.target_ref;
    if !target.starts_with("refs/heads/")
        || target.len() <= 11
        || target.contains("..")
        || target.contains("@{")
        || target.contains('\\')
        || target.chars().any(|c| {
            c.is_control() || c.is_whitespace() || matches!(c, '~' | '^' | ':' | '?' | '*' | '[')
        })
        || target
            .split('/')
            .any(|part| part.is_empty() || part.starts_with('.') || part.ends_with(".lock"))
    {
        return Err(invalid("target_ref"));
    }
    Ok(())
}
fn distinct_labels(values: &[String], field: &str) -> ControlResult<()> {
    if values.is_empty() {
        return Err(invalid(field));
    }
    let mut seen = BTreeSet::new();
    for value in values {
        bounded_nonempty(value, 256, field)?;
        if !seen.insert(value) {
            return Err(invalid(field));
        }
    }
    Ok(())
}
fn validate_policy(p: &Policy) -> ControlResult<()> {
    distinct_labels(&p.allowed_engines, "allowed_engines")?;
    distinct_labels(&p.allowed_capabilities, "allowed_capabilities")?;
    distinct_labels(&p.allowed_paths, "allowed_paths")?;
    if p.allowed_paths.iter().any(|path| !normalized_path(path)) {
        return Err(invalid("allowed_paths"));
    }
    if p.max_parallel_executions == 0
        || p.max_attempts_per_phase == 0
        || p.max_failed_attempts_per_item == 0
        || p.lease.min_seconds < 60
        || p.lease.max_seconds > 900
        || p.lease.min_seconds > p.lease.default_seconds
        || p.lease.default_seconds > p.lease.max_seconds
        || p.lease.hard_deadline_seconds < p.lease.max_seconds
        || p.retry.base_seconds == 0
        || p.retry.base_seconds > p.retry.max_seconds
        || p.retry.max_reconciliation_seconds == 0
        || !p.review.independent
        || p.review.min_distinct_approvals == 0
        || !p.review.blocking_severities.contains(&Severity::Blocker)
        || !p.delivery.require_owner_authorization
        || p.delivery.allowed_modes.is_empty()
        || !p.resource_policy.require_isolated_worktree
    {
        return Err(invalid("policy"));
    }
    if p.validation.required.is_empty() {
        return Err(invalid("validation.required"));
    }
    if p.resource_policy.exclusive_keys.len() > 100
        || has_duplicates(&p.resource_policy.exclusive_keys)
        || p.resource_policy
            .exclusive_keys
            .iter()
            .any(|key| !valid_resource_label(key))
    {
        return Err(invalid("resource_policy.exclusive_keys"));
    }
    let mut checks = BTreeSet::new();
    for check in &p.validation.required {
        bounded_nonempty(&check.check_key, 256, "check_key")?;
        if !checks.insert(&check.check_key) {
            return Err(invalid("validation.required"));
        }
        if !matches!(
            check.kind,
            EvidenceKind::Test
                | EvidenceKind::Ci
                | EvidenceKind::Build
                | EvidenceKind::Artifact
                | EvidenceKind::Commit
        ) {
            return Err(invalid("validation.kind"));
        }
        distinct_labels(&check.allowed_sources, "allowed_sources")?;
    }
    Ok(())
}

// For each unchanged text, retain the IDs of the corresponding unchanged criteria.
// The multiset approach permits a genuinely added/removed duplicate text while
// rejecting silent renaming or swapping the IDs of otherwise unchanged entries.
// Policy-owned labels are canonicalized into mandatory resource identities, never
// added from client-supplied names. The future trusted manager must prove that any
// global label identifies the real common resource before a claim is granted.
fn valid_resource_label(key: &str) -> bool {
    let Some((scope, id)) = key.split_once(':') else {
        return false;
    };
    matches!(scope, "project" | "global")
        && !id.is_empty()
        && id.len() <= 128
        && id.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_' | b'.' | b':')
        })
}
fn canonical_resource(project: &str, key: &str) -> ControlResult<String> {
    if !valid_resource_label(key) {
        return Err(invalid("resource_policy.exclusive_keys"));
    }
    let (scope, id) = key.split_once(':').ok_or_else(internal)?;
    Ok(if scope == "project" {
        format!("project:{project}:{id}")
    } else {
        key.to_owned()
    })
}
fn plan_invalid() -> ControlError {
    error(
        ErrorCode::PlanInvalid,
        "Plan is invalid or outside the frozen policy.",
    )
}
fn validate_plan(
    plan: &PlanInput,
    criteria: &[AcceptanceCriterion],
    policy: &Policy,
) -> ControlResult<()> {
    if plan.items.is_empty()
        || plan.items.len() > 100
        || plan.items.iter().map(|i| i.depends_on.len()).sum::<usize>() > 1000
    {
        return Err(plan_invalid());
    }
    let keys: BTreeSet<_> = plan.items.iter().map(|i| i.key.as_str()).collect();
    if keys.len() != plan.items.len() || !keys.contains(plan.delivery_key.as_str()) {
        return Err(plan_invalid());
    }
    let criterion_set: BTreeSet<_> = criteria.iter().map(|c| c.id.as_str()).collect();
    let mut covered = BTreeSet::new();
    let mut graph = BTreeMap::new();
    for item in &plan.items {
        bounded_nonempty(&item.key, 128, "plan.key")?;
        bounded_nonempty(&item.title, 4096, "plan.title")?;
        bounded_nonempty(&item.instructions, 65536, "plan.instructions")?;
        let item_criteria: BTreeSet<_> = item.criterion_ids.iter().map(String::as_str).collect();
        let dependencies: BTreeSet<_> = item.depends_on.iter().map(String::as_str).collect();
        if item_criteria.len() != item.criterion_ids.len()
            || !item_criteria.is_subset(&criterion_set)
            || dependencies.len() != item.depends_on.len()
            || !dependencies.is_subset(&keys)
            || dependencies.contains(item.key.as_str())
        {
            return Err(plan_invalid());
        }
        covered.extend(item_criteria);
        if item.allowed_paths.is_empty()
            || item.allowed_paths.len() > 100
            || item.required_capabilities.len() > 100
            || item.resource_keys.len() > 100
            || item.allowed_paths.iter().any(|p| {
                !normalized_path(p)
                    || !policy
                        .allowed_paths
                        .iter()
                        .any(|allowed| path_within(p, allowed))
            })
            || item
                .required_capabilities
                .iter()
                .any(|c| !policy.allowed_capabilities.contains(c))
            || item
                .resource_keys
                .iter()
                .any(|k| !policy.resource_policy.exclusive_keys.contains(k))
            || has_duplicates(&item.allowed_paths)
            || has_duplicates(&item.required_capabilities)
            || has_duplicates(&item.resource_keys)
        {
            return Err(plan_invalid());
        }
        graph.insert(item.key.as_str(), dependencies);
    }
    if covered != criterion_set {
        return Err(plan_invalid());
    }
    // Kahn's algorithm verifies cycles even in disconnected components; then predecessor
    // reachability from the unique anchor prevents unintegrated work.
    let mut remaining = graph.clone();
    let mut removed = 0;
    while !remaining.is_empty() {
        let ready: Vec<_> = remaining
            .iter()
            .filter(|(_, v)| v.is_empty())
            .map(|(k, _)| *k)
            .collect();
        if ready.is_empty() {
            return Err(error(
                ErrorCode::PlanCycle,
                "Plan contains a dependency cycle.",
            ));
        }
        removed += ready.len();
        for key in ready {
            remaining.remove(key);
            for deps in remaining.values_mut() {
                deps.remove(key);
            }
        }
    }
    let mut seen = BTreeSet::new();
    let mut stack = vec![plan.delivery_key.as_str()];
    while let Some(key) = stack.pop() {
        if seen.insert(key) {
            stack.extend(graph[key].iter().copied());
        }
    }
    if seen.len() != removed {
        return Err(plan_invalid());
    }
    Ok(())
}
fn has_duplicates(values: &[String]) -> bool {
    values.iter().collect::<BTreeSet<_>>().len() != values.len()
}
fn path_within(path: &str, allowed: &str) -> bool {
    // Only a literal match or a provable recursive directory scope is accepted. Do not
    // guess that independently supplied wildcard expressions are equivalent.
    if allowed == "**" || path == allowed {
        return true;
    }
    let Some(prefix) = allowed.strip_suffix("/**") else {
        return false;
    };
    if prefix.contains(['*', '?', '[', ']']) {
        return false;
    }
    path == prefix
        || path
            .strip_prefix(prefix)
            .is_some_and(|suffix| suffix.starts_with('/'))
}
fn stable_criteria(old: &[AcceptanceCriterion], new: &[AcceptanceCriterion]) -> ControlResult<()> {
    let mut previous: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    let mut next: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for criterion in old {
        previous
            .entry(&criterion.text)
            .or_default()
            .insert(&criterion.id);
    }
    for criterion in new {
        next.entry(&criterion.text)
            .or_default()
            .insert(&criterion.id);
    }
    for (text, ids) in previous {
        if let Some(new_ids) = next.get(text) {
            if ids.intersection(new_ids).count() < ids.len().min(new_ids.len()) {
                return Err(invalid("acceptance_criteria.id"));
            }
        }
    }
    Ok(())
}

struct Content<'a> {
    title: &'a str,
    body: &'a str,
    acceptance: &'a [AcceptanceCriterion],
    references: &'a [RequirementReference],
    priority: u8,
}
impl<'a> Content<'a> {
    fn new(
        title: &'a str,
        body: &'a str,
        acceptance: &'a [AcceptanceCriterion],
        references: &'a [RequirementReference],
        priority: u8,
    ) -> ControlResult<Self> {
        bounded_nonempty(title, 4096, "title")?;
        if body.len() > 256 * 1024 {
            return Err(limit("body_markdown"));
        }
        if acceptance.len() > 100 {
            return Err(limit("acceptance_criteria"));
        }
        if references.len() > 100 {
            return Err(limit("references"));
        }
        if priority > 100 {
            return Err(invalid("priority"));
        }
        let mut ids = BTreeSet::new();
        for criterion in acceptance {
            bounded_nonempty(&criterion.id, 256, "acceptance_criteria.id")?;
            if !ids.insert(&criterion.id) {
                return Err(invalid("acceptance_criteria.id"));
            }
            if criterion.text.len() > 4096 {
                return Err(limit("acceptance_criteria.text"));
            }
        }
        for reference in references {
            bounded_nonempty(&reference.label, 1024, "references.label")?;
            bounded_nonempty(&reference.uri, 4096, "references.uri")?;
            let uri = url::Url::parse(&reference.uri).map_err(|_| invalid("references.uri"))?;
            if !matches!(uri.scheme(), "https" | "artifact") || uri.password().is_some() {
                return Err(invalid("references.uri"));
            }
            if reference.sha256.as_deref().is_some_and(|sha| {
                sha.len() != 64
                    || !sha
                        .bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            }) {
                return Err(invalid("references.sha256"));
            }
        }
        Ok(Self {
            title,
            body,
            acceptance,
            references,
            priority,
        })
    }
    fn record(
        &self,
        row: &RequirementRow,
        version: i64,
        actor: &str,
        now: i64,
    ) -> ControlResult<VersionRow> {
        let content = json!({"title":self.title,"body_markdown":self.body,"acceptance_criteria":self.acceptance,"references":self.references,"priority":self.priority});
        Ok(VersionRow {
            project_id: row.project_id.clone(),
            requirement_id: row.id.clone(),
            version,
            title: self.title.into(),
            body_markdown: self.body.into(),
            acceptance_json: canonical(&self.acceptance)?,
            references_json: canonical(&self.references)?,
            priority: i64::from(self.priority),
            content_sha256: digest(canonical(&content)?.as_bytes()),
            created_by: actor.into(),
            created_at_ms: now,
        })
    }
}
fn project_dto(r: &ProjectRow) -> ControlResult<Project> {
    Ok(Project {
        id: r.id.clone(),
        slug: r.slug.clone(),
        name: r.name.clone(),
        repository_url: r.repository_url.clone(),
        target_ref: r.target_ref.clone(),
        enabled: r.enabled,
        policy_version: r.policy_version.to_string(),
        revision: r.revision.to_string(),
        created_at: dt(r.created_at_ms)?,
        updated_at: dt(r.updated_at_ms)?,
    })
}
fn policy_dto(r: &PolicyRow) -> ControlResult<PolicyVersion> {
    Ok(PolicyVersion {
        version: r.version.to_string(),
        digest: r.digest.clone(),
        policy: serde_json::from_str(&r.policy_json).map_err(|_| internal())?,
    })
}
fn derived(state: &str, has_execution: bool) -> ControlResult<RequirementStatus> {
    match state {
        "NONE" => Ok(RequirementStatus::Draft),
        "ACTIVE" if !has_execution => Ok(RequirementStatus::Ready),
        "ACTIVE" => Ok(RequirementStatus::Active),
        "PAUSED" => Ok(RequirementStatus::Paused),
        "CANCELLING" => Ok(RequirementStatus::Cancelling),
        "CANCELLED" => Ok(RequirementStatus::Cancelled),
        "DONE" => Ok(RequirementStatus::Done),
        _ => Err(internal()),
    }
}
fn run_dto(r: &RunRow) -> ControlResult<Run> {
    let state = match r.state.as_str() {
        "ACTIVE" => RunState::Active,
        "PAUSED" => RunState::Paused,
        "CANCELLING" => RunState::Cancelling,
        "CANCELLED" => RunState::Cancelled,
        "DONE" => RunState::Done,
        _ => return Err(internal()),
    };
    Ok(Run {
        id: r.id.clone(),
        project_id: r.project_id.clone(),
        requirement_id: r.requirement_id.clone(),
        requirement_version: r.requirement_version.to_string(),
        run_no: r.run_no.to_string(),
        policy_version: r.policy_version.to_string(),
        policy_digest: r.policy_digest.clone(),
        base_sha: r.base_sha.clone(),
        base_verification: if r.base_verified {
            BaseVerification::Verified
        } else {
            BaseVerification::Unverified
        },
        state,
        revision: r.revision.to_string(),
        delivery_item_id: r.delivery_item_id.clone(),
        created_at: dt(r.created_at_ms)?,
        ended_at: r.ended_at_ms.map(dt).transpose()?,
    })
}
fn requirement_result(
    row: &RequirementRow,
    head: &VersionRow,
    selected: &VersionRow,
    head_run: Option<&RunRow>,
    run: Option<&RunRow>,
) -> ControlResult<RequirementResult> {
    let status = head_run
        .map(|r| derived(&r.state, r.has_execution))
        .transpose()?
        .unwrap_or(RequirementStatus::Draft);
    Ok(RequirementResult {
        requirement: Requirement {
            id: row.id.clone(),
            project_id: row.project_id.clone(),
            external_ref: row.external_ref.clone(),
            head_version: row.head_version.to_string(),
            priority: u8::try_from(head.priority).map_err(|_| internal())?,
            revision: row.revision.to_string(),
            derived_status: status,
            latest_run_id: head_run.map(|r| r.id.clone()),
            created_at: dt(row.created_at_ms)?,
            updated_at: dt(row.updated_at_ms)?,
        },
        version: RequirementVersion {
            project_id: selected.project_id.clone(),
            requirement_id: selected.requirement_id.clone(),
            version: selected.version.to_string(),
            title: selected.title.clone(),
            body_markdown: selected.body_markdown.clone(),
            acceptance_criteria: serde_json::from_str(&selected.acceptance_json)
                .map_err(|_| internal())?,
            references: serde_json::from_str(&selected.references_json).map_err(|_| internal())?,
            content_sha256: selected.content_sha256.clone(),
            created_by: selected.created_by.clone(),
            created_at: dt(selected.created_at_ms)?,
        },
        run: run.map(run_dto).transpose()?,
    })
}
fn summary_dto(facts: SummaryFacts) -> ControlResult<StatusSummary> {
    let mut summary = StatusSummary::default();
    for (state, has_execution, count) in facts.requirements {
        let status = derived(&state, has_execution)?;
        let label = serde_json::to_value(status)
            .map_err(|_| internal())?
            .as_str()
            .ok_or_else(internal)?
            .to_owned();
        *summary.requirements_by_status.entry(label).or_default() +=
            u64::try_from(count).map_err(|_| internal())?;
    }
    for (phase, state, count) in facts.work_items {
        summary.items_by_phase_state.insert(
            format!("{phase}/{state}"),
            u64::try_from(count).map_err(|_| internal())?,
        );
    }
    summary.live_executions = u64::try_from(facts.live_executions).map_err(|_| internal())?;
    summary.open_decisions = u64::try_from(facts.open_decisions).map_err(|_| internal())?;
    summary.open_deliveries = u64::try_from(facts.open_deliveries).map_err(|_| internal())?;
    Ok(summary)
}
