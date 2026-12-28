//! Pure checks before observing Git. No persistence or external effects.
use super::*;

/// Only development can provide a new candidate. Validation must use the
/// already leased source, while failed and blocked attempts have no proof.
pub(super) fn report_candidate<'a>(
    input: &'a ExecutionReport,
    execution: &'a ExecutionRow,
    candidate_source: Option<&'a CandidateSource>,
) -> ControlResult<Option<(&'a str, &'a str)>> {
    bounded_nonempty(&input.summary, 4096, "summary")?;
    if let Some(reference) = &input.external_ref {
        bounded_nonempty(reference, 512, "external_ref")?;
        if !reference
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':' | b'/'))
            || reference.contains("://")
        {
            return Err(invalid("external_ref"));
        }
    }
    if (execution.phase != "VALIDATE" && !input.evidence_ids.is_empty())
        || (input.outcome == ReportOutcome::NeedsInput) != input.decision_request.is_some()
    {
        return Err(error(
            ErrorCode::InvalidTransition,
            "Evidence/decision reporting requires the corresponding verified workflow.",
        ));
    }
    if let Some(ref d) = input.decision_request {
        bounded_nonempty(&d.question, 8192, "decision_request.question")?;
        if d.options.len() > 32
            || d.options.is_empty() && !d.allow_free_text
            || input.external_ref.is_some()
            || input.failure_code.is_some()
            || !input.evidence_ids.is_empty()
        {
            return Err(invalid("decision_request"));
        }
        let mut ids = BTreeSet::new();
        for o in &d.options {
            bounded_nonempty(&o.id, 128, "option.id")?;
            bounded_nonempty(&o.label, 1024, "option.label")?;
            if !ids.insert(&o.id) {
                return Err(invalid("option.id"));
            }
        }
    }
    if input.outcome == ReportOutcome::Succeeded {
        if !matches!(execution.phase.as_str(), "DEVELOP" | "VALIDATE")
            || input.failure_code.is_some()
            || input.external_ref.is_some()
        {
            return Err(error(
                ErrorCode::InvalidTransition,
                "Success for this phase or an external effect requires another verified workflow.",
            ));
        }
        let (candidate, source_ref) = if execution.phase == "DEVELOP" {
            (
                input
                    .candidate_sha
                    .as_deref()
                    .ok_or_else(|| invalid("candidate_sha"))?,
                execution.work_ref.as_str(),
            )
        } else {
            let source = candidate_source.ok_or_else(|| {
                error(
                    ErrorCode::EvidenceUnverified,
                    "Validation candidate source missing.",
                )
            })?;
            if input
                .candidate_sha
                .as_ref()
                .is_some_and(|sha| sha != &source.sha)
                || execution.candidate_sha.as_ref() != Some(&source.sha)
            {
                return Err(error(
                    ErrorCode::CandidateMismatch,
                    "Validation candidate mismatch.",
                ));
            }
            (source.sha.as_str(), source.work_ref.as_str())
        };
        Ok(Some((candidate, source_ref)))
    } else {
        if input.candidate_sha.is_some() {
            return Err(error(
                ErrorCode::InvalidTransition,
                "The requested outcome requires another verified workflow.",
            ));
        }
        if input.outcome == ReportOutcome::Failed && input.failure_code.is_none() {
            return Err(invalid("failure_code"));
        }
        Ok(None)
    }
}
