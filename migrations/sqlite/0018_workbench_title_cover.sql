-- Serve project-scoped substring searches without visiting large Markdown bodies.
CREATE INDEX ix_requirement_title_search_cover ON requirement_versions(project_id,lower(title),requirement_id,version);
