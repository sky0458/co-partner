-- 不回填历史快照；旧版本与活跃运行保持原项目基线。快照创建后业务入口不可修改。
ALTER TABLE requirement_versions ADD COLUMN repository_base_json TEXT
  CHECK(repository_base_json IS NULL OR (json_valid(repository_base_json) AND json_type(repository_base_json)='object'));
ALTER TABLE requirement_runs ADD COLUMN repository_base_json TEXT
  CHECK(repository_base_json IS NULL OR (json_valid(repository_base_json) AND json_type(repository_base_json)='object'));
