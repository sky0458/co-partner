use super::*;

impl ExecutionDomain {
    /// A replay must consult the current lease, even when the original receipt is valid.
    pub async fn current_review(
        &self,
        actor: &AuthContext,
        project: &str,
        execution_id: String,
    ) -> ControlResult<Execution> {
        Ok(self
            .execution_get(
                actor,
                ExecutionGet {
                    project_id: project.into(),
                    execution_id,
                },
            )
            .await?
            .execution)
    }

    /// Ownership and phase only. The heartbeat transaction decides renewal eligibility.
    pub fn require_review_owner(actor: &AuthContext, execution: &Execution) -> ControlResult<()> {
        if execution.phase != WorkPhase::Review || execution.actor_id != actor.principal_id {
            return Err(error(ErrorCode::Forbidden, "Review execution unavailable."));
        }
        Ok(())
    }

    /// Only a current, unexpired execution may expose the interactive review.
    pub fn active_review(actor: &AuthContext, execution: &Execution, fence: Option<&str>) -> bool {
        Self::require_review_owner(actor, execution).is_ok()
            && fence.is_none_or(|expected| execution.fence == expected)
            && matches!(
                execution.state,
                ExecutionState::Leased | ExecutionState::Running
            )
            && DateTime::parse_from_rfc3339(&execution.lease_expires_at)
                .is_ok_and(|d| d.timestamp_millis() > Utc::now().timestamp_millis())
    }

    /// A follow-up page additionally needs a bound candidate.
    pub fn require_review_page(actor: &AuthContext, execution: &Execution) -> ControlResult<()> {
        if !Self::active_review(actor, execution, None) || execution.candidate_sha.is_none() {
            return Err(error(ErrorCode::Forbidden, "Review evidence unavailable."));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn review_replay_requires_current_fence_and_live_deadline() {
        let actor = AuthContext {
            principal_id: "alice".into(),
            global_admin: false,
            request_id: "r".into(),
            web_session_id: None,
        };
        let mut execution: Execution=serde_json::from_value(json!({
            "id":"e","project_id":"p","work_item_id":"w","phase":"REVIEW","attempt_no":"1","fence":"7","actor_id":"alice",
            "state":"RUNNING","leased_at":"2025-12-01T00:00:00Z","lease_expires_at":"2099-12-01T00:00:00Z","heartbeat_seq":"1"
        })).unwrap();
        assert!(ExecutionDomain::active_review(
            &actor,
            &execution,
            Some("7")
        ));
        assert!(!ExecutionDomain::active_review(
            &actor,
            &execution,
            Some("6")
        ));
        assert!(ExecutionDomain::require_review_page(&actor, &execution).is_err());
        execution.candidate_sha = Some("a".repeat(40));
        assert!(ExecutionDomain::require_review_page(&actor, &execution).is_ok());
        execution.lease_expires_at = "2025-12-01T00:00:01Z".into();
        assert!(!ExecutionDomain::active_review(
            &actor,
            &execution,
            Some("7")
        ));
        assert!(ExecutionDomain::require_review_owner(&actor, &execution).is_ok());
        execution.actor_id = "bob".into();
        assert!(ExecutionDomain::require_review_owner(&actor, &execution).is_err());
    }
}
