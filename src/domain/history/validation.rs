use super::*;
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
pub(super) fn validate_batch(batch: &HistoryBatch, now: i64) -> ControlResult<String> {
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
