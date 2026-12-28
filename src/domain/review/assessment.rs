//! Review decisions over the exact candidate reloaded under the write lock.
use super::*;

/// Approval must cover all assigned criteria. Legacy validation-first review requires
/// evidence; AI-native code review may precede final test without fabricating results.
/// A request for changes can describe only the affected subset.
pub(super) fn review_citations(
    input: &ReviewSubmit,
    item: &WorkRow,
    content: &VersionRow,
    evidence: &[EvidenceRow],
    heads: &[ProviderHeadRow],
    ai_native: bool,
) -> ControlResult<BTreeSet<String>> {
    let proposed_criteria: BTreeSet<_> = input
        .criterion_results
        .iter()
        .map(|r| r.criterion_id.clone())
        .collect();
    let expected_criteria: BTreeSet<String> = if item.role == "ANCHOR" {
        let criteria: Vec<AcceptanceCriterion> =
            serde_json::from_str(&content.acceptance_json).map_err(|_| internal())?;
        criteria.into_iter().map(|c| c.id).collect()
    } else {
        serde_json::from_str::<Vec<String>>(&item.criterion_ids_json)
            .map_err(|_| internal())?
            .into_iter()
            .collect()
    };
    if proposed_criteria.len() != input.criterion_results.len()
        || !proposed_criteria.is_subset(&expected_criteria)
        || input.verdict == ReviewVerdict::Approve && proposed_criteria != expected_criteria
    {
        return Err(invalid("criterion_results"));
    }
    let mut cited: BTreeSet<String> = input.evidence_ids.iter().cloned().collect();
    for criterion in &input.criterion_results {
        if criterion.evidence_ids.len() > 100 || criterion.conclusion == EvidenceConclusion::Info {
            return Err(invalid("criterion_results"));
        }
        if input.verdict == ReviewVerdict::Approve
            && (criterion.conclusion != EvidenceConclusion::Pass
                || (!ai_native && criterion.evidence_ids.is_empty()))
        {
            return Err(error(
                ErrorCode::EvidenceRequired,
                "Every approved criterion requires an independently verified current result.",
            ));
        }
        cited.extend(criterion.evidence_ids.iter().cloned());
    }
    if input.verdict == ReviewVerdict::Approve && !ai_native {
        cited.extend(
            evidence
                .iter()
                .filter(|r| r.verification == "VERIFIED" && head_matches(r, heads))
                .map(|r| r.id.clone()),
        );
    }
    if cited.len() > 1000 {
        return Err(limit("evidence_ids"));
    }
    for id in &cited {
        let row = evidence
            .iter()
            .find(|e| &e.id == id && e.verification == "VERIFIED")
            .ok_or_else(|| {
                error(
                    ErrorCode::EvidenceUnverified,
                    "Review evidence is not verified for this exact candidate.",
                )
            })?;
        if input.verdict == ReviewVerdict::Approve && !head_matches(row, heads) {
            return Err(error(
                ErrorCode::EvidenceUnverified,
                "Review cites a non-current provider result.",
            ));
        }
    }
    Ok(cited)
}

/// A finding can only be resolved on a later candidate, without reporting it again.
pub(super) fn resolved_findings(
    input: &ReviewSubmit,
    item: &WorkRow,
    findings: &[FindingRow],
) -> ControlResult<BTreeSet<String>> {
    let mut fingerprints = BTreeSet::new();
    for finding in &input.findings {
        validate_finding(finding)?;
        if !fingerprints.insert(finding.fingerprint.clone()) {
            return Err(invalid("findings.fingerprint"));
        }
    }
    let resolved: BTreeSet<_> = input.resolved_finding_ids.iter().cloned().collect();
    if resolved.len() != input.resolved_finding_ids.len() {
        return Err(invalid("resolved_finding_ids"));
    }
    for id in &resolved {
        let f = findings
            .iter()
            .find(|f| &f.id == id)
            .ok_or_else(not_found)?;
        if f.origin_epoch >= item.candidate_epoch || fingerprints.contains(&f.fingerprint) {
            return Err(error(ErrorCode::InvalidTransition,"Finding resolution requires a distinct repaired candidate and no duplicate report."));
        }
    }
    Ok(resolved)
}
