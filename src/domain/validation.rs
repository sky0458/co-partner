use super::*;
pub(super) fn error(code: ErrorCode, message: &str) -> ControlError {
    ControlError {
        code,
        message: message.into(),
        retryable: false,
        details: BTreeMap::new(),
    }
}
pub(super) fn internal() -> ControlError {
    error(
        ErrorCode::InternalError,
        "A persistent record could not be interpreted.",
    )
}
pub(super) fn not_found() -> ControlError {
    error(
        ErrorCode::NotFound,
        "The requested resource is unavailable.",
    )
}
pub(super) fn invalid(field: &str) -> ControlError {
    let mut e = error(ErrorCode::InvalidArgument, "Input is invalid.");
    e.details.insert("field".into(), field.into());
    e
}
pub(super) fn conflict(revision: i64) -> ControlError {
    let mut e = error(
        ErrorCode::RevisionConflict,
        "Record changed; refresh before retrying.",
    );
    e.details
        .insert("current_revision".into(), revision.to_string());
    e
}
pub(super) fn limit(field: &str) -> ControlError {
    let mut e = error(
        ErrorCode::LimitExceeded,
        "Input exceeds a documented limit.",
    );
    e.details.insert("field".into(), field.into());
    e
}
pub(super) fn new_id() -> String {
    Uuid::new_v4().to_string()
}
pub(super) fn canonical_uuid(id: &str) -> bool {
    Uuid::parse_str(id).is_ok_and(|uuid| uuid.to_string() == id)
}
pub(super) fn positive_integer(value: &str, field: &str) -> ControlResult<i64> {
    value
        .parse::<i64>()
        .ok()
        .filter(|v| *v > 0 && v.to_string() == value)
        .ok_or_else(|| invalid(field))
}
pub(super) fn key(value: &str) -> ControlResult<()> {
    if (16..=128).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_graphic()) {
        Ok(())
    } else {
        Err(invalid("idempotency_key"))
    }
}
// Arbitrary free-form text can contain credentials without a recognizable prefix.
// Emit only a known operational category and summary, never arbitrary input substrings.
// The normalized digest binds the exact explanation for subsequent operator comparison.
pub(super) fn role_name(role: ProjectRole) -> &'static str {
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
pub(super) fn role_dto(role: &str) -> ControlResult<ProjectRole> {
    serde_json::from_value(Value::String(role.into())).map_err(|_| internal())
}
pub(super) fn bounded_nonempty(value: &str, max: usize, field: &str) -> ControlResult<()> {
    if value.trim().is_empty() || value.contains('\0') {
        Err(invalid(field))
    } else if value.len() > max {
        Err(limit(field))
    } else {
        Ok(())
    }
}
pub(super) fn normalized_path(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains('\\')
        && !path.contains('\0')
        && !path
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
}
pub(super) fn distinct_labels(values: &[String], field: &str) -> ControlResult<()> {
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
pub(super) fn validate_policy(p: &Policy) -> ControlResult<()> {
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
        || p.review.min_distinct_approvals > p.max_attempts_per_phase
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
pub(super) fn valid_resource_label(key: &str) -> bool {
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
pub(super) fn canonical_resource(project: &str, key: &str) -> ControlResult<String> {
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
pub(super) fn has_duplicates(values: &[String]) -> bool {
    values.iter().collect::<BTreeSet<_>>().len() != values.len()
}
pub(super) fn path_within(path: &str, allowed: &str) -> bool {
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
