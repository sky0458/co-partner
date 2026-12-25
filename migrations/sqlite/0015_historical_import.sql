-- External historical evidence: never creates or substitutes a Run, Lease or Review.
-- 字典：外部历史补录预览：真实管理员、批次、内容和计划短时绑定。
CREATE TABLE historical_import_previews (
    -- 字典：id — 外部历史补录预览 UUID；服务端生成规范小写字符串。
    id TEXT PRIMARY KEY,
    -- 字典：actor_id — 真实触发操作的认证主体 UUID。
    actor_id TEXT NOT NULL REFERENCES principals(id),
    -- 字典：batch_id — 真实补录批次UUID，不是运行轮次。
    batch_id TEXT NOT NULL,
    -- 字典：request_digest — 规范外部历史请求SHA256，绑定预览、确认与幂等。
    request_digest TEXT NOT NULL CHECK(length(request_digest)=64),
    -- 字典：plan_digest — 实际预览计划和匹配状态SHA256。
    plan_digest TEXT NOT NULL CHECK(length(plan_digest)=64),
    -- 字典：expires_at_ms — 实际到期UTC毫秒时间。
    expires_at_ms INTEGER NOT NULL,
    -- 字典：consumed_at_ms — 预览实际确认UTC毫秒时间。
    consumed_at_ms INTEGER
) STRICT;
-- 字典：真实管理员的有界预览与到期。
CREATE INDEX ix_historical_preview_actor ON historical_import_previews(actor_id,expires_at_ms);
-- 字典：真实历史补录批次：不可变请求及响应摘要。
CREATE TABLE historical_import_batches (
    -- 字典：id — 真实历史补录批次 UUID；服务端生成规范小写字符串。
    id TEXT PRIMARY KEY,
    -- 字典：actor_id — 真实触发操作的认证主体 UUID。
    actor_id TEXT NOT NULL REFERENCES principals(id),
    -- 字典：request_digest — 规范外部历史请求SHA256，绑定预览、确认与幂等。
    request_digest TEXT NOT NULL CHECK(length(request_digest)=64),
    -- 字典：result_json — 已提交业务响应的 JSON 对象，用于丢包重放。
    result_json TEXT NOT NULL CHECK(json_valid(result_json) AND json_type(result_json)='object'),
    -- 字典：created_at_ms — 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    created_at_ms INTEGER NOT NULL
) STRICT;
-- 字典：独立历史项目元数据：无关联则不具运行权限。
CREATE TABLE historical_projects (
    -- 字典：id — 独立历史项目元数据 UUID；服务端生成规范小写字符串。
    id TEXT PRIMARY KEY,
    -- 字典：external_key — 外部事实稳定键，不可重复覆盖。
    external_key TEXT NOT NULL UNIQUE,
    -- 字典：name — 项目显示名称。
    name TEXT NOT NULL,
    -- 字典：repository_url — 历史仓库URL元数据，绝不构成可访问Git目录的信任。
    repository_url TEXT,
    -- 字典：owner_principal_id — 实际明确选择且可登录的真人UUID。
    owner_principal_id TEXT NOT NULL REFERENCES principals(id),
    -- 字典：linked_project_id — 明确关联真实项目UUID；空为独立不可执行。
    linked_project_id TEXT UNIQUE REFERENCES projects(id),
    -- 字典：linked_batch_id — 实际明确建立关联的真实补录批次UUID。
    linked_batch_id TEXT REFERENCES historical_import_batches(id),
    -- 字典：created_by — 创建记录的真实认证主体 UUID。
    created_by TEXT NOT NULL REFERENCES principals(id),
    -- 字典：batch_id — 真实补录批次UUID，不是运行轮次。
    batch_id TEXT NOT NULL REFERENCES historical_import_batches(id),
    -- 字典：imported_at_ms — 真实补录时间，不表示外部完成。
    imported_at_ms INTEGER NOT NULL,
    CHECK((linked_project_id IS NULL)=(linked_batch_id IS NULL))
) STRICT;
-- 字典：外部历史事实：永不创建虚假执行状态。
CREATE TABLE historical_tasks (
    -- 字典：id — 外部历史事实 UUID；服务端生成规范小写字符串。
    id TEXT PRIMARY KEY,
    -- 字典：history_project_id — 独立历史项目UUID。
    history_project_id TEXT NOT NULL REFERENCES historical_projects(id),
    -- 字典：external_key — 外部事实稳定键，不可重复覆盖。
    external_key TEXT NOT NULL,
    -- 字典：external_status — 明确外部证据状态，绝非本系统执行DONE。
    external_status TEXT NOT NULL CHECK(external_status IN('COMPLETED','CANDIDATE_DELIVERED','DEVICE_UNVERIFIED','PARTIAL','UNKNOWN')),
    -- 字典：payload_json — 不可变外部证据JSON，保留来源、提交、CI与有据时间。
    payload_json TEXT NOT NULL CHECK(json_valid(payload_json) AND json_type(payload_json)='object'),
    -- 字典：batch_id — 真实补录批次UUID，不是运行轮次。
    batch_id TEXT NOT NULL REFERENCES historical_import_batches(id),
    -- 字典：imported_by — 实际确认补录的管理员UUID。
    imported_by TEXT NOT NULL REFERENCES principals(id),
    -- 字典：imported_at_ms — 真实补录时间，不表示外部完成。
    imported_at_ms INTEGER NOT NULL,
    -- 字典：revision — 乐观并发修订号，正整数，更新用 expected_revision CAS，与内容版本不同。
    revision INTEGER NOT NULL DEFAULT 1 CHECK(revision>=1),
    -- 字典：archived_at_ms — 逻辑归档时间，空为活跃；永不抹除历史。
    archived_at_ms INTEGER,
    UNIQUE(history_project_id,external_key),
    CHECK(coalesce(json_extract(payload_json,'$.external_status')=external_status AND json_extract(payload_json,'$.key')=external_key,0))
) STRICT;
-- 字典：历史项目、外部状态及归档分页。
CREATE INDEX ix_historical_tasks_project_status ON historical_tasks(history_project_id,external_status,archived_at_ms,imported_at_ms,id);
-- 字典：外部历史归档恢复追加审计。
CREATE TABLE historical_archive_events (
    -- 字典：operation_id — 客户端幂等意图ID，不含秘密。
    operation_id TEXT PRIMARY KEY,
    -- 字典：task_id — 独立历史任务UUID，不可领取。
    task_id TEXT NOT NULL REFERENCES historical_tasks(id),
    -- 字典：actor_id — 真实触发操作的认证主体 UUID。
    actor_id TEXT NOT NULL REFERENCES principals(id),
    -- 字典：request_digest — 规范外部历史请求SHA256，绑定预览、确认与幂等。
    request_digest TEXT NOT NULL CHECK(length(request_digest)=64),
    -- 字典：reason — 授权、失败或其他操作原因，结构化记录事实。
    reason TEXT NOT NULL,
    -- 字典：archived — 历史归档状态，不抹除事实。
    archived INTEGER NOT NULL CHECK(archived IN(0,1)),
    -- 字典：revision — 乐观并发修订号，正整数，更新用 expected_revision CAS，与内容版本不同。
    revision INTEGER NOT NULL CHECK(revision>=2),
    -- 字典：created_at_ms — 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    created_at_ms INTEGER NOT NULL,
    UNIQUE(task_id,revision)
) STRICT;
