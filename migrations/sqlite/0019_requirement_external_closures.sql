-- External disposition is an immutable fact bound to one requirement version;
-- it never fabricates a successful platform run, review, test or delivery.
-- 字典：需求外部结案事实：由真实授权 OWNER 记录特定不可变内容版本已在外部完成或被替代，保留证据来源及原运行取消关联，绝不伪造平台 DONE。
CREATE TABLE requirement_external_closures (
    -- 字典：id — 独立结案事实 UUID，由服务端生成。
    id TEXT PRIMARY KEY,
    -- 字典：project_id — 所属项目 UUID，参与复合外键和查询授权范围。
    project_id TEXT NOT NULL,
    -- 字典：requirement_id — 需求稳定 UUID，参与复合外键。
    requirement_id TEXT NOT NULL,
    -- 字典：requirement_version — 精确冻结需求内容版本；同一版本最多一条不可更新、不可删除的结案记录。
    requirement_version INTEGER NOT NULL CHECK (requirement_version >= 1),
    -- 字典：disposition — 外部处置类型，不对应平台运行 DONE。
    disposition TEXT NOT NULL CHECK (disposition IN ('EXTERNAL_COMPLETED','SUPERSEDED')),
    -- 字典：reason — 由真实 OWNER 记录的理由；1–4096 UTF8 字节。
    reason TEXT NOT NULL CHECK (length(CAST(reason AS BLOB)) BETWEEN 1 AND 4096),
    -- 字典：evidence_refs_json — 由领域层核验结构的外部证据引用数组，1–20 项且总编码不超过64KiB；引用不等于平台核验结果。
    evidence_refs_json TEXT NOT NULL CHECK (json_valid(evidence_refs_json) AND json_type(evidence_refs_json)='array' AND json_array_length(evidence_refs_json) BETWEEN 1 AND 20 AND length(CAST(evidence_refs_json AS BLOB))<=65536),
    -- 字典：occurred_at_ms — 外部事实实际发生UTC毫秒时间，未知可空；不晚于记录时间。
    occurred_at_ms INTEGER CHECK (occurred_at_ms IS NULL OR (occurred_at_ms>=0 AND occurred_at_ms<=recorded_at_ms)),
    -- 字典：recorded_at_ms — 可信服务端记录UTC毫秒时间，非客户端自报。
    recorded_at_ms INTEGER NOT NULL CHECK (recorded_at_ms>=0),
    -- 字典：recorded_by — 实际完成结案授权的人类 OWNER 主体 UUID。
    recorded_by TEXT NOT NULL REFERENCES principals(id),
    -- 字典：cancelled_run_id — 如存在经本次结案安全取消的运行，仅关联同项目、同需求真实 Run；未取消则为空。
    cancelled_run_id TEXT,
    UNIQUE (project_id,requirement_id,requirement_version),
    FOREIGN KEY (project_id,requirement_id,requirement_version) REFERENCES requirement_versions(project_id,requirement_id,version),
    FOREIGN KEY (project_id,requirement_id,cancelled_run_id) REFERENCES requirement_runs(project_id,requirement_id,id)
) STRICT;
CREATE TRIGGER requirement_external_closure_no_update BEFORE UPDATE ON requirement_external_closures
BEGIN
    SELECT RAISE(ABORT,'external closure is immutable');
END;
CREATE TRIGGER requirement_external_closure_no_delete BEFORE DELETE ON requirement_external_closures
BEGIN
    SELECT RAISE(ABORT,'external closure is immutable');
END;
