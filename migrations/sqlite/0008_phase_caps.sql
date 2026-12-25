-- 可空的冻结阶段能力矩阵；旧行 NULL，保留其每阶段共用能力的语义。
ALTER TABLE work_items ADD COLUMN phase_required_capabilities_json TEXT
    CHECK (phase_required_capabilities_json IS NULL OR
      (json_valid(phase_required_capabilities_json) AND json_type(phase_required_capabilities_json)='object'));
