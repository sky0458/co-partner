use super::*;
impl RequirementDomain {
    pub(in crate::domain::requirement) fn validate_repository_base(
        &self,
        project: &str,
        base: Option<RepositoryBase>,
    ) -> ControlResult<Option<RepositoryBase>> {
        if let Some(b) = &base {
            validate_repository_ref(&b.repository_url, &b.base_ref)?;
            if b.base_ref.len() > 1024
                || b.base_ref.ends_with('.')
                || b.base_ref.ends_with('/')
                || b.base_ref.starts_with("refs/heads/co-partner/")
            {
                return Err(invalid("base_ref"));
            }
            if self
                .git
                .as_ref()
                .is_none_or(|g| !g.allows_binding(project, &b.repository_url))
            {
                return Err(error(
                    ErrorCode::Forbidden,
                    "The deployment does not authorize this repository for this project.",
                ));
            }
        }
        Ok(base)
    }
}
