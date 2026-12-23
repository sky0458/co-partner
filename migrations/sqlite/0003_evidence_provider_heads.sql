-- 独立权威提供方最新观察水位；即使尚无客户端 evidence 也不能丢失已观察的新失败。
-- 字典：证据提供方水位：按候选及检查来源持久化独立可信最新版本，旧结果不得覆盖新失败。
CREATE TABLE evidence_provider_heads (
    -- 字典：project_id — 所属项目 UUID；复合外键明确项目隔离范围。
    project_id TEXT NOT NULL,
    -- 字典：work_item_id — 关联工作项 UUID。
    work_item_id TEXT NOT NULL,
    -- 字典：candidate_epoch — 候选轮次整数；0=未形成候选，正整数绑定具体 SHA。
    candidate_epoch INTEGER NOT NULL CHECK (candidate_epoch > 0),
    -- 字典：candidate_sha — 当前/绑定候选 Git 完整对象 ID（40/64 位）；未产生时可空。
    candidate_sha TEXT NOT NULL CHECK (length(candidate_sha) IN (40,64)),
    -- 字典：kind — 实体分类；取值见枚举说明及对应 CHECK。
    kind TEXT NOT NULL CHECK (kind IN ('COMMIT','TEST','CI','BUILD','ARTIFACT')),
    -- 字典：source — 证据真实来源类别/标识，只有受信任核验允许通过门禁。
    source TEXT NOT NULL,
    -- 字典：check_key — 验证门禁标识（如 CI 检查名），策略必需检查必须匹配。
    check_key TEXT NOT NULL,
    -- 字典：provider_subject — 可信提供方稳定检查对象标识；含仓库、工作流/检查等规范全路径。
    provider_subject TEXT NOT NULL,
    -- 字典：provider_revision — 由可信提供方核验的单调检查版本序号（非客户端提交时刻）。
    provider_revision INTEGER NOT NULL CHECK (provider_revision > 0),
    -- 字典：conclusion — 工程证据结论，不表示自身已经独立核验。
    conclusion TEXT NOT NULL CHECK (conclusion IN ('PASS','FAIL','UNKNOWN','INFO','CONFLICT')),
    -- 字典：sha256 — 证据对象内容 SHA-256（64 位十六进制字符）。
    sha256 TEXT CHECK (length(sha256)=64),
    -- 字典：verified_at_ms — 证据来源独立核验时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    verified_at_ms INTEGER NOT NULL,
    PRIMARY KEY(project_id,work_item_id,candidate_epoch,candidate_sha,kind,source,check_key,provider_subject),
    FOREIGN KEY(project_id,work_item_id,candidate_epoch,candidate_sha) REFERENCES candidates(project_id,work_item_id,epoch,sha)
) STRICT;
