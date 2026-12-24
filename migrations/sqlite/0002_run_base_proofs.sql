-- 运行基准可信 Git 证明。未存在证明的 Run 一律不能发放执行授权。
-- 字典：运行基准证明：可信 Git manager 实际核验的仓库基准及当时目标提交；每次领取重新核验。
CREATE TABLE run_base_proofs (
    -- 字典：project_id — 所属项目 UUID；复合外键明确项目隔离范围。
    project_id TEXT NOT NULL,
    -- 字典：run_id — 冻结运行轮次 UUID。
    run_id TEXT NOT NULL,
    -- 字典：base_sha — 冻结基准 Git 完整对象 ID（40 或 64 位十六进制），实际执行前核验归属。
    base_sha TEXT NOT NULL CHECK (length(base_sha) IN (40,64)),
    -- 字典：observed_target_sha — 可信 manager 核验时观察到的完整目标引用提交 OID。
    observed_target_sha TEXT NOT NULL CHECK (length(observed_target_sha) IN (40,64)),
    -- 字典：verified_at_ms — 证据来源独立核验时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    verified_at_ms INTEGER NOT NULL,
    PRIMARY KEY (project_id,run_id),
    FOREIGN KEY (project_id,run_id) REFERENCES requirement_runs(project_id,id),
    CHECK (length(base_sha)=length(observed_target_sha))
) STRICT;
