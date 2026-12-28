use super::*;
pub(super) fn plan_invalid() -> ControlError {
    error(
        ErrorCode::PlanInvalid,
        "Plan is invalid or outside the frozen policy.",
    )
}
pub(super) fn validate_plan(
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
        if let Some(stages) = &item.phase_required_capabilities {
            if !item.required_capabilities.is_empty()
                || [
                    &stages.develop,
                    &stages.validate,
                    &stages.review,
                    &stages.deliver,
                ]
                .into_iter()
                .any(|s| {
                    s.len() > 100
                        || has_duplicates(s)
                        || s.iter().any(|c| {
                            !policy.allowed_capabilities.contains(c)
                                && !(policy.workflow.is_some() && phase_marker(c))
                        })
                })
            {
                return Err(plan_invalid());
            }
        }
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
            || item.required_capabilities.iter().any(|c| {
                !policy.allowed_capabilities.contains(c)
                    && !(policy.workflow.is_some() && phase_marker(c))
            })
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
pub(super) fn stable_criteria(
    old: &[AcceptanceCriterion],
    new: &[AcceptanceCriterion],
) -> ControlResult<()> {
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

pub(super) struct Content<'a> {
    pub(super) base: Option<RepositoryBase>,
    pub(super) title: &'a str,
    pub(super) body: &'a str,
    pub(super) acceptance: &'a [AcceptanceCriterion],
    pub(super) references: &'a [RequirementReference],
    pub(super) priority: u8,
}
impl<'a> Content<'a> {
    pub(super) fn new(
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
            base: None,
            title,
            body,
            acceptance,
            references,
            priority,
        })
    }
    pub(super) fn record(
        &self,
        row: &RequirementRow,
        version: i64,
        actor: &str,
        now: i64,
    ) -> ControlResult<VersionRow> {
        let mut content = json!({"title":self.title,"body_markdown":self.body,"acceptance_criteria":self.acceptance,"references":self.references,"priority":self.priority});
        if let Some(b) = &self.base {
            content["repository_base"] = serde_json::to_value(b).map_err(|_| internal())?;
        }
        Ok(VersionRow {
            repository_base_json: self.base.as_ref().map(canonical).transpose()?,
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
