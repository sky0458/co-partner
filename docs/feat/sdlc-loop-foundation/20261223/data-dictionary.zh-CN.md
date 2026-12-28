# Co-Partner SQLite 数据字典（中文）

本文件由 DDL 与中文语义字典生成。字段类型、可空性、默认值、主键序号、外键与 CHECK 以 DDL 实际执行结果为准。UTC 时间默认 epoch 毫秒；身份授权模块明确后缀 _sec 的字段为 epoch 秒；布尔为 0/1；默认值空白表示未声明默认值。业务不变量仍由 Domain 保证，不能直接操作数据库绕过 MCP。

本字典表格和枚举体现 AI-native 现行语义；下方原始 SQL 注释保留历史版本，不改旧 DDL 或迁移校验和。详见 [现行流程与迁移契约](../../ai-native-unified-agent/20261228/workflow.zh-CN.md)。

## `requirement_external_closures`

需求外部结案事实：由真实授权 OWNER 记录特定不可变内容版本已在外部完成或被替代，保留证据来源及原运行取消关联，绝不伪造平台 DONE。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `id` | TEXT | 否 | — | 1 | 独立结案事实 UUID，由服务端生成。 |
| `project_id` | TEXT | 否 | — | — | 所属项目 UUID，参与复合外键和查询授权范围。 |
| `requirement_id` | TEXT | 否 | — | — | 需求稳定 UUID，参与复合外键。 |
| `requirement_version` | INTEGER | 否 | — | — | 精确冻结需求内容版本；同一版本最多一条不可更新、不可删除的结案记录。 |
| `disposition` | TEXT | 否 | — | — | 外部处置类型，不对应平台运行 DONE。 取值：`EXTERNAL_COMPLETED`=外部真实完成，由 OWNER 记录外部来源；不表示平台交付；`SUPERSEDED`=该内容版本已被替代，不影响新版本。 |
| `reason` | TEXT | 否 | — | — | 由真实 OWNER 记录的理由；1–4096 UTF8 字节。 |
| `evidence_refs_json` | TEXT | 否 | — | — | 由领域层核验结构的外部证据引用数组，1–20 项且总编码不超过64KiB；引用不等于平台核验结果。 |
| `occurred_at_ms` | INTEGER | 是 | — | — | 外部事实实际发生UTC毫秒时间，未知可空；不晚于记录时间。 |
| `recorded_at_ms` | INTEGER | 否 | — | — | 可信服务端记录UTC毫秒时间，非客户端自报。 |
| `recorded_by` | TEXT | 否 | — | — | 实际完成结案授权的人类 OWNER 主体 UUID。 |
| `cancelled_run_id` | TEXT | 是 | — | — | 如存在经本次结案安全取消的运行，仅关联同项目、同需求真实 Run；未取消则为空。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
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
```

**索引：**
- `sqlite_autoindex_requirement_external_closures_1`：SQLite 根据主键/UNIQUE 约束自动创建。
- `sqlite_autoindex_requirement_external_closures_2`：SQLite 根据主键/UNIQUE 约束自动创建。

**不可变事实触发器（实际 DDL）：**
- `requirement_external_closure_no_delete`

```sql
CREATE TRIGGER requirement_external_closure_no_delete BEFORE DELETE ON requirement_external_closures
BEGIN
    SELECT RAISE(ABORT,'external closure is immutable');
END;
```
- `requirement_external_closure_no_update`

```sql
CREATE TRIGGER requirement_external_closure_no_update BEFORE UPDATE ON requirement_external_closures
BEGIN
    SELECT RAISE(ABORT,'external closure is immutable');
END;
```

## `web_jwt_signing`

独立浏览器 JWT 私有签发密钥；仅本机保护库访问，轮换使旧会话失效。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `singleton` | INTEGER | 否 | — | 1 | 固定1，唯一当前Web签发密钥。 |
| `key_id` | TEXT | 否 | — | — | Web JWT 签发密钥唯一随机版本；不是密钥本身。 |
| `signing_key` | BLOB | 否 | — | — | 本机独立256位密码学随机签发密钥，私有库保护且不得输出或作为 OAuth 令牌。 |
| `created_sec` | INTEGER | 否 | — | — | 真实创建时刻UTC epoch 秒。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
CREATE TABLE web_jwt_signing (
    -- 字典：singleton — 固定1，唯一当前Web签发密钥。
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    -- 字典：key_id — Web JWT 签发密钥唯一随机版本；不是密钥本身。
    key_id TEXT NOT NULL UNIQUE,
    -- 字典：signing_key — 本机独立256位密码学随机签发密钥，私有库保护且不得输出或作为 OAuth 令牌。
    signing_key BLOB NOT NULL CHECK(length(signing_key)=32),
    -- 字典：created_sec — 真实创建时刻UTC epoch 秒。
    created_sec INTEGER NOT NULL
) STRICT;
```

**索引：**
- `sqlite_autoindex_web_jwt_signing_1`：SQLite 根据主键/UNIQUE 约束自动创建。

## `web_jwt_sessions`

浏览器独立七日会话与持久撤销黑名单；仅保存标识摘要、绝不保存原 JWT。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `id` | TEXT | 否 | — | 1 | 浏览器独立七日会话与持久撤销黑名单；仅保存标识摘要、绝不保存原 JWT。 UUID；服务端生成规范小写字符串。 |
| `key_id` | TEXT | 否 | — | — | Web JWT 签发密钥唯一随机版本；不是密钥本身。 |
| `principal_id` | TEXT | 否 | — | — | 认证主体 UUID，来自受信任注册而非请求自称。 |
| `jti_digest` | TEXT | 否 | — | — | 独立随机 jti 的 SHA256 摘要，绑定会话与黑名单。 |
| `csrf_digest` | TEXT | 否 | — | — | 同源写入CSRF随机证明SHA256摘要，非身份凭据。 |
| `credential_revision` | INTEGER | 否 | — | — | 每次真实凭据换入的正整数代次。 |
| `is_admin` | INTEGER | 否 | — | — | 会话签发时的管理员状态，必须与当前真人状态一致。 |
| `created_sec` | INTEGER | 否 | — | — | 真实创建时刻UTC epoch 秒。 |
| `expires_sec` | INTEGER | 否 | — | — | Web JWT 固定七日绝对到期UTC epoch 秒。 |
| `revoked_sec` | INTEGER | 是 | — | — | 真实撤销UTC epoch秒；保留至绝对有效期。 |
| `revoke_reason` | TEXT | 是 | — | — | 服务端限定撤销原因；不含凭据。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
CREATE TABLE web_jwt_sessions (
    -- 字典：id — 浏览器独立七日会话与持久撤销黑名单；仅保存标识摘要、绝不保存原 JWT。 UUID；服务端生成规范小写字符串。
    id TEXT PRIMARY KEY,
    -- 字典：key_id — Web JWT 签发密钥唯一随机版本；不是密钥本身。
    key_id TEXT NOT NULL,
    -- 字典：principal_id — 认证主体 UUID，来自受信任注册而非请求自称。
    principal_id TEXT NOT NULL REFERENCES principals(id),
    -- 字典：jti_digest — 独立随机 jti 的 SHA256 摘要，绑定会话与黑名单。
    jti_digest TEXT NOT NULL UNIQUE CHECK(length(jti_digest)=64),
    -- 字典：csrf_digest — 同源写入CSRF随机证明SHA256摘要，非身份凭据。
    csrf_digest TEXT NOT NULL CHECK(length(csrf_digest)=64),
    -- 字典：credential_revision — 每次真实凭据换入的正整数代次。
    credential_revision INTEGER NOT NULL,
    -- 字典：is_admin — 会话签发时的管理员状态，必须与当前真人状态一致。
    is_admin INTEGER NOT NULL CHECK(is_admin IN(0,1)),
    -- 字典：created_sec — 真实创建时刻UTC epoch 秒。
    created_sec INTEGER NOT NULL,
    -- 字典：expires_sec — Web JWT 固定七日绝对到期UTC epoch 秒。
    expires_sec INTEGER NOT NULL CHECK(expires_sec=created_sec+604800),
    -- 字典：revoked_sec — 真实撤销UTC epoch秒；保留至绝对有效期。
    revoked_sec INTEGER,
    -- 字典：revoke_reason — 服务端限定撤销原因；不含凭据。
    revoke_reason TEXT,
    CHECK((revoked_sec IS NULL)=(revoke_reason IS NULL))
) STRICT;
```

**索引：**
- `ix_web_session_principal`：浏览器本人会话、到期及撤销的有限分页。。
  `CREATE INDEX ix_web_session_principal ON web_jwt_sessions(principal_id,expires_sec,revoked_sec)`
- `sqlite_autoindex_web_jwt_sessions_1`：SQLite 根据主键/UNIQUE 约束自动创建。
- `sqlite_autoindex_web_jwt_sessions_2`：SQLite 根据主键/UNIQUE 约束自动创建。

## `web_jwt_events`

浏览器会话新增、撤销、密钥轮换的独立追加审计。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `id` | TEXT | 否 | — | 1 | 浏览器会话新增、撤销、密钥轮换的独立追加审计。 UUID；服务端生成规范小写字符串。 |
| `actor_id` | TEXT | 是 | — | — | 真实触发操作的认证主体 UUID。 |
| `target_id` | TEXT | 是 | — | — | 此次审计涉及的真人主体UUID，允许全局轮换为NULL。 |
| `session_id` | TEXT | 是 | — | — | 公开可撤销会话 UUID，非 JWT 或 jti。 |
| `event_name` | TEXT | 否 | — | — | 仅记录明确操作类型。 |
| `created_at_ms` | INTEGER | 否 | — | — | 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
CREATE TABLE web_jwt_events (
    -- 字典：id — 浏览器会话新增、撤销、密钥轮换的独立追加审计。 UUID；服务端生成规范小写字符串。
    id TEXT PRIMARY KEY,
    -- 字典：actor_id — 真实触发操作的认证主体 UUID。
    actor_id TEXT REFERENCES principals(id),
    -- 字典：target_id — 此次审计涉及的真人主体UUID，允许全局轮换为NULL。
    target_id TEXT REFERENCES principals(id),
    -- 字典：session_id — 公开可撤销会话 UUID，非 JWT 或 jti。
    session_id TEXT,
    -- 字典：event_name — 仅记录明确操作类型。
    event_name TEXT NOT NULL,
    -- 字典：created_at_ms — 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    created_at_ms INTEGER NOT NULL
) STRICT;
```

**索引：**
- `sqlite_autoindex_web_jwt_events_1`：SQLite 根据主键/UNIQUE 约束自动创建。

## `historical_import_previews`

外部历史补录预览：真实管理员、批次、内容和计划短时绑定。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `id` | TEXT | 否 | — | 1 | 外部历史补录预览 UUID；服务端生成规范小写字符串。 |
| `actor_id` | TEXT | 否 | — | — | 真实触发操作的认证主体 UUID。 |
| `batch_id` | TEXT | 否 | — | — | 真实补录批次UUID，不是运行轮次。 |
| `request_digest` | TEXT | 否 | — | — | 规范外部历史请求SHA256，绑定预览、确认与幂等。 |
| `plan_digest` | TEXT | 否 | — | — | 实际预览计划和匹配状态SHA256。 |
| `expires_at_ms` | INTEGER | 否 | — | — | 实际到期UTC毫秒时间。 |
| `consumed_at_ms` | INTEGER | 是 | — | — | 预览实际确认UTC毫秒时间。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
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
```

**索引：**
- `ix_historical_preview_actor`：真实管理员的有界预览与到期。。
  `CREATE INDEX ix_historical_preview_actor ON historical_import_previews(actor_id,expires_at_ms)`
- `sqlite_autoindex_historical_import_previews_1`：SQLite 根据主键/UNIQUE 约束自动创建。

## `historical_import_batches`

真实历史补录批次：不可变请求及响应摘要。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `id` | TEXT | 否 | — | 1 | 真实历史补录批次 UUID；服务端生成规范小写字符串。 |
| `actor_id` | TEXT | 否 | — | — | 真实触发操作的认证主体 UUID。 |
| `request_digest` | TEXT | 否 | — | — | 规范外部历史请求SHA256，绑定预览、确认与幂等。 |
| `result_json` | TEXT | 否 | — | — | 已提交业务响应的 JSON 对象，用于丢包重放。 |
| `created_at_ms` | INTEGER | 否 | — | — | 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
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
```

**索引：**
- `sqlite_autoindex_historical_import_batches_1`：SQLite 根据主键/UNIQUE 约束自动创建。

## `historical_projects`

独立历史项目元数据：无关联则不具运行权限。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `id` | TEXT | 否 | — | 1 | 独立历史项目元数据 UUID；服务端生成规范小写字符串。 |
| `external_key` | TEXT | 否 | — | — | 外部事实稳定键，不可重复覆盖。 |
| `name` | TEXT | 否 | — | — | 项目显示名称。 |
| `repository_url` | TEXT | 是 | — | — | 历史仓库URL元数据，绝不构成可访问Git目录的信任。 |
| `owner_principal_id` | TEXT | 否 | — | — | 实际明确选择且可登录的真人UUID。 |
| `linked_project_id` | TEXT | 是 | — | — | 明确关联真实项目UUID；空为独立不可执行。 |
| `linked_batch_id` | TEXT | 是 | — | — | 实际明确建立关联的真实补录批次UUID。 |
| `created_by` | TEXT | 否 | — | — | 创建记录的真实认证主体 UUID。 |
| `batch_id` | TEXT | 否 | — | — | 真实补录批次UUID，不是运行轮次。 |
| `imported_at_ms` | INTEGER | 否 | — | — | 真实补录时间，不表示外部完成。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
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
```

**索引：**
- `sqlite_autoindex_historical_projects_1`：SQLite 根据主键/UNIQUE 约束自动创建。
- `sqlite_autoindex_historical_projects_2`：SQLite 根据主键/UNIQUE 约束自动创建。
- `sqlite_autoindex_historical_projects_3`：SQLite 根据主键/UNIQUE 约束自动创建。

## `historical_tasks`

外部历史事实：永不创建虚假执行状态。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `id` | TEXT | 否 | — | 1 | 外部历史事实 UUID；服务端生成规范小写字符串。 |
| `history_project_id` | TEXT | 否 | — | — | 独立历史项目UUID。 |
| `external_key` | TEXT | 否 | — | — | 外部事实稳定键，不可重复覆盖。 |
| `external_status` | TEXT | 否 | — | — | 明确外部证据状态，绝非本系统执行DONE。 取值：`COMPLETED`=外部已完成，非本系统DONE；`CANDIDATE_DELIVERED`=候选已交付，非正式上线；`DEVICE_UNVERIFIED`=设备尚未实际验收；`PARTIAL`=外部部分完成；`UNKNOWN`=结果未知，不能视为成功。 |
| `payload_json` | TEXT | 否 | — | — | 不可变外部证据JSON，保留来源、提交、CI与有据时间。 |
| `batch_id` | TEXT | 否 | — | — | 真实补录批次UUID，不是运行轮次。 |
| `imported_by` | TEXT | 否 | — | — | 实际确认补录的管理员UUID。 |
| `imported_at_ms` | INTEGER | 否 | — | — | 真实补录时间，不表示外部完成。 |
| `revision` | INTEGER | 否 | 1 | — | 乐观并发修订号，正整数，更新用 expected_revision CAS，与内容版本不同。 |
| `archived_at_ms` | INTEGER | 是 | — | — | 逻辑归档时间，空为活跃；永不抹除历史。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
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
```

**索引：**
- `ix_historical_tasks_project_status`：历史项目、外部状态及归档分页。。
  `CREATE INDEX ix_historical_tasks_project_status ON historical_tasks(history_project_id,external_status,archived_at_ms,imported_at_ms,id)`
- `sqlite_autoindex_historical_tasks_1`：SQLite 根据主键/UNIQUE 约束自动创建。
- `sqlite_autoindex_historical_tasks_2`：SQLite 根据主键/UNIQUE 约束自动创建。

## `historical_archive_events`

外部历史归档恢复追加审计。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `operation_id` | TEXT | 否 | — | 1 | 客户端幂等意图ID，不含秘密。 |
| `task_id` | TEXT | 否 | — | — | 独立历史任务UUID，不可领取。 |
| `actor_id` | TEXT | 否 | — | — | 真实触发操作的认证主体 UUID。 |
| `request_digest` | TEXT | 否 | — | — | 规范外部历史请求SHA256，绑定预览、确认与幂等。 |
| `reason` | TEXT | 否 | — | — | 授权、失败或其他操作原因，结构化记录事实。 |
| `archived` | INTEGER | 否 | — | — | 历史归档状态，不抹除事实。 |
| `revision` | INTEGER | 否 | — | — | 乐观并发修订号，正整数，更新用 expected_revision CAS，与内容版本不同。 |
| `created_at_ms` | INTEGER | 否 | — | — | 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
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
```

**索引：**
- `sqlite_autoindex_historical_archive_events_1`：SQLite 根据主键/UNIQUE 约束自动创建。
- `sqlite_autoindex_historical_archive_events_2`：SQLite 根据主键/UNIQUE 约束自动创建。

## `resource_registry`

全局共享资源注册配置代际及规范摘要；所有数据库事务比对启动配置，旧实例不得继续授权。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `singleton` | INTEGER | 否 | — | 1 | 固定单例1；约束整库仅有一个当前受信配置代际。 |
| `generation` | INTEGER | 否 | — | — | 受信部署配置代际，正整数且严格单调逐代CAS。 |
| `registry_digest` | TEXT | 否 | — | — | 规范全局资源注册及项目授权列表SHA256摘要，64位小写十六进制。 |
| `updated_at_ms` | INTEGER | 否 | — | — | 记录最后更新时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
CREATE TABLE resource_registry (
    -- 字典：singleton — 固定单例1；约束整库仅有一个当前受信配置代际。
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    -- 字典：generation — 受信部署配置代际，正整数且严格单调逐代CAS。
    generation INTEGER NOT NULL CHECK(generation>0),
    -- 字典：registry_digest — 规范全局资源注册及项目授权列表SHA256摘要，64位小写十六进制。
    registry_digest TEXT NOT NULL CHECK(length(registry_digest)=64),
    -- 字典：updated_at_ms — 记录最后更新时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    updated_at_ms INTEGER NOT NULL
) STRICT;
```

**索引：**

## `cursor_signing`

服务端分页签名配置：单实例本地私有数据库仅保存不可公开的游标签名密钥。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `singleton` | INTEGER | 否 | — | 1 | 单例常量 1；保证同一数据库所有进程使用相同签名密钥。 |
| `signing_key` | BLOB | 否 | — | — | 32 字节高熵服务端 HMAC 密钥；启动时由系统随机源生成，禁止 API 暴露。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
CREATE TABLE cursor_signing (
    -- 字典：singleton — 单例常量 1；保证同一数据库所有进程使用相同签名密钥。
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    -- 字典：signing_key — 32 字节高熵服务端 HMAC 密钥；启动时由系统随机源生成，禁止 API 暴露。
    signing_key BLOB NOT NULL CHECK(length(signing_key)=32)
) STRICT;
```

**索引：**

## `principals`

认证主体：由可信认证环境预配，不存储凭据或密码。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `id` | TEXT | 否 | — | 1 | 认证主体 UUID；服务端生成规范小写字符串。 |
| `issuer` | TEXT | 否 | — | — | 认证签发方的稳定标识；与 subject 组成真实身份。 |
| `subject` | TEXT | 否 | — | — | 签发方内唯一主体标识。 |
| `kind` | TEXT | 否 | — | — | 实体分类；取值见枚举说明及对应 CHECK。 取值：`HUMAN`=人工认证主体；`EXECUTOR`=执行器主体；`SCHEDULER`=调度主体；`SYSTEM`=系统服务主体。 |
| `display_name` | TEXT | 否 | — | — | 便于人阅读的主体显示名称，不用作认证凭证。 |
| `enabled` | INTEGER | 否 | 1 | — | 启用标志，0=禁用、1=启用；具体影响由领域规则决定。 |
| `created_at_ms` | INTEGER | 否 | — | — | 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
CREATE TABLE principals (
    -- 字典：id — 认证主体 UUID；服务端生成规范小写字符串。
    id TEXT PRIMARY KEY,
    -- 字典：issuer — 认证签发方的稳定标识；与 subject 组成真实身份。
    issuer TEXT NOT NULL,
    -- 字典：subject — 签发方内唯一主体标识。
    subject TEXT NOT NULL,
    -- 字典：kind — 实体分类；取值见枚举说明及对应 CHECK。
    kind TEXT NOT NULL CHECK (kind IN ('HUMAN','EXECUTOR','SCHEDULER','SYSTEM')),
    -- 字典：display_name — 便于人阅读的主体显示名称，不用作认证凭证。
    display_name TEXT NOT NULL,
    -- 字典：enabled — 启用标志，0=禁用、1=启用；具体影响由领域规则决定。
    enabled INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0,1)),
    -- 字典：created_at_ms — 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    created_at_ms INTEGER NOT NULL CHECK (created_at_ms >= 0),
    UNIQUE (issuer,subject)
) STRICT;
```

**索引：**
- `ix_principal_page`：认证主体创建时间与标识分页。
  `CREATE INDEX ix_principal_page ON principals(created_at_ms,id)`
- `sqlite_autoindex_principals_1`：SQLite 根据主键/UNIQUE 约束自动创建。
- `sqlite_autoindex_principals_2`：SQLite 根据主键/UNIQUE 约束自动创建。

## `executor_profiles`

执行器档案：登记已预配主体的引擎、能力和启用状态，不以模型标签证明身份。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `principal_id` | TEXT | 否 | — | 1 | 认证主体 UUID，来自受信任注册而非请求自称。 |
| `engine` | TEXT | 否 | — | — | 受信任登记或冻结的执行器引擎标签。 |
| `model_label` | TEXT | 是 | — | — | 模型描述标签，仅用于展示与审计，不能证明身份。 |
| `capabilities_json` | TEXT | 否 | — | — | JSON 数组：经授权的执行能力标签。 |
| `enabled` | INTEGER | 否 | — | — | 启用标志，0=禁用、1=启用；具体影响由领域规则决定。 |
| `revision` | INTEGER | 否 | — | — | 乐观并发修订号，正整数，更新用 expected_revision CAS，与内容版本不同。 |
| `updated_at_ms` | INTEGER | 否 | — | — | 记录最后更新时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
CREATE TABLE executor_profiles (
    -- 字典：principal_id — 认证主体 UUID，来自受信任注册而非请求自称。
    principal_id TEXT PRIMARY KEY REFERENCES principals(id),
    -- 字典：engine — 受信任登记或冻结的执行器引擎标签。
    engine TEXT NOT NULL,
    -- 字典：model_label — 模型描述标签，仅用于展示与审计，不能证明身份。
    model_label TEXT,
    -- 字典：capabilities_json — JSON 数组：经授权的执行能力标签。
    capabilities_json TEXT NOT NULL CHECK (json_valid(capabilities_json) AND json_type(capabilities_json)='array'),
    -- 字典：enabled — 启用标志，0=禁用、1=启用；具体影响由领域规则决定。
    enabled INTEGER NOT NULL CHECK (enabled IN (0,1)),
    -- 字典：revision — 乐观并发修订号，正整数，更新用 expected_revision CAS，与内容版本不同。
    revision INTEGER NOT NULL CHECK (revision >= 1),
    -- 字典：updated_at_ms — 记录最后更新时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    updated_at_ms INTEGER NOT NULL
) STRICT;
```

**索引：**
- `sqlite_autoindex_executor_profiles_1`：SQLite 根据主键/UNIQUE 约束自动创建。

## `projects`

项目：绑定单一代码仓库与目标引用，持有当前策略指针。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `id` | TEXT | 否 | — | 1 | 项目 UUID；服务端生成规范小写字符串。 |
| `slug` | TEXT | 否 | — | — | 项目唯一、人可读的 URL 友好短标识。 |
| `name` | TEXT | 否 | — | — | 项目显示名称。 |
| `repository_url` | TEXT | 否 | — | — | 经允许的项目 Git 仓库 URL，注册后不可变。 |
| `target_ref` | TEXT | 否 | — | — | Git 完整目标引用，注册项目时确定；交付严格匹配。 |
| `enabled` | INTEGER | 否 | — | — | 启用标志，0=禁用、1=启用；具体影响由领域规则决定。 |
| `policy_version` | INTEGER | 否 | — | — | 项目当前策略正整数版本；普通更新不改变历史运行冻结策略。 |
| `revision` | INTEGER | 否 | — | — | 乐观并发修订号，正整数，更新用 expected_revision CAS，与内容版本不同。 |
| `created_at_ms` | INTEGER | 否 | — | — | 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |
| `updated_at_ms` | INTEGER | 否 | — | — | 记录最后更新时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
CREATE TABLE projects (
    -- 字典：id — 项目 UUID；服务端生成规范小写字符串。
    id TEXT PRIMARY KEY,
    -- 字典：slug — 项目唯一、人可读的 URL 友好短标识。
    slug TEXT NOT NULL UNIQUE,
    -- 字典：name — 项目显示名称。
    name TEXT NOT NULL,
    -- 字典：repository_url — 经允许的项目 Git 仓库 URL，注册后不可变。
    repository_url TEXT NOT NULL,
    -- 字典：target_ref — Git 完整目标引用，注册项目时确定；交付严格匹配。
    target_ref TEXT NOT NULL,
    -- 字典：enabled — 启用标志，0=禁用、1=启用；具体影响由领域规则决定。
    enabled INTEGER NOT NULL CHECK (enabled IN (0,1)),
    -- 字典：policy_version — 项目策略正整数版本；Run 指向冻结快照。
    policy_version INTEGER NOT NULL CHECK (policy_version >= 1),
    -- 字典：revision — 乐观并发修订号，正整数，更新用 expected_revision CAS，与内容版本不同。
    revision INTEGER NOT NULL CHECK (revision >= 1),
    -- 字典：created_at_ms — 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    created_at_ms INTEGER NOT NULL,
    -- 字典：updated_at_ms — 记录最后更新时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    updated_at_ms INTEGER NOT NULL,
    FOREIGN KEY (id,policy_version) REFERENCES project_policies(project_id,version) DEFERRABLE INITIALLY DEFERRED
) STRICT;
```

**索引：**
- `ix_project_page`：项目全局稳定创建时间与标识分页。
  `CREATE INDEX ix_project_page ON projects(created_at_ms,id)`
- `sqlite_autoindex_projects_1`：SQLite 根据主键/UNIQUE 约束自动创建。
- `sqlite_autoindex_projects_2`：SQLite 根据主键/UNIQUE 约束自动创建。

## `project_members`

项目成员角色：授权与撤销历史，新流程通用 Agent 与可选专职角色；禁止撤销最后 OWNER。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `project_id` | TEXT | 否 | — | 1 | 所属项目 UUID；复合外键明确项目隔离范围。 |
| `principal_id` | TEXT | 否 | — | 2 | 认证主体 UUID，来自受信任注册而非请求自称。 |
| `role` | TEXT | 否 | — | 3 | 项目角色；新流程 DEVELOPER 是通用 Agent，VALIDATOR/REVIEWER 是可选专职；旧流程依原阶段角色和身份约束。 取值：`OWNER`=项目所有者；`EDITOR`=需求维护者；`DISPATCHER`=调度协调者；`DEVELOPER`=通用 Agent（新流程开发/Review/Test；旧流程为开发执行者）；`VALIDATOR`=专职 Test 执行者（协议 VALIDATE）；`REVIEWER`=专职代码审查者，独立性依明确策略；`VERIFIER`=独立证据来源核验者（不要求每个新流程 Agent 兼任）；`READER`=项目只读成员。 |
| `created_at_ms` | INTEGER | 否 | — | — | 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |
| `revoked_at_ms` | INTEGER | 是 | — | — | 成员撤权时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
CREATE TABLE project_members (
    -- 字典：project_id — 所属项目 UUID；复合外键明确项目隔离范围。
    project_id TEXT NOT NULL REFERENCES projects(id),
    -- 字典：principal_id — 认证主体 UUID，来自受信任注册而非请求自称。
    principal_id TEXT NOT NULL REFERENCES principals(id),
    -- 字典：role — 角色分类，项目角色或任务角色；以所在表 CHECK 为准。
    role TEXT NOT NULL CHECK (role IN ('OWNER','EDITOR','DISPATCHER','DEVELOPER','VALIDATOR','REVIEWER','VERIFIER','READER')),
    -- 字典：created_at_ms — 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    created_at_ms INTEGER NOT NULL,
    -- 字典：revoked_at_ms — 成员撤权时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    revoked_at_ms INTEGER,
    PRIMARY KEY (project_id,principal_id,role)
) STRICT;
```

**索引：**
- `ix_member_principal`：按主体查找未撤销的项目成员资格。
  `CREATE INDEX ix_member_principal ON project_members(principal_id,project_id) WHERE revoked_at_ms IS NULL`
- `sqlite_autoindex_project_members_1`：SQLite 根据主键/UNIQUE 约束自动创建。

## `project_policies`

不可变项目策略版本及内容摘要；workflow 决定阶段顺序，Run 绑定其冻结版本。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `project_id` | TEXT | 否 | — | 1 | 所属项目 UUID；复合外键明确项目隔离范围。 |
| `version` | INTEGER | 否 | — | 2 | 所属聚合单调递增的正整数内容版本。 |
| `policy_json` | TEXT | 否 | — | — | 规范化 JSON 执行策略：workflow 缺省/NULL 为旧冻结顺序；新写入补 workflow，默认同一通用 Agent 可承担 Develop、Review、Test，review 与独立 Test 可显式配置，验证/交付安全门禁保留。 |
| `digest` | TEXT | 否 | — | — | 策略规范 JSON 的 SHA-256 摘要（64 位十六进制字符）。 |
| `created_by` | TEXT | 否 | — | — | 创建记录的真实认证主体 UUID。 |
| `created_at_ms` | INTEGER | 否 | — | — | 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
CREATE TABLE project_policies (
    -- 字典：project_id — 所属项目 UUID；复合外键明确项目隔离范围。
    project_id TEXT NOT NULL REFERENCES projects(id),
    -- 字典：version — 所属聚合单调递增的正整数内容版本。
    version INTEGER NOT NULL CHECK (version >= 1),
    -- 字典：policy_json — 规范化 JSON 对象：执行、租约、验证、审查及交付策略；按版本冻结。
    policy_json TEXT NOT NULL CHECK (json_valid(policy_json) AND json_type(policy_json)='object'),
    -- 字典：digest — 策略规范 JSON 的 SHA-256 摘要（64 位十六进制字符）。
    digest TEXT NOT NULL CHECK (length(digest)=64),
    -- 字典：created_by — 创建记录的真实认证主体 UUID。
    created_by TEXT NOT NULL REFERENCES principals(id),
    -- 字典：created_at_ms — 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    created_at_ms INTEGER NOT NULL,
    PRIMARY KEY (project_id,version)
) STRICT;
```

**索引：**
- `sqlite_autoindex_project_policies_1`：SQLite 根据主键/UNIQUE 约束自动创建。

## `requirements`

需求稳定标识：当前内容版本指针与乐观并发修订号。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `id` | TEXT | 否 | — | 1 | 需求稳定标识 UUID；服务端生成规范小写字符串。 |
| `project_id` | TEXT | 否 | — | — | 所属项目 UUID；复合外键明确项目隔离范围。 |
| `external_ref` | TEXT | 是 | — | — | 外部系统提供的相关引用；不是身份、真实性或成功的证明。 |
| `head_version` | INTEGER | 否 | — | — | 当前需求内容版本号，必须引用真实不可变版本。 |
| `revision` | INTEGER | 否 | — | — | 乐观并发修订号，正整数，更新用 expected_revision CAS，与内容版本不同。 |
| `created_by` | TEXT | 否 | — | — | 创建记录的真实认证主体 UUID。 |
| `created_at_ms` | INTEGER | 否 | — | — | 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |
| `updated_at_ms` | INTEGER | 否 | — | — | 记录最后更新时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |
| `archived_at_ms` | INTEGER | 是 | — | — | 逻辑归档时间，空为活跃；永不抹除历史。 |
| `archived_by` | TEXT | 是 | — | — | 执行归档的真实授权主体UUID。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
CREATE TABLE requirements (
    -- 字典：id — 需求稳定标识 UUID；服务端生成规范小写字符串。
    id TEXT PRIMARY KEY,
    -- 字典：project_id — 所属项目 UUID；复合外键明确项目隔离范围。
    project_id TEXT NOT NULL REFERENCES projects(id),
    -- 字典：external_ref — 外部系统提供的相关引用；不是身份、真实性或成功的证明。
    external_ref TEXT,
    -- 字典：head_version — 当前需求内容版本号，必须引用真实不可变版本。
    head_version INTEGER NOT NULL CHECK (head_version >= 1),
    -- 字典：revision — 乐观并发修订号，正整数，更新用 expected_revision CAS，与内容版本不同。
    revision INTEGER NOT NULL CHECK (revision >= 1),
    -- 字典：created_by — 创建记录的真实认证主体 UUID。
    created_by TEXT NOT NULL REFERENCES principals(id),
    -- 字典：created_at_ms — 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    created_at_ms INTEGER NOT NULL,
    -- 字典：updated_at_ms — 记录最后更新时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    updated_at_ms INTEGER NOT NULL, archived_at_ms INTEGER, archived_by TEXT REFERENCES principals(id),
    UNIQUE (project_id,id),
    UNIQUE (project_id,external_ref),
    FOREIGN KEY (project_id,id,head_version) REFERENCES requirement_versions(project_id,requirement_id,version) DEFERRABLE INITIALLY DEFERRED
) STRICT;
```

**索引：**
- `ix_requirement_page`：需求按项目与创建时间稳定分页。
  `CREATE INDEX ix_requirement_page ON requirements(project_id,created_at_ms,id)`
- `ix_requirements_project`：项目需求按最近更新稳定分页。
  `CREATE INDEX ix_requirements_project ON requirements(project_id,updated_at_ms DESC,id)`
- `sqlite_autoindex_requirements_1`：SQLite 根据主键/UNIQUE 约束自动创建。
- `sqlite_autoindex_requirements_2`：SQLite 根据主键/UNIQUE 约束自动创建。
- `sqlite_autoindex_requirements_3`：SQLite 根据主键/UNIQUE 约束自动创建。

## `requirement_versions`

需求不可变内容版本：正文、验收条目、引用、优先级及作者。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `project_id` | TEXT | 否 | — | 1 | 所属项目 UUID；复合外键明确项目隔离范围。 |
| `requirement_id` | TEXT | 否 | — | 2 | 稳定需求 UUID，非内容版本或执行标识。 |
| `version` | INTEGER | 否 | — | 3 | 所属聚合单调递增的正整数内容版本。 |
| `title` | TEXT | 否 | — | — | 需求或任务标题，当作数据而非执行系统指令。 |
| `body_markdown` | TEXT | 否 | — | — | 冻结的标准 Markdown 需求正文。 |
| `acceptance_json` | TEXT | 否 | — | — | JSON 数组：验收项稳定 ID 与业务描述。 |
| `references_json` | TEXT | 否 | — | — | JSON 数组：有界授权引用 label/URI/可选 SHA-256，不自动访问。 |
| `priority` | INTEGER | 否 | — | — | 调度优先级整数，0–100，大值优先。 |
| `content_sha256` | TEXT | 否 | — | — | 该需求版本规范化业务内容的 SHA-256（64 位十六进制字符）。 |
| `created_by` | TEXT | 否 | — | — | 创建记录的真实认证主体 UUID。 |
| `created_at_ms` | INTEGER | 否 | — | — | 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |
| `repository_base_json` | TEXT | 是 | — | — | 需求版本所选择、运行激活时冻结的受信仓库和完整分支；NULL 使用原项目默认。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
CREATE TABLE requirement_versions (
    -- 字典：project_id — 所属项目 UUID；复合外键明确项目隔离范围。
    project_id TEXT NOT NULL,
    -- 字典：requirement_id — 稳定需求 UUID，非内容版本或执行标识。
    requirement_id TEXT NOT NULL,
    -- 字典：version — 所属聚合单调递增的正整数内容版本。
    version INTEGER NOT NULL CHECK (version >= 1),
    -- 字典：title — 需求或任务标题，当作数据而非执行系统指令。
    title TEXT NOT NULL CHECK (length(trim(title)) > 0),
    -- 字典：body_markdown — 冻结的标准 Markdown 需求正文。
    body_markdown TEXT NOT NULL,
    -- 字典：acceptance_json — JSON 数组：验收项稳定 ID 与业务描述。
    acceptance_json TEXT NOT NULL CHECK (json_valid(acceptance_json) AND json_type(acceptance_json)='array'),
    -- 字典：references_json — JSON 数组：有界授权引用 label/URI/可选 SHA-256，不自动访问。
    references_json TEXT NOT NULL CHECK (json_valid(references_json) AND json_type(references_json)='array'),
    -- 字典：priority — 调度优先级整数，0–100，大值优先。
    priority INTEGER NOT NULL CHECK (priority BETWEEN 0 AND 100),
    -- 字典：content_sha256 — 该需求版本规范化业务内容的 SHA-256（64 位十六进制字符）。
    content_sha256 TEXT NOT NULL CHECK (length(content_sha256)=64),
    -- 字典：created_by — 创建记录的真实认证主体 UUID。
    created_by TEXT NOT NULL REFERENCES principals(id),
    -- 字典：created_at_ms — 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    created_at_ms INTEGER NOT NULL, repository_base_json TEXT
  CHECK(repository_base_json IS NULL OR (json_valid(repository_base_json) AND json_type(repository_base_json)='object')),
    PRIMARY KEY (project_id,requirement_id,version),
    FOREIGN KEY (project_id,requirement_id) REFERENCES requirements(project_id,id)
) STRICT;
```

**索引：**
- `ix_requirement_title_search_cover`：按项目扫描折叠后标题，覆盖需求与版本标识；子串搜索不读取正文，不改变授权或匹配语义。
  `CREATE INDEX ix_requirement_title_search_cover ON requirement_versions(project_id,lower(title),requirement_id,version)`
- `sqlite_autoindex_requirement_versions_1`：SQLite 根据主键/UNIQUE 约束自动创建。

## `requirement_runs`

运行轮次：冻结需求版本、策略及基准提交；仅符合条件并经 OWNER 明确双 CAS 迁移时更新策略指针，保留真实历史。一个需求至多一轮非终态。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `id` | TEXT | 否 | — | 1 | 运行轮次 UUID；服务端生成规范小写字符串。 |
| `project_id` | TEXT | 否 | — | — | 所属项目 UUID；复合外键明确项目隔离范围。 |
| `requirement_id` | TEXT | 否 | — | — | 稳定需求 UUID，非内容版本或执行标识。 |
| `requirement_version` | INTEGER | 否 | — | — | 运行冻结的需求内容版本号，正整数。 |
| `run_no` | INTEGER | 否 | — | — | 同需求的运行轮次序号，正整数，保留历史。 |
| `policy_version` | INTEGER | 否 | — | — | 绑定不可变策略正整数版本，决定运行阶段和冻结门禁；仅 OWNER 双 CAS 显式迁移符合条件的旧运行可更新，并追加旧新版本/摘要审计。 |
| `base_sha` | TEXT | 否 | — | — | 冻结基准 Git 完整对象 ID（40 或 64 位十六进制），实际执行前核验归属。 |
| `delivery_item_id` | TEXT | 否 | — | — | 该运行唯一交付 anchor 的工作项 UUID。 |
| `state` | TEXT | 否 | — | — | 实体当前状态；含义与可达转移由该表枚举及领域状态机规定。 取值：`ACTIVE`=运行已激活；`PAUSED`=人为暂停，不等同取消；`CANCELLING`=取消进行中/仍需对账；`CANCELLED`=已取消，不计为完成；`DONE`=满足领域门禁后完成。 |
| `revision` | INTEGER | 否 | — | — | 乐观并发修订号，正整数，更新用 expected_revision CAS，与内容版本不同。 |
| `activated_by` | TEXT | 否 | — | — | 激活运行的授权主体 UUID。 |
| `rerun_from_id` | TEXT | 是 | — | — | 可选重运行来源：同需求最新已终止的 Run UUID。 |
| `created_at_ms` | INTEGER | 否 | — | — | 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |
| `updated_at_ms` | INTEGER | 否 | — | — | 记录最后更新时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |
| `ended_at_ms` | INTEGER | 是 | — | — | 运行/任务/执行/交付进入终态时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |
| `repository_base_json` | TEXT | 是 | — | — | 需求版本所选择、运行激活时冻结的受信仓库和完整分支；NULL 使用原项目默认。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
CREATE TABLE requirement_runs (
    -- 字典：id — 运行轮次 UUID；服务端生成规范小写字符串。
    id TEXT PRIMARY KEY,
    -- 字典：project_id — 所属项目 UUID；复合外键明确项目隔离范围。
    project_id TEXT NOT NULL,
    -- 字典：requirement_id — 稳定需求 UUID，非内容版本或执行标识。
    requirement_id TEXT NOT NULL,
    -- 字典：requirement_version — 运行冻结的需求内容版本号，正整数。
    requirement_version INTEGER NOT NULL,
    -- 字典：run_no — 同需求的运行轮次序号，正整数，保留历史。
    run_no INTEGER NOT NULL CHECK (run_no >= 1),
    -- 字典：policy_version — 项目策略正整数版本；Run 指向冻结快照。
    policy_version INTEGER NOT NULL,
    -- 字典：base_sha — 冻结基准 Git 完整对象 ID（40 或 64 位十六进制），实际执行前核验归属。
    base_sha TEXT NOT NULL CHECK (length(base_sha) IN (40,64)),
    -- 字典：delivery_item_id — 该运行唯一交付 anchor 的工作项 UUID。
    delivery_item_id TEXT NOT NULL,
    -- 字典：state — 实体当前状态；含义与可达转移由该表枚举及领域状态机规定。
    state TEXT NOT NULL CHECK (state IN ('ACTIVE','PAUSED','CANCELLING','CANCELLED','DONE')),
    -- 字典：revision — 乐观并发修订号，正整数，更新用 expected_revision CAS，与内容版本不同。
    revision INTEGER NOT NULL CHECK (revision >= 1),
    -- 字典：activated_by — 激活运行的授权主体 UUID。
    activated_by TEXT NOT NULL REFERENCES principals(id),
    -- 字典：rerun_from_id — 可选重运行来源：同需求最新已终止的 Run UUID。
    rerun_from_id TEXT,
    -- 字典：created_at_ms — 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    created_at_ms INTEGER NOT NULL,
    -- 字典：updated_at_ms — 记录最后更新时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    updated_at_ms INTEGER NOT NULL,
    -- 字典：ended_at_ms — 运行/任务/执行/交付进入终态时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    ended_at_ms INTEGER, repository_base_json TEXT
  CHECK(repository_base_json IS NULL OR (json_valid(repository_base_json) AND json_type(repository_base_json)='object')),
    UNIQUE (project_id,id),
    UNIQUE (project_id,requirement_id,id),
    UNIQUE (project_id,requirement_id,run_no),
    FOREIGN KEY (project_id,requirement_id,requirement_version) REFERENCES requirement_versions(project_id,requirement_id,version),
    FOREIGN KEY (project_id,policy_version) REFERENCES project_policies(project_id,version),
    FOREIGN KEY (project_id,requirement_id,rerun_from_id) REFERENCES requirement_runs(project_id,requirement_id,id),
    FOREIGN KEY (project_id,id,delivery_item_id) REFERENCES work_items(project_id,run_id,id) DEFERRABLE INITIALLY DEFERRED,
    CHECK ((state IN ('DONE','CANCELLED')) = (ended_at_ms IS NOT NULL))
) STRICT;
```

**索引：**
- `ix_run_project_state`：项目运行状态及时间分页。
  `CREATE INDEX ix_run_project_state ON requirement_runs(project_id,state,created_at_ms,id)`
- `sqlite_autoindex_requirement_runs_1`：SQLite 根据主键/UNIQUE 约束自动创建。
- `sqlite_autoindex_requirement_runs_2`：SQLite 根据主键/UNIQUE 约束自动创建。
- `sqlite_autoindex_requirement_runs_3`：SQLite 根据主键/UNIQUE 约束自动创建。
- `sqlite_autoindex_requirement_runs_4`：SQLite 根据主键/UNIQUE 约束自动创建。
- `uq_active_requirement_run`：同一需求最多一个非终态运行。
  `CREATE UNIQUE INDEX uq_active_requirement_run ON requirement_runs(project_id,requirement_id) WHERE state IN ('ACTIVE','PAUSED','CANCELLING')`

## `run_base_proofs`

运行基准证明：可信 Git manager 实际核验的仓库基准及当时目标提交；每次领取重新核验。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `project_id` | TEXT | 否 | — | 1 | 所属项目 UUID；复合外键明确项目隔离范围。 |
| `run_id` | TEXT | 否 | — | 2 | 冻结运行轮次 UUID。 |
| `base_sha` | TEXT | 否 | — | — | 冻结基准 Git 完整对象 ID（40 或 64 位十六进制），实际执行前核验归属。 |
| `observed_target_sha` | TEXT | 否 | — | — | 可信 manager 核验时观察到的完整目标引用提交 OID。 |
| `verified_at_ms` | INTEGER | 否 | — | — | 证据来源独立核验时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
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
```

**索引：**
- `sqlite_autoindex_run_base_proofs_1`：SQLite 根据主键/UNIQUE 约束自动创建。

## `work_items`

计划节点：冻结 DAG 执行粒度；阶段与状态独立维护，按运行冻结流程推进。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `id` | TEXT | 否 | — | 1 | 计划节点 UUID；服务端生成规范小写字符串。 |
| `project_id` | TEXT | 否 | — | — | 所属项目 UUID；复合外键明确项目隔离范围。 |
| `run_id` | TEXT | 否 | — | — | 冻结运行轮次 UUID。 |
| `plan_key` | TEXT | 否 | — | — | 冻结计划内唯一节点键，对依赖输入进行稳定映射。 |
| `role` | TEXT | 否 | — | — | 角色分类，项目角色或任务角色；以所在表 CHECK 为准。 取值：`CHANGE`=普通变更计划节点；`ANCHOR`=唯一最终整合及交付节点。 |
| `title` | TEXT | 否 | — | — | 需求或任务标题，当作数据而非执行系统指令。 |
| `instructions` | TEXT | 否 | — | — | 冻结的节点工程指令，属不可信业务数据。 |
| `criterion_ids_json` | TEXT | 否 | — | — | JSON 数组：该节点负责的冻结验收条目 ID。 |
| `allowed_paths_json` | TEXT | 否 | — | — | JSON 数组：节点授权的规范仓库相对路径范围。 |
| `required_capabilities_json` | TEXT | 否 | — | — | JSON 数组：领取节点所需的登记能力。 |
| `resource_keys_json` | TEXT | 否 | — | — | JSON 数组：经过规范化的排他资源键，非任意客户端授权。 |
| `priority` | INTEGER | 否 | — | — | 调度优先级整数，0–100，大值优先。 |
| `phase` | TEXT | 否 | — | — | 工作阶段，独立于状态。新流程 DEVELOP→REVIEW→VALIDATE（Test）→DELIVER；旧冻结流程 DEVELOP→VALIDATE→REVIEW→DELIVER。 取值：`DEVELOP`=开发阶段；`VALIDATE`=Test 验收阶段（协议原名 VALIDATE）；`REVIEW`=代码审查阶段（依策略独立）；`DELIVER`=交付阶段。 |
| `state` | TEXT | 否 | — | — | 实体当前状态；含义与可达转移由该表枚举及领域状态机规定。 取值：`QUEUED`=等待领取；`RUNNING`=有效执行运行中；`RETRY_WAIT`=等待退避后重试；`PAUSED`=人为暂停，不等同取消；`BLOCKED`=存在阻塞/未核实副作用；`NEEDS_INPUT`=等待人工决策；`APPROVED`=已符合 Review、Test 等适用门禁，待真实交付授权；`CANCELLED`=已取消，不计为完成；`DONE`=满足领域门禁后完成。 |
| `block_reason` | TEXT | 是 | — | — | 阻塞原因编码/描述，说明需要决策、对账或其他合法前置条件。 |
| `paused_from` | TEXT | 是 | — | — | 暂停前状态，恢复时只允许回到合法状态。 取值：`QUEUED`=等待领取；`RETRY_WAIT`=等待退避后重试；`BLOCKED`=存在阻塞/未核实副作用。 |
| `candidate_epoch` | INTEGER | 否 | 0 | — | 候选轮次整数；0=未形成候选，正整数绑定具体 SHA。 |
| `candidate_sha` | TEXT | 是 | — | — | 当前/绑定候选 Git 完整对象 ID（40/64 位）；未产生时可空。 |
| `fence_seq` | INTEGER | 否 | 0 | — | 工作项单调递增栅栏序号，授予执行时原子增加。 |
| `revision` | INTEGER | 否 | — | — | 乐观并发修订号，正整数，更新用 expected_revision CAS，与内容版本不同。 |
| `available_at_ms` | INTEGER | 否 | — | — | 任务最早可领取时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |
| `created_at_ms` | INTEGER | 否 | — | — | 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |
| `updated_at_ms` | INTEGER | 否 | — | — | 记录最后更新时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |
| `ended_at_ms` | INTEGER | 是 | — | — | 运行/任务/执行/交付进入终态时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |
| `phase_required_capabilities_json` | TEXT | 是 | — | — | 冻结阶段能力矩阵；NULL 沿用原清单。新流程阶段标签不再形成机械身份阻塞，实际技术要求和授权仍检查。旧运行保留原规则。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
CREATE TABLE work_items (
    -- 字典：id — 计划节点 UUID；服务端生成规范小写字符串。
    id TEXT PRIMARY KEY,
    -- 字典：project_id — 所属项目 UUID；复合外键明确项目隔离范围。
    project_id TEXT NOT NULL,
    -- 字典：run_id — 冻结运行轮次 UUID。
    run_id TEXT NOT NULL,
    -- 字典：plan_key — 冻结计划内唯一节点键，对依赖输入进行稳定映射。
    plan_key TEXT NOT NULL,
    -- 字典：role — 角色分类，项目角色或任务角色；以所在表 CHECK 为准。
    role TEXT NOT NULL CHECK (role IN ('CHANGE','ANCHOR')),
    -- 字典：title — 需求或任务标题，当作数据而非执行系统指令。
    title TEXT NOT NULL,
    -- 字典：instructions — 冻结的节点工程指令，属不可信业务数据。
    instructions TEXT NOT NULL,
    -- 字典：criterion_ids_json — JSON 数组：该节点负责的冻结验收条目 ID。
    criterion_ids_json TEXT NOT NULL CHECK (json_valid(criterion_ids_json) AND json_type(criterion_ids_json)='array'),
    -- 字典：allowed_paths_json — JSON 数组：节点授权的规范仓库相对路径范围。
    allowed_paths_json TEXT NOT NULL CHECK (json_valid(allowed_paths_json) AND json_type(allowed_paths_json)='array'),
    -- 字典：required_capabilities_json — JSON 数组：领取节点所需的登记能力。
    required_capabilities_json TEXT NOT NULL CHECK (json_valid(required_capabilities_json) AND json_type(required_capabilities_json)='array'),
    -- 字典：resource_keys_json — JSON 数组：经过规范化的排他资源键，非任意客户端授权。
    resource_keys_json TEXT NOT NULL CHECK (json_valid(resource_keys_json) AND json_type(resource_keys_json)='array'),
    -- 字典：priority — 调度优先级整数，0–100，大值优先。
    priority INTEGER NOT NULL CHECK (priority BETWEEN 0 AND 100),
    -- 字典：phase — 工作阶段（开发、验证、审查、交付），独立于状态。
    phase TEXT NOT NULL CHECK (phase IN ('DEVELOP','VALIDATE','REVIEW','DELIVER')),
    -- 字典：state — 实体当前状态；含义与可达转移由该表枚举及领域状态机规定。
    state TEXT NOT NULL CHECK (state IN ('QUEUED','RUNNING','RETRY_WAIT','PAUSED','BLOCKED','NEEDS_INPUT','APPROVED','CANCELLED','DONE')),
    -- 字典：block_reason — 阻塞原因编码/描述，说明需要决策、对账或其他合法前置条件。
    block_reason TEXT,
    -- 字典：paused_from — 暂停前状态，恢复时只允许回到合法状态。
    paused_from TEXT CHECK (paused_from IN ('QUEUED','RETRY_WAIT','BLOCKED')),
    -- 字典：candidate_epoch — 候选轮次整数；0=未形成候选，正整数绑定具体 SHA。
    candidate_epoch INTEGER NOT NULL DEFAULT 0 CHECK (candidate_epoch >= 0),
    -- 字典：candidate_sha — 当前/绑定候选 Git 完整对象 ID（40/64 位）；未产生时可空。
    candidate_sha TEXT CHECK (length(candidate_sha) IN (40,64)),
    -- 字典：fence_seq — 工作项单调递增栅栏序号，授予执行时原子增加。
    fence_seq INTEGER NOT NULL DEFAULT 0 CHECK (fence_seq >= 0),
    -- 字典：revision — 乐观并发修订号，正整数，更新用 expected_revision CAS，与内容版本不同。
    revision INTEGER NOT NULL CHECK (revision >= 1),
    -- 字典：available_at_ms — 任务最早可领取时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    available_at_ms INTEGER NOT NULL,
    -- 字典：created_at_ms — 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    created_at_ms INTEGER NOT NULL,
    -- 字典：updated_at_ms — 记录最后更新时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    updated_at_ms INTEGER NOT NULL,
    -- 字典：ended_at_ms — 运行/任务/执行/交付进入终态时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    ended_at_ms INTEGER, phase_required_capabilities_json TEXT
    CHECK (phase_required_capabilities_json IS NULL OR
      (json_valid(phase_required_capabilities_json) AND json_type(phase_required_capabilities_json)='object')),
    UNIQUE (project_id,id),
    UNIQUE (project_id,run_id,id),
    UNIQUE (project_id,run_id,plan_key),
    FOREIGN KEY (project_id,run_id) REFERENCES requirement_runs(project_id,id),
    FOREIGN KEY (project_id,id,candidate_epoch,candidate_sha) REFERENCES candidates(project_id,work_item_id,epoch,sha) DEFERRABLE INITIALLY DEFERRED,
    CHECK ((candidate_epoch=0 AND candidate_sha IS NULL) OR (candidate_epoch>0 AND candidate_sha IS NOT NULL)),
    CHECK ((state='PAUSED') = (paused_from IS NOT NULL)),
    CHECK (phase<>'DELIVER' OR role='ANCHOR'),
    CHECK (state<>'APPROVED' OR (phase='DELIVER' AND role='ANCHOR')),
    CHECK ((state IN ('DONE','CANCELLED')) = (ended_at_ms IS NOT NULL))
) STRICT;
```

**索引：**
- `ix_claim_queue`：领取候选的阶段、优先级、可用时间及 ID 顺序。
  `CREATE INDEX ix_claim_queue ON work_items(project_id,phase,priority DESC,available_at_ms,created_at_ms,id)     WHERE state IN ('QUEUED','RETRY_WAIT')`
- `ix_item_run_state`：按运行与状态读取工作项。
  `CREATE INDEX ix_item_run_state ON work_items(project_id,run_id,state,id)`
- `ix_work_page`：工作项按项目与创建时间稳定分页。
  `CREATE INDEX ix_work_page ON work_items(project_id,created_at_ms,id)`
- `sqlite_autoindex_work_items_1`：SQLite 根据主键/UNIQUE 约束自动创建。
- `sqlite_autoindex_work_items_2`：SQLite 根据主键/UNIQUE 约束自动创建。
- `sqlite_autoindex_work_items_3`：SQLite 根据主键/UNIQUE 约束自动创建。
- `sqlite_autoindex_work_items_4`：SQLite 根据主键/UNIQUE 约束自动创建。
- `uq_single_anchor`：每轮运行最多一个交付 anchor。
  `CREATE UNIQUE INDEX uq_single_anchor ON work_items(project_id,run_id) WHERE role='ANCHOR'`

## `work_item_dependencies`

任务依赖边：同一运行内前置节点关系；无环及 anchor 可达性由领域校验。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `project_id` | TEXT | 否 | — | 1 | 所属项目 UUID；复合外键明确项目隔离范围。 |
| `run_id` | TEXT | 否 | — | 2 | 冻结运行轮次 UUID。 |
| `work_item_id` | TEXT | 否 | — | 3 | 关联工作项 UUID。 |
| `depends_on_id` | TEXT | 否 | — | 4 | 本节点前置依赖的工作项 UUID；禁止自依赖和跨 Run。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
CREATE TABLE work_item_dependencies (
    -- 字典：project_id — 所属项目 UUID；复合外键明确项目隔离范围。
    project_id TEXT NOT NULL,
    -- 字典：run_id — 冻结运行轮次 UUID。
    run_id TEXT NOT NULL,
    -- 字典：work_item_id — 关联工作项 UUID。
    work_item_id TEXT NOT NULL,
    -- 字典：depends_on_id — 本节点前置依赖的工作项 UUID；禁止自依赖和跨 Run。
    depends_on_id TEXT NOT NULL,
    PRIMARY KEY (project_id,run_id,work_item_id,depends_on_id),
    FOREIGN KEY (project_id,run_id,work_item_id) REFERENCES work_items(project_id,run_id,id),
    FOREIGN KEY (project_id,run_id,depends_on_id) REFERENCES work_items(project_id,run_id,id),
    CHECK (work_item_id <> depends_on_id)
) STRICT;
```

**索引：**
- `ix_dependency_reverse`：反向查找依赖该项的节点。
  `CREATE INDEX ix_dependency_reverse ON work_item_dependencies(project_id,run_id,depends_on_id,work_item_id)`
- `sqlite_autoindex_work_item_dependencies_1`：SQLite 根据主键/UNIQUE 约束自动创建。

## `executions`

独立执行尝试：租约、隔离引用、fence 和外部对账记录。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `id` | TEXT | 否 | — | 1 | 独立执行尝试 UUID；服务端生成规范小写字符串。 |
| `project_id` | TEXT | 否 | — | — | 所属项目 UUID；复合外键明确项目隔离范围。 |
| `work_item_id` | TEXT | 否 | — | — | 关联工作项 UUID。 |
| `phase` | TEXT | 否 | — | — | 实际领取的独立阶段尝试（不是不同主体保证）；新旧顺序由运行冻结策略决定，交付不由 Agent 领取。 取值：`DEVELOP`=开发阶段；`VALIDATE`=Test 验收阶段（协议原名 VALIDATE）；`REVIEW`=代码审查阶段（依策略独立）。 |
| `attempt_no` | INTEGER | 否 | — | — | 同工作项同阶段单调递增尝试序号，开发轮次变化也不重置。 |
| `fence` | INTEGER | 否 | — | — | 该次执行的栅栏令牌，旧执行不能使用过期或被撤销的令牌写入。 |
| `principal_id` | TEXT | 否 | — | — | 认证主体 UUID，来自受信任注册而非请求自称。 |
| `engine` | TEXT | 是 | — | — | 受信任登记或冻结的执行器引擎标签。 |
| `model_label` | TEXT | 是 | — | — | 模型描述标签，仅用于展示与审计，不能证明身份。 |
| `state` | TEXT | 否 | — | — | 实体当前状态；含义与可达转移由该表枚举及领域状态机规定。 取值：`LEASED`=租约已授予；`RUNNING`=有效执行运行中；`SUCCEEDED`=该次执行成功；`FAILED`=该次操作失败；`BLOCKED`=存在阻塞/未核实副作用；`NEEDS_INPUT`=等待人工决策；`ABORTED`=执行中止；`EXPIRED`=租约到期；`REVOKED`=权限/执行被撤销。 |
| `lease_duration_ms` | INTEGER | 否 | — | — | 租约有效时长，单位毫秒，自项目策略取得。 |
| `leased_at_ms` | INTEGER | 否 | — | — | 租约授予时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |
| `lease_expires_at_ms` | INTEGER | 否 | — | — | 租约到期时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |
| `hard_deadline_ms` | INTEGER | 否 | — | — | 执行不可延长的硬截止时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |
| `heartbeat_seq` | INTEGER | 否 | 0 | — | 执行心跳严格递增序号，初始为 0。 |
| `last_heartbeat_at_ms` | INTEGER | 是 | — | — | 最后一次成功续租时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |
| `candidate_epoch` | INTEGER | 否 | — | — | 候选轮次整数；0=未形成候选，正整数绑定具体 SHA。 |
| `candidate_sha` | TEXT | 是 | — | — | 当前/绑定候选 Git 完整对象 ID（40/64 位）；未产生时可空。 |
| `work_ref` | TEXT | 否 | — | — | 由服务端分配的本次执行唯一隔离 Git 引用。 |
| `external_ref` | TEXT | 是 | — | — | 外部系统提供的相关引用；不是身份、真实性或成功的证明。 |
| `outcome_code` | TEXT | 是 | — | — | 结构化执行结论/失败分类，不以任意字符串改变工作流。 |
| `summary` | TEXT | 是 | — | — | 有界执行或审查摘要，不保存凭据及大段敏感日志。 |
| `ended_at_ms` | INTEGER | 是 | — | — | 运行/任务/执行/交付进入终态时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |
| `reconciliation_state` | TEXT | 否 | 'NOT_REQUIRED' | — | 失效执行的外部副作用核对状态。 取值：`NOT_REQUIRED`=不需外部对账；`PENDING`=对账待完成；`RESOLVED`=已解决。 |
| `reconciliation_outcome` | TEXT | 是 | — | — | 可信证据确认的外部结果；UNKNOWN 不能释放资源或当作成功。 取值：`STOPPED`=外部工具确认停止；`NO_EFFECT`=确认未产生副作用；`EFFECT_OBSERVED`=已观测到外部效果；`UNKNOWN`=结果未知，不能视为成功。 |
| `reconciled_by` | TEXT | 是 | — | — | 完成外部副作用核对的授权主体 UUID。 |
| `reconciled_at_ms` | INTEGER | 是 | — | — | 完成外部对账时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |
| `workspace_phase` | TEXT | 是 | — | — | 受管 Git 工作区状态：等待创建、已就绪、安全回收、保留待人工检查；历史执行为空。 取值：`PENDING`=对账待完成；`ACTIVE`=运行已激活；`RETIRED`=工作区已安全回收（保留 Git 引用）；`RETAINED`=有未保存文件或归属不能核实，已保留待人工复核。 |
| `workspace_path` | TEXT | 是 | — | — | 服务端生成的实际执行路径，不接收客户端输入；清理后仅为审计历史。 |
| `workspace_cleanup_attempts` | INTEGER | 否 | 0 | — | 结束执行的工作区清理临时故障计数，至多六次；超过后交人工检查。 |
| `workspace_cleanup_after_ms` | INTEGER | 否 | 0 | — | 下一次允许清理的毫秒时间；幂等 CAS 与指数退避避免热循环。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
CREATE TABLE executions (
    -- 字典：id — 独立执行尝试 UUID；服务端生成规范小写字符串。
    id TEXT PRIMARY KEY,
    -- 字典：project_id — 所属项目 UUID；复合外键明确项目隔离范围。
    project_id TEXT NOT NULL,
    -- 字典：work_item_id — 关联工作项 UUID。
    work_item_id TEXT NOT NULL,
    -- 字典：phase — 工作阶段（开发、验证、审查、交付），独立于状态。
    phase TEXT NOT NULL CHECK (phase IN ('DEVELOP','VALIDATE','REVIEW')),
    -- 字典：attempt_no — 同工作项同阶段单调递增尝试序号，开发轮次变化也不重置。
    attempt_no INTEGER NOT NULL CHECK (attempt_no >= 1),
    -- 字典：fence — 该次执行的栅栏令牌，旧执行不能使用过期或被撤销的令牌写入。
    fence INTEGER NOT NULL CHECK (fence >= 1),
    -- 字典：principal_id — 认证主体 UUID，来自受信任注册而非请求自称。
    principal_id TEXT NOT NULL REFERENCES principals(id),
    -- 字典：engine — 受信任登记或冻结的执行器引擎标签。
    engine TEXT,
    -- 字典：model_label — 模型描述标签，仅用于展示与审计，不能证明身份。
    model_label TEXT,
    -- 字典：state — 实体当前状态；含义与可达转移由该表枚举及领域状态机规定。
    state TEXT NOT NULL CHECK (state IN ('LEASED','RUNNING','SUCCEEDED','FAILED','BLOCKED','NEEDS_INPUT','ABORTED','EXPIRED','REVOKED')),
    -- 字典：lease_duration_ms — 租约有效时长，单位毫秒，自项目策略取得。
    lease_duration_ms INTEGER NOT NULL CHECK (lease_duration_ms > 0),
    -- 字典：leased_at_ms — 租约授予时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    leased_at_ms INTEGER NOT NULL,
    -- 字典：lease_expires_at_ms — 租约到期时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    lease_expires_at_ms INTEGER NOT NULL,
    -- 字典：hard_deadline_ms — 执行不可延长的硬截止时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    hard_deadline_ms INTEGER NOT NULL,
    -- 字典：heartbeat_seq — 执行心跳严格递增序号，初始为 0。
    heartbeat_seq INTEGER NOT NULL DEFAULT 0 CHECK (heartbeat_seq >= 0),
    -- 字典：last_heartbeat_at_ms — 最后一次成功续租时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    last_heartbeat_at_ms INTEGER,
    -- 字典：candidate_epoch — 候选轮次整数；0=未形成候选，正整数绑定具体 SHA。
    candidate_epoch INTEGER NOT NULL CHECK (candidate_epoch >= 0),
    -- 字典：candidate_sha — 当前/绑定候选 Git 完整对象 ID（40/64 位）；未产生时可空。
    candidate_sha TEXT CHECK (length(candidate_sha) IN (40,64)),
    -- 字典：work_ref — 由服务端分配的本次执行唯一隔离 Git 引用。
    work_ref TEXT NOT NULL,
    -- 字典：external_ref — 外部系统提供的相关引用；不是身份、真实性或成功的证明。
    external_ref TEXT,
    -- 字典：outcome_code — 结构化执行结论/失败分类，不以任意字符串改变工作流。
    outcome_code TEXT,
    -- 字典：summary — 有界执行或审查摘要，不保存凭据及大段敏感日志。
    summary TEXT,
    -- 字典：ended_at_ms — 运行/任务/执行/交付进入终态时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    ended_at_ms INTEGER,
    -- 字典：reconciliation_state — 失效执行的外部副作用核对状态。
    reconciliation_state TEXT NOT NULL DEFAULT 'NOT_REQUIRED' CHECK (reconciliation_state IN ('NOT_REQUIRED','PENDING','RESOLVED')),
    -- 字典：reconciliation_outcome — 可信证据确认的外部结果；UNKNOWN 不能释放资源或当作成功。
    reconciliation_outcome TEXT CHECK (reconciliation_outcome IN ('STOPPED','NO_EFFECT','EFFECT_OBSERVED','UNKNOWN')),
    -- 字典：reconciled_by — 完成外部副作用核对的授权主体 UUID。
    reconciled_by TEXT REFERENCES principals(id),
    -- 字典：reconciled_at_ms — 完成外部对账时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    reconciled_at_ms INTEGER, workspace_phase TEXT CHECK(workspace_phase IS NULL OR workspace_phase IN ('PENDING','ACTIVE','RETIRED','RETAINED')), workspace_path TEXT, workspace_cleanup_attempts INTEGER NOT NULL DEFAULT 0 CHECK(workspace_cleanup_attempts BETWEEN 0 AND 6), workspace_cleanup_after_ms INTEGER NOT NULL DEFAULT 0 CHECK(workspace_cleanup_after_ms>=0),
    UNIQUE (project_id,id),
    UNIQUE (project_id,work_item_id,id),
    UNIQUE (project_id,work_item_id,phase,attempt_no),
    UNIQUE (project_id,work_item_id,fence),
    UNIQUE (project_id,work_ref),
    FOREIGN KEY (project_id,work_item_id) REFERENCES work_items(project_id,id),
    FOREIGN KEY (project_id,work_item_id,candidate_epoch,candidate_sha) REFERENCES candidates(project_id,work_item_id,epoch,sha),
    CHECK ((candidate_epoch=0 AND candidate_sha IS NULL) OR (candidate_epoch>0 AND candidate_sha IS NOT NULL)),
    CHECK (lease_expires_at_ms > leased_at_ms AND lease_expires_at_ms <= hard_deadline_ms),
    CHECK ((state IN ('LEASED','RUNNING')) = (ended_at_ms IS NULL))
) STRICT;
```

**索引：**
- `idx_execution_worktree_next_cleanup`：按退避截止时刻索引已结束执行的待清理工作区，公平分页，不扫描活跃租约。
  `CREATE INDEX idx_execution_worktree_next_cleanup ON executions(workspace_cleanup_after_ms,id)     WHERE workspace_phase IN ('PENDING','ACTIVE') AND state NOT IN ('LEASED','RUNNING')`
- `idx_execution_worktree_retirement`：按工作区状态、执行状态定位需要安全回收的执行，避免扫描历史。。
  `CREATE INDEX idx_execution_worktree_retirement ON executions(workspace_phase,state,id) WHERE workspace_phase IN ('PENDING','ACTIVE')`
- `ix_exec_project_actor`：按项目和执行主体查询状态历史。
  `CREATE INDEX ix_exec_project_actor ON executions(project_id,principal_id,state,leased_at_ms)`
- `ix_exec_reconcile`：扫描等待外部对账的执行。
  `CREATE INDEX ix_exec_reconcile ON executions(project_id,reconciliation_state,ended_at_ms) WHERE reconciliation_state='PENDING'`
- `ix_execution_expiry`：扫描到期活跃执行。
  `CREATE INDEX ix_execution_expiry ON executions(lease_expires_at_ms,id) WHERE state IN ('LEASED','RUNNING')`
- `ix_execution_latest`：任务最近执行按租约时间及栅栏顺序读取。
  `CREATE INDEX ix_execution_latest ON executions(project_id,work_item_id,leased_at_ms DESC,fence DESC)`
- `ix_execution_page`：执行记录按项目修订租约授予时间及标识分页。
  `CREATE INDEX ix_execution_page ON executions(project_id,leased_at_ms,id)`
- `sqlite_autoindex_executions_1`：SQLite 根据主键/UNIQUE 约束自动创建。
- `sqlite_autoindex_executions_2`：SQLite 根据主键/UNIQUE 约束自动创建。
- `sqlite_autoindex_executions_3`：SQLite 根据主键/UNIQUE 约束自动创建。
- `sqlite_autoindex_executions_4`：SQLite 根据主键/UNIQUE 约束自动创建。
- `sqlite_autoindex_executions_5`：SQLite 根据主键/UNIQUE 约束自动创建。
- `sqlite_autoindex_executions_6`：SQLite 根据主键/UNIQUE 约束自动创建。
- `uq_live_attempt`：每个工作项最多一个有效执行。
  `CREATE UNIQUE INDEX uq_live_attempt ON executions(project_id,work_item_id) WHERE state IN ('LEASED','RUNNING')`

## `candidates`

候选提交：每次开发成功形成不可变 epoch 和精确提交，累计贡献者由历史候选及依赖候选递归追溯。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `project_id` | TEXT | 否 | — | 1 | 所属项目 UUID；复合外键明确项目隔离范围。 |
| `work_item_id` | TEXT | 否 | — | 2 | 关联工作项 UUID。 |
| `epoch` | INTEGER | 否 | — | 3 | 工作项不可变候选轮次，正整数。 |
| `sha` | TEXT | 否 | — | — | 不可变候选 Git 完整对象 ID（40/64 位）。 |
| `development_execution_id` | TEXT | 否 | — | — | 生成该候选的开发执行 UUID。 |
| `created_by` | TEXT | 否 | — | — | 创建记录的真实认证主体 UUID。 |
| `created_at_ms` | INTEGER | 否 | — | — | 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
CREATE TABLE candidates (
    -- 字典：project_id — 所属项目 UUID；复合外键明确项目隔离范围。
    project_id TEXT NOT NULL,
    -- 字典：work_item_id — 关联工作项 UUID。
    work_item_id TEXT NOT NULL,
    -- 字典：epoch — 工作项不可变候选轮次，正整数。
    epoch INTEGER NOT NULL CHECK (epoch > 0),
    -- 字典：sha — 不可变候选 Git 完整对象 ID（40/64 位）。
    sha TEXT NOT NULL CHECK (length(sha) IN (40,64)),
    -- 字典：development_execution_id — 生成该候选的开发执行 UUID。
    development_execution_id TEXT NOT NULL,
    -- 字典：created_by — 创建记录的真实认证主体 UUID。
    created_by TEXT NOT NULL REFERENCES principals(id),
    -- 字典：created_at_ms — 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    created_at_ms INTEGER NOT NULL,
    PRIMARY KEY (project_id,work_item_id,epoch),
    UNIQUE (project_id,work_item_id,epoch,sha),
    UNIQUE (project_id,development_execution_id),
    FOREIGN KEY (project_id,work_item_id) REFERENCES work_items(project_id,id),
    FOREIGN KEY (project_id,work_item_id,development_execution_id) REFERENCES executions(project_id,work_item_id,id)
) STRICT;
```

**索引：**
- `sqlite_autoindex_candidates_1`：SQLite 根据主键/UNIQUE 约束自动创建。
- `sqlite_autoindex_candidates_2`：SQLite 根据主键/UNIQUE 约束自动创建。
- `sqlite_autoindex_candidates_3`：SQLite 根据主键/UNIQUE 约束自动创建。

## `resource_reservations`

独占资源占用：旧执行失效后仍占用，直到证据确认安全释放；使用全局规范资源键。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `id` | TEXT | 否 | — | 1 | 独占资源占用 UUID；服务端生成规范小写字符串。 |
| `project_id` | TEXT | 否 | — | — | 所属项目 UUID；复合外键明确项目隔离范围。 |
| `execution_id` | TEXT | 否 | — | — | 关联执行尝试 UUID，不代表调用者拥有该执行。 |
| `resource_key` | TEXT | 否 | — | — | 全局规范排他资源标识；项目私有键含项目命名空间，共享部署目标使用相同规范键。 |
| `reserved_at_ms` | INTEGER | 否 | — | — | 资源占用开始时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |
| `released_at_ms` | INTEGER | 是 | — | — | 确认资源可安全释放时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |
| `release_reason` | TEXT | 是 | — | — | 通过对账确认安全释放的原因。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
CREATE TABLE resource_reservations (
    -- 字典：id — 独占资源占用 UUID；服务端生成规范小写字符串。
    id TEXT PRIMARY KEY,
    -- 字典：project_id — 所属项目 UUID；复合外键明确项目隔离范围。
    project_id TEXT NOT NULL,
    -- 字典：execution_id — 关联执行尝试 UUID，不代表调用者拥有该执行。
    execution_id TEXT NOT NULL,
    -- 字典：resource_key — 全局规范排他资源标识；项目私有键含项目命名空间，共享部署目标使用相同规范键。
    resource_key TEXT NOT NULL,
    -- 字典：reserved_at_ms — 资源占用开始时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    reserved_at_ms INTEGER NOT NULL,
    -- 字典：released_at_ms — 确认资源可安全释放时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    released_at_ms INTEGER,
    -- 字典：release_reason — 通过对账确认安全释放的原因。
    release_reason TEXT,
    FOREIGN KEY (project_id,execution_id) REFERENCES executions(project_id,id),
    UNIQUE (project_id,execution_id,resource_key)
) STRICT;
```

**索引：**
- `sqlite_autoindex_resource_reservations_1`：SQLite 根据主键/UNIQUE 约束自动创建。
- `sqlite_autoindex_resource_reservations_2`：SQLite 根据主键/UNIQUE 约束自动创建。
- `uq_active_resource`：全局相同资源键同时最多一条未释放预约。
  `CREATE UNIQUE INDEX uq_active_resource ON resource_reservations(resource_key) WHERE released_at_ms IS NULL`

## `evidence`

工程证据：绑定候选 epoch/SHA、可信来源及真实核验；Agent 可按授权请求可信 provider 核验，但不可自证或以客户端时间判断新旧。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `id` | TEXT | 否 | — | 1 | 工程证据 UUID；服务端生成规范小写字符串。 |
| `project_id` | TEXT | 否 | — | — | 所属项目 UUID；复合外键明确项目隔离范围。 |
| `work_item_id` | TEXT | 否 | — | — | 关联工作项 UUID。 |
| `execution_id` | TEXT | 是 | — | — | 关联执行尝试 UUID，不代表调用者拥有该执行。 |
| `candidate_epoch` | INTEGER | 否 | — | — | 候选轮次整数；0=未形成候选，正整数绑定具体 SHA。 |
| `candidate_sha` | TEXT | 是 | — | — | 当前/绑定候选 Git 完整对象 ID（40/64 位）；未产生时可空。 |
| `kind` | TEXT | 否 | — | — | 实体分类；取值见枚举说明及对应 CHECK。 取值：`COMMIT`=候选提交证据；`TEST`=测试证据；`CI`=流水线证据；`LOG`=诊断日志引用；`BUILD`=构建证据；`ARTIFACT`=构建产物证据；`RECONCILIATION`=对账证据；`DELIVERY`=交付结果证据。 |
| `source` | TEXT | 否 | — | — | 证据真实来源类别/标识，只有受信任核验允许通过门禁。 |
| `check_key` | TEXT | 是 | — | — | 验证门禁标识（如 CI 检查名），策略必需检查必须匹配。 |
| `external_ref` | TEXT | 是 | — | — | 外部系统提供的相关引用；不是身份、真实性或成功的证明。 |
| `uri` | TEXT | 是 | — | — | 有界且受授权的证据引用 URI；绝不自动任意下载。 |
| `sha256` | TEXT | 是 | — | — | 证据对象内容 SHA-256（64 位十六进制字符）。 |
| `conclusion` | TEXT | 否 | — | — | 工程证据结论，不等同真实可信 provider 核验或通过门禁。 取值：`PASS`=通过；`FAIL`=不通过；`UNKNOWN`=结果未知，不能视为成功；`INFO`=仅信息性。 |
| `metadata_json` | TEXT | 否 | — | — | 有界脱敏 JSON 对象：可附可信来源相关结构信息，不藏关键业务状态。 |
| `verification` | TEXT | 否 | — | — | REPORTED 是报告事实；VERIFIED 必须由服务端受信核验佐证精确候选及来源，不接受 Agent 自证；仅当前合规证据计入门禁。 取值：`REPORTED`=已报告，可信来源未核验；`VERIFIED`=可信来源已核验；`REJECTED`=核验拒绝。 |
| `source_check_ref` | TEXT | 是 | — | — | 可信来源核验凭证引用，不以客户端自报代替服务端验证。 |
| `provider_subject` | TEXT | 是 | — | — | 可信提供方稳定检查对象标识；含仓库、工作流/检查等规范全路径。 |
| `provider_revision` | INTEGER | 是 | — | — | 由可信提供方核验的单调检查版本序号（非客户端提交时刻）。 |
| `verified_by` | TEXT | 是 | — | — | 真实授权核验请求主体 UUID；可为独立 VERIFIER 或新流程获准请求受信 provider 核验的 Agent，仍必须有真实来源证据。 |
| `verified_at_ms` | INTEGER | 是 | — | — | 证据来源独立核验时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |
| `created_by` | TEXT | 否 | — | — | 创建记录的真实认证主体 UUID。 |
| `created_at_ms` | INTEGER | 否 | — | — | 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
CREATE TABLE evidence (
    -- 字典：id — 工程证据 UUID；服务端生成规范小写字符串。
    id TEXT PRIMARY KEY,
    -- 字典：project_id — 所属项目 UUID；复合外键明确项目隔离范围。
    project_id TEXT NOT NULL,
    -- 字典：work_item_id — 关联工作项 UUID。
    work_item_id TEXT NOT NULL,
    -- 字典：execution_id — 关联执行尝试 UUID，不代表调用者拥有该执行。
    execution_id TEXT,
    -- 字典：candidate_epoch — 候选轮次整数；0=未形成候选，正整数绑定具体 SHA。
    candidate_epoch INTEGER NOT NULL CHECK (candidate_epoch >= 0),
    -- 字典：candidate_sha — 当前/绑定候选 Git 完整对象 ID（40/64 位）；未产生时可空。
    candidate_sha TEXT CHECK (length(candidate_sha) IN (40,64)),
    -- 字典：kind — 实体分类；取值见枚举说明及对应 CHECK。
    kind TEXT NOT NULL CHECK (kind IN ('COMMIT','TEST','CI','LOG','BUILD','ARTIFACT','RECONCILIATION','DELIVERY')),
    -- 字典：source — 证据真实来源类别/标识，只有受信任核验允许通过门禁。
    source TEXT NOT NULL,
    -- 字典：check_key — 验证门禁标识（如 CI 检查名），策略必需检查必须匹配。
    check_key TEXT,
    -- 字典：external_ref — 外部系统提供的相关引用；不是身份、真实性或成功的证明。
    external_ref TEXT,
    -- 字典：uri — 有界且受授权的证据引用 URI；绝不自动任意下载。
    uri TEXT,
    -- 字典：sha256 — 证据对象内容 SHA-256（64 位十六进制字符）。
    sha256 TEXT CHECK (length(sha256)=64),
    -- 字典：conclusion — 工程证据结论，不表示自身已经独立核验。
    conclusion TEXT NOT NULL CHECK (conclusion IN ('PASS','FAIL','UNKNOWN','INFO')),
    -- 字典：metadata_json — 有界脱敏 JSON 对象：可附可信来源相关结构信息，不藏关键业务状态。
    metadata_json TEXT NOT NULL CHECK (json_valid(metadata_json) AND json_type(metadata_json)='object'),
    -- 字典：verification — 证据来源核验状态，门禁只接纳合规已核验结果。
    verification TEXT NOT NULL CHECK (verification IN ('REPORTED','VERIFIED','REJECTED')),
    -- 字典：source_check_ref — 可信系统/独立验证者核验凭证引用。
    source_check_ref TEXT,
    -- 字典：provider_subject — 可信提供方稳定检查对象标识；含仓库、工作流/检查等规范全路径。
    provider_subject TEXT,
    -- 字典：provider_revision — 由可信提供方核验的单调检查版本序号（非客户端提交时刻）。
    provider_revision INTEGER CHECK (provider_revision >= 0),
    -- 字典：verified_by — 来源核验的真实授权主体 UUID。
    verified_by TEXT REFERENCES principals(id),
    -- 字典：verified_at_ms — 证据来源独立核验时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    verified_at_ms INTEGER,
    -- 字典：created_by — 创建记录的真实认证主体 UUID。
    created_by TEXT NOT NULL REFERENCES principals(id),
    -- 字典：created_at_ms — 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    created_at_ms INTEGER NOT NULL,
    UNIQUE (project_id,id),
    UNIQUE (project_id,work_item_id,id),
    FOREIGN KEY (project_id,work_item_id) REFERENCES work_items(project_id,id),
    FOREIGN KEY (project_id,work_item_id,execution_id) REFERENCES executions(project_id,work_item_id,id),
    FOREIGN KEY (project_id,work_item_id,candidate_epoch,candidate_sha) REFERENCES candidates(project_id,work_item_id,epoch,sha),
    CHECK ((candidate_epoch=0 AND candidate_sha IS NULL) OR (candidate_epoch>0 AND candidate_sha IS NOT NULL)),
    CHECK (kind IN ('LOG','RECONCILIATION') OR candidate_sha IS NOT NULL),
    CHECK (verification='REPORTED' OR (verified_by IS NOT NULL AND verified_at_ms IS NOT NULL AND source_check_ref IS NOT NULL)),
    CHECK ((provider_subject IS NULL) = (provider_revision IS NULL))
) STRICT;
```

**索引：**
- `ix_evidence_execution`：按执行查询证据历史。
  `CREATE INDEX ix_evidence_execution ON evidence(project_id,execution_id,created_at_ms,id)`
- `ix_evidence_gate`：寻找精确候选、门禁来源及可信版本的证据。
  `CREATE INDEX ix_evidence_gate ON evidence(project_id,work_item_id,candidate_epoch,candidate_sha,kind,check_key,verification,provider_subject,provider_revision,id)`
- `ix_evidence_page`：证据按项目创建时间与标识分页。
  `CREATE INDEX ix_evidence_page ON evidence(project_id,created_at_ms,id)`
- `sqlite_autoindex_evidence_1`：SQLite 根据主键/UNIQUE 约束自动创建。
- `sqlite_autoindex_evidence_2`：SQLite 根据主键/UNIQUE 约束自动创建。
- `sqlite_autoindex_evidence_3`：SQLite 根据主键/UNIQUE 约束自动创建。

## `evidence_provider_heads`

证据提供方水位：按候选及检查来源持久化独立可信最新版本，旧结果不得覆盖新失败。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `project_id` | TEXT | 否 | — | 1 | 所属项目 UUID；复合外键明确项目隔离范围。 |
| `work_item_id` | TEXT | 否 | — | 2 | 关联工作项 UUID。 |
| `candidate_epoch` | INTEGER | 否 | — | 3 | 候选轮次整数；0=未形成候选，正整数绑定具体 SHA。 |
| `candidate_sha` | TEXT | 否 | — | 4 | 当前/绑定候选 Git 完整对象 ID（40/64 位）；未产生时可空。 |
| `kind` | TEXT | 否 | — | 5 | 实体分类；取值见枚举说明及对应 CHECK。 取值：`COMMIT`=候选提交证据；`TEST`=测试证据；`CI`=流水线证据；`BUILD`=构建证据；`ARTIFACT`=构建产物证据。 |
| `source` | TEXT | 否 | — | 6 | 证据真实来源类别/标识，只有受信任核验允许通过门禁。 |
| `check_key` | TEXT | 否 | — | 7 | 验证门禁标识（如 CI 检查名），策略必需检查必须匹配。 |
| `provider_subject` | TEXT | 否 | — | 8 | 可信提供方稳定检查对象标识；含仓库、工作流/检查等规范全路径。 |
| `provider_revision` | INTEGER | 否 | — | — | 由可信提供方核验的单调检查版本序号（非客户端提交时刻）。 |
| `conclusion` | TEXT | 否 | — | — | 工程证据结论，不表示自身已经独立核验。 取值：`PASS`=通过；`FAIL`=不通过；`UNKNOWN`=结果未知，不能视为成功；`INFO`=仅信息性；`CONFLICT`=同一权威版本出现矛盾结论，禁止通过门禁。 |
| `sha256` | TEXT | 是 | — | — | 证据对象内容 SHA-256（64 位十六进制字符）。 |
| `verified_at_ms` | INTEGER | 否 | — | — | 证据来源独立核验时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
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
```

**索引：**
- `sqlite_autoindex_evidence_provider_heads_1`：SQLite 根据主键/UNIQUE 约束自动创建。

## `reviews`

真实审查记录：绑定候选 SHA、实际审查人、结论及验收逐项证据；身份是否独立由冻结及现行策略决定。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `id` | TEXT | 否 | — | 1 | 独立审查记录 UUID；服务端生成规范小写字符串。 |
| `project_id` | TEXT | 否 | — | — | 所属项目 UUID；复合外键明确项目隔离范围。 |
| `work_item_id` | TEXT | 否 | — | — | 关联工作项 UUID。 |
| `execution_id` | TEXT | 否 | — | — | 关联执行尝试 UUID，不代表调用者拥有该执行。 |
| `candidate_epoch` | INTEGER | 否 | — | — | 候选轮次整数；0=未形成候选，正整数绑定具体 SHA。 |
| `target_sha` | TEXT | 否 | — | — | 审查绑定的精确候选 Git SHA，不接受短 SHA。 |
| `reviewer_id` | TEXT | 否 | — | — | 真实认证审查主体 UUID；按冻结与现行策略显式独立时排除当前/继承开发贡献者，否则允许同一通用 Agent，不能虚构独立身份。 |
| `verdict` | TEXT | 否 | — | — | 审查结论：批准或请求修改。 取值：`APPROVE`=批准本次候选；`REQUEST_CHANGES`=要求修复后复审。 |
| `summary` | TEXT | 否 | — | — | 有界执行或审查摘要，不保存凭据及大段敏感日志。 |
| `criterion_results_json` | TEXT | 否 | — | — | JSON 数组：验收 ID、结论与证据 ID；必须覆盖责任范围。 |
| `created_at_ms` | INTEGER | 否 | — | — | 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
CREATE TABLE reviews (
    -- 字典：id — 独立审查记录 UUID；服务端生成规范小写字符串。
    id TEXT PRIMARY KEY,
    -- 字典：project_id — 所属项目 UUID；复合外键明确项目隔离范围。
    project_id TEXT NOT NULL,
    -- 字典：work_item_id — 关联工作项 UUID。
    work_item_id TEXT NOT NULL,
    -- 字典：execution_id — 关联执行尝试 UUID，不代表调用者拥有该执行。
    execution_id TEXT NOT NULL,
    -- 字典：candidate_epoch — 候选轮次整数；0=未形成候选，正整数绑定具体 SHA。
    candidate_epoch INTEGER NOT NULL CHECK (candidate_epoch > 0),
    -- 字典：target_sha — 审查绑定的精确候选 Git SHA，不接受短 SHA。
    target_sha TEXT NOT NULL CHECK (length(target_sha) IN (40,64)),
    -- 字典：reviewer_id — 实际独立审查主体 UUID，不可为当前或继承贡献者。
    reviewer_id TEXT NOT NULL REFERENCES principals(id),
    -- 字典：verdict — 审查结论：批准或请求修改。
    verdict TEXT NOT NULL CHECK (verdict IN ('APPROVE','REQUEST_CHANGES')),
    -- 字典：summary — 有界执行或审查摘要，不保存凭据及大段敏感日志。
    summary TEXT NOT NULL,
    -- 字典：criterion_results_json — JSON 数组：验收 ID、结论与证据 ID；必须覆盖责任范围。
    criterion_results_json TEXT NOT NULL CHECK (json_valid(criterion_results_json) AND json_type(criterion_results_json)='array'),
    -- 字典：created_at_ms — 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    created_at_ms INTEGER NOT NULL,
    UNIQUE (project_id,id),
    UNIQUE (project_id,work_item_id,id),
    UNIQUE (project_id,execution_id),
    FOREIGN KEY (project_id,work_item_id,execution_id) REFERENCES executions(project_id,work_item_id,id),
    FOREIGN KEY (project_id,work_item_id,candidate_epoch,target_sha) REFERENCES candidates(project_id,work_item_id,epoch,sha)
) STRICT;
```

**索引：**
- `ix_review_gate`：按候选和实际审查主体筛查结论，独立性由策略层校验。
  `CREATE INDEX ix_review_gate ON reviews(project_id,work_item_id,candidate_epoch,target_sha,reviewer_id,verdict)`
- `ix_review_page`：审查按项目创建时间与标识分页。
  `CREATE INDEX ix_review_page ON reviews(project_id,created_at_ms,id)`
- `sqlite_autoindex_reviews_1`：SQLite 根据主键/UNIQUE 约束自动创建。
- `sqlite_autoindex_reviews_2`：SQLite 根据主键/UNIQUE 约束自动创建。
- `sqlite_autoindex_reviews_3`：SQLite 根据主键/UNIQUE 约束自动创建。
- `sqlite_autoindex_reviews_4`：SQLite 根据主键/UNIQUE 约束自动创建。

## `findings`

审查缺陷：稳定指纹、级别及实际复审关闭凭证；独立性按策略校验。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `id` | TEXT | 否 | — | 1 | 审查缺陷 UUID；服务端生成规范小写字符串。 |
| `project_id` | TEXT | 否 | — | — | 所属项目 UUID；复合外键明确项目隔离范围。 |
| `work_item_id` | TEXT | 否 | — | — | 关联工作项 UUID。 |
| `origin_review_id` | TEXT | 否 | — | — | 首次报告该缺陷的 Review UUID。 |
| `severity` | TEXT | 否 | — | — | 缺陷严重程度；按冻结及现行策略阻断级别决定是否阻断交付。 取值：`BLOCKER`=阻断级；`HIGH`=高；`MEDIUM`=中；`LOW`=低；`INFO`=仅信息性。 |
| `fingerprint` | TEXT | 否 | — | — | 稳定缺陷指纹，同任务未关闭相同指纹不可重复。 |
| `location` | TEXT | 是 | — | — | 可定位的代码路径/行号等缺陷位置，可为空。 |
| `description` | TEXT | 否 | — | — | 缺陷业务描述及影响，有界文本。 |
| `reproduction` | TEXT | 是 | — | — | 缺陷复现条件或步骤，有界文本。 |
| `status` | TEXT | 否 | — | — | 缺陷未关闭或真实复审已关闭；复审独立性按明确策略执行。 取值：`OPEN`=尚未解决；`RESOLVED`=已解决。 |
| `resolution_review_id` | TEXT | 是 | — | — | 确认修复的真实复审 UUID；须在较新候选验证，不伪造身份。 |
| `resolution_sha` | TEXT | 是 | — | — | 实际复审验证的修复候选完整 Git SHA；不继承旧候选批准。 |
| `created_at_ms` | INTEGER | 否 | — | — | 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |
| `resolved_at_ms` | INTEGER | 是 | — | — | 缺陷/决策完成解决时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
CREATE TABLE findings (
    -- 字典：id — 审查缺陷 UUID；服务端生成规范小写字符串。
    id TEXT PRIMARY KEY,
    -- 字典：project_id — 所属项目 UUID；复合外键明确项目隔离范围。
    project_id TEXT NOT NULL,
    -- 字典：work_item_id — 关联工作项 UUID。
    work_item_id TEXT NOT NULL,
    -- 字典：origin_review_id — 首次报告该缺陷的 Review UUID。
    origin_review_id TEXT NOT NULL,
    -- 字典：severity — 缺陷严重程度；阻断级别由冻结策略决定。
    severity TEXT NOT NULL CHECK (severity IN ('BLOCKER','HIGH','MEDIUM','LOW','INFO')),
    -- 字典：fingerprint — 稳定缺陷指纹，同任务未关闭相同指纹不可重复。
    fingerprint TEXT NOT NULL,
    -- 字典：location — 可定位的代码路径/行号等缺陷位置，可为空。
    location TEXT,
    -- 字典：description — 缺陷业务描述及影响，有界文本。
    description TEXT NOT NULL,
    -- 字典：reproduction — 缺陷复现条件或步骤，有界文本。
    reproduction TEXT,
    -- 字典：status — 缺陷是否待关闭或独立复审已关闭。
    status TEXT NOT NULL CHECK (status IN ('OPEN','RESOLVED')),
    -- 字典：resolution_review_id — 确认修复的独立复审 UUID。
    resolution_review_id TEXT,
    -- 字典：resolution_sha — 独立复审验证通过的修复候选完整 Git SHA。
    resolution_sha TEXT CHECK (length(resolution_sha) IN (40,64)),
    -- 字典：created_at_ms — 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    created_at_ms INTEGER NOT NULL,
    -- 字典：resolved_at_ms — 缺陷/决策完成解决时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    resolved_at_ms INTEGER,
    UNIQUE (project_id,work_item_id,id),
    FOREIGN KEY (project_id,work_item_id,origin_review_id) REFERENCES reviews(project_id,work_item_id,id),
    FOREIGN KEY (project_id,work_item_id,resolution_review_id) REFERENCES reviews(project_id,work_item_id,id),
    CHECK ((status='RESOLVED' AND resolution_review_id IS NOT NULL AND resolution_sha IS NOT NULL AND resolved_at_ms IS NOT NULL)
        OR (status='OPEN' AND resolution_review_id IS NULL AND resolution_sha IS NULL AND resolved_at_ms IS NULL))
) STRICT;
```

**索引：**
- `ix_finding_page`：缺陷按项目创建时间与标识分页。
  `CREATE INDEX ix_finding_page ON findings(project_id,created_at_ms,id)`
- `ix_finding_status`：按工作项、状态、严重度筛选缺陷。
  `CREATE INDEX ix_finding_status ON findings(project_id,work_item_id,status,severity,id)`
- `sqlite_autoindex_findings_1`：SQLite 根据主键/UNIQUE 约束自动创建。
- `sqlite_autoindex_findings_2`：SQLite 根据主键/UNIQUE 约束自动创建。
- `uq_open_finding`：同一工作项相同缺陷指纹只能有一个未关闭项。
  `CREATE UNIQUE INDEX uq_open_finding ON findings(project_id,work_item_id,fingerprint) WHERE status='OPEN'`

## `review_finding_links`

审查与缺陷关系：本次报告或关闭哪条缺陷，保留重复报告历史。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `project_id` | TEXT | 否 | — | 1 | 所属项目 UUID；复合外键明确项目隔离范围。 |
| `work_item_id` | TEXT | 否 | — | — | 关联工作项 UUID。 |
| `review_id` | TEXT | 否 | — | 2 | 关联审查 UUID。 |
| `finding_id` | TEXT | 否 | — | 3 | 关联缺陷 UUID。 |
| `relation` | TEXT | 否 | — | 4 | 审查报告或确认解决该缺陷的关系类别。 取值：`REPORTED`=已报告，可信来源未核验；`RESOLVED`=已解决。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
CREATE TABLE review_finding_links (
    -- 字典：project_id — 所属项目 UUID；复合外键明确项目隔离范围。
    project_id TEXT NOT NULL,
    -- 字典：work_item_id — 关联工作项 UUID。
    work_item_id TEXT NOT NULL,
    -- 字典：review_id — 关联审查 UUID。
    review_id TEXT NOT NULL,
    -- 字典：finding_id — 关联缺陷 UUID。
    finding_id TEXT NOT NULL,
    -- 字典：relation — 审查报告或确认解决该缺陷的关系类别。
    relation TEXT NOT NULL CHECK (relation IN ('REPORTED','RESOLVED')),
    PRIMARY KEY (project_id,review_id,finding_id,relation),
    FOREIGN KEY (project_id,work_item_id,review_id) REFERENCES reviews(project_id,work_item_id,id),
    FOREIGN KEY (project_id,work_item_id,finding_id) REFERENCES findings(project_id,work_item_id,id)
) STRICT;
```

**索引：**
- `sqlite_autoindex_review_finding_links_1`：SQLite 根据主键/UNIQUE 约束自动创建。

## `review_evidence`

审查证据关系：本次审查引用的同项目、同任务证据。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `project_id` | TEXT | 否 | — | 1 | 所属项目 UUID；复合外键明确项目隔离范围。 |
| `work_item_id` | TEXT | 否 | — | — | 关联工作项 UUID。 |
| `review_id` | TEXT | 否 | — | 2 | 关联审查 UUID。 |
| `evidence_id` | TEXT | 否 | — | 3 | 关联工程证据 UUID。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
CREATE TABLE review_evidence (
    -- 字典：project_id — 所属项目 UUID；复合外键明确项目隔离范围。
    project_id TEXT NOT NULL,
    -- 字典：work_item_id — 关联工作项 UUID。
    work_item_id TEXT NOT NULL,
    -- 字典：review_id — 关联审查 UUID。
    review_id TEXT NOT NULL,
    -- 字典：evidence_id — 关联工程证据 UUID。
    evidence_id TEXT NOT NULL,
    PRIMARY KEY (project_id,review_id,evidence_id),
    FOREIGN KEY (project_id,work_item_id,review_id) REFERENCES reviews(project_id,work_item_id,id),
    FOREIGN KEY (project_id,work_item_id,evidence_id) REFERENCES evidence(project_id,work_item_id,id)
) STRICT;
```

**索引：**
- `sqlite_autoindex_review_evidence_1`：SQLite 根据主键/UNIQUE 约束自动创建。

## `decisions`

人工决策：执行期间需要用户回答的结构化问题及结论。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `id` | TEXT | 否 | — | 1 | 人工决策 UUID；服务端生成规范小写字符串。 |
| `project_id` | TEXT | 否 | — | — | 所属项目 UUID；复合外键明确项目隔离范围。 |
| `run_id` | TEXT | 否 | — | — | 冻结运行轮次 UUID。 |
| `work_item_id` | TEXT | 否 | — | — | 关联工作项 UUID。 |
| `execution_id` | TEXT | 否 | — | — | 关联执行尝试 UUID，不代表调用者拥有该执行。 |
| `question` | TEXT | 否 | — | — | 需要人工决策的具体问题。 |
| `options_json` | TEXT | 否 | — | — | JSON 数组：可选择的稳定 option ID 和中文标签/展示名称。 |
| `allow_free_text` | INTEGER | 否 | — | — | 是否允许自由回答，0=不允许、1=允许。 |
| `state` | TEXT | 否 | — | — | 实体当前状态；含义与可达转移由该表枚举及领域状态机规定。 取值：`OPEN`=尚未解决；`RESOLVED`=已解决；`CANCELLED`=已取消，不计为完成。 |
| `response_json` | TEXT | 是 | — | — | 结构化决策回答，选项与自由文本二选一。 |
| `requested_by` | TEXT | 否 | — | — | 发起人工决策的真实主体 UUID。 |
| `resolved_by` | TEXT | 是 | — | — | 作出决策的授权主体 UUID。 |
| `revision` | INTEGER | 否 | — | — | 乐观并发修订号，正整数，更新用 expected_revision CAS，与内容版本不同。 |
| `created_at_ms` | INTEGER | 否 | — | — | 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |
| `resolved_at_ms` | INTEGER | 是 | — | — | 缺陷/决策完成解决时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
CREATE TABLE decisions (
    -- 字典：id — 人工决策 UUID；服务端生成规范小写字符串。
    id TEXT PRIMARY KEY,
    -- 字典：project_id — 所属项目 UUID；复合外键明确项目隔离范围。
    project_id TEXT NOT NULL,
    -- 字典：run_id — 冻结运行轮次 UUID。
    run_id TEXT NOT NULL,
    -- 字典：work_item_id — 关联工作项 UUID。
    work_item_id TEXT NOT NULL,
    -- 字典：execution_id — 关联执行尝试 UUID，不代表调用者拥有该执行。
    execution_id TEXT NOT NULL,
    -- 字典：question — 需要人工决策的具体问题。
    question TEXT NOT NULL,
    -- 字典：options_json — JSON 数组：可选择的稳定 option ID 和中文标签/展示名称。
    options_json TEXT NOT NULL CHECK (json_valid(options_json) AND json_type(options_json)='array'),
    -- 字典：allow_free_text — 是否允许自由回答，0=不允许、1=允许。
    allow_free_text INTEGER NOT NULL CHECK (allow_free_text IN (0,1)),
    -- 字典：state — 实体当前状态；含义与可达转移由该表枚举及领域状态机规定。
    state TEXT NOT NULL CHECK (state IN ('OPEN','RESOLVED','CANCELLED')),
    -- 字典：response_json — 结构化决策回答，选项与自由文本二选一。
    response_json TEXT CHECK (json_valid(response_json)),
    -- 字典：requested_by — 发起人工决策的真实主体 UUID。
    requested_by TEXT NOT NULL REFERENCES principals(id),
    -- 字典：resolved_by — 作出决策的授权主体 UUID。
    resolved_by TEXT REFERENCES principals(id),
    -- 字典：revision — 乐观并发修订号，正整数，更新用 expected_revision CAS，与内容版本不同。
    revision INTEGER NOT NULL CHECK (revision >= 1),
    -- 字典：created_at_ms — 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    created_at_ms INTEGER NOT NULL,
    -- 字典：resolved_at_ms — 缺陷/决策完成解决时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    resolved_at_ms INTEGER,
    UNIQUE (project_id,id),
    UNIQUE (project_id,execution_id),
    FOREIGN KEY (project_id,run_id,work_item_id) REFERENCES work_items(project_id,run_id,id),
    FOREIGN KEY (project_id,work_item_id,execution_id) REFERENCES executions(project_id,work_item_id,id),
    CHECK (state<>'RESOLVED' OR (response_json IS NOT NULL AND resolved_by IS NOT NULL AND resolved_at_ms IS NOT NULL))
) STRICT;
```

**索引：**
- `ix_decision_page`：决策按项目创建时间与标识分页。
  `CREATE INDEX ix_decision_page ON decisions(project_id,created_at_ms,id)`
- `ix_decision_run`：按运行和决策状态分页。
  `CREATE INDEX ix_decision_run ON decisions(project_id,run_id,state,created_at_ms,id)`
- `sqlite_autoindex_decisions_1`：SQLite 根据主键/UNIQUE 约束自动创建。
- `sqlite_autoindex_decisions_2`：SQLite 根据主键/UNIQUE 约束自动创建。
- `sqlite_autoindex_decisions_3`：SQLite 根据主键/UNIQUE 约束自动创建。
- `uq_open_decision`：同一工作项最多一个开放人工决策。
  `CREATE UNIQUE INDEX uq_open_decision ON decisions(project_id,work_item_id) WHERE state='OPEN'`

## `deliveries`

交付意图与确认：仅唯一 anchor，授权冻结目标提交，确认前重核最新门禁。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `id` | TEXT | 否 | — | 1 | 交付意图与确认 UUID；服务端生成规范小写字符串。 |
| `project_id` | TEXT | 否 | — | — | 所属项目 UUID；复合外键明确项目隔离范围。 |
| `run_id` | TEXT | 否 | — | — | 冻结运行轮次 UUID。 |
| `work_item_id` | TEXT | 否 | — | — | 关联工作项 UUID。 |
| `candidate_epoch` | INTEGER | 否 | — | — | 候选轮次整数；0=未形成候选，正整数绑定具体 SHA。 |
| `candidate_sha` | TEXT | 否 | — | — | 当前/绑定候选 Git 完整对象 ID（40/64 位）；未产生时可空。 |
| `target_ref` | TEXT | 否 | — | — | Git 完整目标引用，注册项目时确定；交付严格匹配。 |
| `expected_target_sha` | TEXT | 否 | — | — | 授权时预期目标 Git 引用的完整 SHA，后续重核 CAS 条件。 |
| `mode` | TEXT | 否 | — | — | 交付方式，人工认可、可信合并或可信发布；区别于实际结果。 取值：`MANUAL_ACCEPT`=人工认可，不宣称合并发布；`VERIFIED_MERGE`=可信 Git 合并；`VERIFIED_RELEASE`=可信正式发布。 |
| `state` | TEXT | 否 | — | — | 实体当前状态；含义与可达转移由该表枚举及领域状态机规定。 取值：`AUTHORIZED`=交付已授权；`IN_FLIGHT`=外部操作进行中；`UNKNOWN`=结果未知，不能视为成功；`ACCEPTED`=满足交付门禁后确认；`FAILED`=该次操作失败；`CANCELLED`=已取消，不计为完成。 |
| `authorized_by` | TEXT | 否 | — | — | 显式授权交付的真实 OWNER UUID。 |
| `confirmed_by` | TEXT | 是 | — | — | 根据可信结果完成合法确认的主体 UUID。 |
| `external_ref` | TEXT | 是 | — | — | 外部系统提供的相关引用；不是身份、真实性或成功的证明。 |
| `observed_sha` | TEXT | 是 | — | — | 可信目标系统实际观测的完整 SHA；不等同候选已验收。 |
| `reason` | TEXT | 否 | — | — | 授权、失败或其他操作原因，结构化记录事实。 |
| `revision` | INTEGER | 否 | — | — | 乐观并发修订号，正整数，更新用 expected_revision CAS，与内容版本不同。 |
| `created_at_ms` | INTEGER | 否 | — | — | 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |
| `updated_at_ms` | INTEGER | 否 | — | — | 记录最后更新时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |
| `ended_at_ms` | INTEGER | 是 | — | — | 运行/任务/执行/交付进入终态时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
CREATE TABLE deliveries (
    -- 字典：id — 交付意图与确认 UUID；服务端生成规范小写字符串。
    id TEXT PRIMARY KEY,
    -- 字典：project_id — 所属项目 UUID；复合外键明确项目隔离范围。
    project_id TEXT NOT NULL,
    -- 字典：run_id — 冻结运行轮次 UUID。
    run_id TEXT NOT NULL,
    -- 字典：work_item_id — 关联工作项 UUID。
    work_item_id TEXT NOT NULL,
    -- 字典：candidate_epoch — 候选轮次整数；0=未形成候选，正整数绑定具体 SHA。
    candidate_epoch INTEGER NOT NULL CHECK (candidate_epoch > 0),
    -- 字典：candidate_sha — 当前/绑定候选 Git 完整对象 ID（40/64 位）；未产生时可空。
    candidate_sha TEXT NOT NULL CHECK (length(candidate_sha) IN (40,64)),
    -- 字典：target_ref — Git 完整目标引用，注册项目时确定；交付严格匹配。
    target_ref TEXT NOT NULL,
    -- 字典：expected_target_sha — 授权时预期目标 Git 引用的完整 SHA，后续重核 CAS 条件。
    expected_target_sha TEXT NOT NULL CHECK (length(expected_target_sha) IN (40,64)),
    -- 字典：mode — 交付方式，人工认可、可信合并或可信发布；区别于实际结果。
    mode TEXT NOT NULL CHECK (mode IN ('MANUAL_ACCEPT','VERIFIED_MERGE','VERIFIED_RELEASE')),
    -- 字典：state — 实体当前状态；含义与可达转移由该表枚举及领域状态机规定。
    state TEXT NOT NULL CHECK (state IN ('AUTHORIZED','IN_FLIGHT','UNKNOWN','ACCEPTED','FAILED','CANCELLED')),
    -- 字典：authorized_by — 显式授权交付的真实 OWNER UUID。
    authorized_by TEXT NOT NULL REFERENCES principals(id),
    -- 字典：confirmed_by — 根据可信结果完成合法确认的主体 UUID。
    confirmed_by TEXT REFERENCES principals(id),
    -- 字典：external_ref — 外部系统提供的相关引用；不是身份、真实性或成功的证明。
    external_ref TEXT,
    -- 字典：observed_sha — 可信目标系统实际观测的完整 SHA；不等同候选已验收。
    observed_sha TEXT CHECK (length(observed_sha) IN (40,64)),
    -- 字典：reason — 授权、失败或其他操作原因，结构化记录事实。
    reason TEXT NOT NULL,
    -- 字典：revision — 乐观并发修订号，正整数，更新用 expected_revision CAS，与内容版本不同。
    revision INTEGER NOT NULL CHECK (revision >= 1),
    -- 字典：created_at_ms — 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    created_at_ms INTEGER NOT NULL,
    -- 字典：updated_at_ms — 记录最后更新时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    updated_at_ms INTEGER NOT NULL,
    -- 字典：ended_at_ms — 运行/任务/执行/交付进入终态时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    ended_at_ms INTEGER,
    UNIQUE (project_id,id),
    UNIQUE (project_id,work_item_id,id),
    FOREIGN KEY (project_id,run_id,work_item_id) REFERENCES work_items(project_id,run_id,id),
    FOREIGN KEY (project_id,work_item_id,candidate_epoch,candidate_sha) REFERENCES candidates(project_id,work_item_id,epoch,sha),
    CHECK ((state IN ('ACCEPTED','FAILED','CANCELLED')) = (ended_at_ms IS NOT NULL)),
    CHECK (state<>'ACCEPTED' OR confirmed_by IS NOT NULL)
) STRICT;
```

**索引：**
- `ix_delivery_page`：交付按项目、运行、创建时间与标识分页。
  `CREATE INDEX ix_delivery_page ON deliveries(project_id,run_id,created_at_ms,id)`
- `sqlite_autoindex_deliveries_1`：SQLite 根据主键/UNIQUE 约束自动创建。
- `sqlite_autoindex_deliveries_2`：SQLite 根据主键/UNIQUE 约束自动创建。
- `sqlite_autoindex_deliveries_3`：SQLite 根据主键/UNIQUE 约束自动创建。
- `uq_accepted_delivery`：同一运行最多一次确认验收交付。
  `CREATE UNIQUE INDEX uq_accepted_delivery ON deliveries(project_id,run_id) WHERE state='ACCEPTED'`
- `uq_open_delivery`：同一运行最多一个未穷尽交付意图。
  `CREATE UNIQUE INDEX uq_open_delivery ON deliveries(project_id,run_id) WHERE state IN ('AUTHORIZED','IN_FLIGHT','UNKNOWN')`

## `delivery_evidence`

交付证据关系：证明实际交付结果及其来源。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `project_id` | TEXT | 否 | — | 1 | 所属项目 UUID；复合外键明确项目隔离范围。 |
| `work_item_id` | TEXT | 否 | — | — | 关联工作项 UUID。 |
| `delivery_id` | TEXT | 否 | — | 2 | 关联交付意图 UUID。 |
| `evidence_id` | TEXT | 否 | — | 3 | 关联工程证据 UUID。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
CREATE TABLE delivery_evidence (
    -- 字典：project_id — 所属项目 UUID；复合外键明确项目隔离范围。
    project_id TEXT NOT NULL,
    -- 字典：work_item_id — 关联工作项 UUID。
    work_item_id TEXT NOT NULL,
    -- 字典：delivery_id — 关联交付意图 UUID。
    delivery_id TEXT NOT NULL,
    -- 字典：evidence_id — 关联工程证据 UUID。
    evidence_id TEXT NOT NULL,
    PRIMARY KEY (project_id,delivery_id,evidence_id),
    FOREIGN KEY (project_id,work_item_id,delivery_id) REFERENCES deliveries(project_id,work_item_id,id),
    FOREIGN KEY (project_id,work_item_id,evidence_id) REFERENCES evidence(project_id,work_item_id,id)
) STRICT;
```

**索引：**
- `sqlite_autoindex_delivery_evidence_1`：SQLite 根据主键/UNIQUE 约束自动创建。

## `external_operations`

外部副作用意图：记录操作唯一键、状态与远端结果，未知结果必须对账。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `id` | TEXT | 否 | — | 1 | 外部副作用意图 UUID；服务端生成规范小写字符串。 |
| `project_id` | TEXT | 否 | — | — | 所属项目 UUID；复合外键明确项目隔离范围。 |
| `execution_id` | TEXT | 是 | — | — | 关联执行尝试 UUID，不代表调用者拥有该执行。 |
| `delivery_id` | TEXT | 是 | — | — | 关联交付意图 UUID。 |
| `operation_kind` | TEXT | 否 | — | — | 外部副作用操作分类，必须来自受控适配器。 |
| `operation_key` | TEXT | 否 | — | — | 持久且唯一的外部幂等操作键。 |
| `input_digest` | TEXT | 否 | — | — | 规范操作参数 SHA-256 摘要（64 位十六进制字符）。 |
| `state` | TEXT | 否 | — | — | 实体当前状态；含义与可达转移由该表枚举及领域状态机规定。 取值：`INTENDED`=已持久化外部意图；`SENT`=已提交外部系统；`SUCCEEDED`=该次执行成功；`FAILED`=该次操作失败；`UNKNOWN`=结果未知，不能视为成功；`CANCELLED`=已取消，不计为完成。 |
| `provider_ref` | TEXT | 是 | — | — | 外部系统返回的稳定操作引用，用于对账。 |
| `outcome_summary` | TEXT | 是 | — | — | 有界远端结果摘要，未知时不得推认为成功。 |
| `created_by` | TEXT | 否 | — | — | 创建记录的真实认证主体 UUID。 |
| `created_at_ms` | INTEGER | 否 | — | — | 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |
| `updated_at_ms` | INTEGER | 否 | — | — | 记录最后更新时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
CREATE TABLE external_operations (
    -- 字典：id — 外部副作用意图 UUID；服务端生成规范小写字符串。
    id TEXT PRIMARY KEY,
    -- 字典：project_id — 所属项目 UUID；复合外键明确项目隔离范围。
    project_id TEXT NOT NULL,
    -- 字典：execution_id — 关联执行尝试 UUID，不代表调用者拥有该执行。
    execution_id TEXT,
    -- 字典：delivery_id — 关联交付意图 UUID。
    delivery_id TEXT,
    -- 字典：operation_kind — 外部副作用操作分类，必须来自受控适配器。
    operation_kind TEXT NOT NULL,
    -- 字典：operation_key — 持久且唯一的外部幂等操作键。
    operation_key TEXT NOT NULL,
    -- 字典：input_digest — 规范操作参数 SHA-256 摘要（64 位十六进制字符）。
    input_digest TEXT NOT NULL CHECK (length(input_digest)=64),
    -- 字典：state — 实体当前状态；含义与可达转移由该表枚举及领域状态机规定。
    state TEXT NOT NULL CHECK (state IN ('INTENDED','SENT','SUCCEEDED','FAILED','UNKNOWN','CANCELLED')),
    -- 字典：provider_ref — 外部系统返回的稳定操作引用，用于对账。
    provider_ref TEXT,
    -- 字典：outcome_summary — 有界远端结果摘要，未知时不得推认为成功。
    outcome_summary TEXT,
    -- 字典：created_by — 创建记录的真实认证主体 UUID。
    created_by TEXT NOT NULL REFERENCES principals(id),
    -- 字典：created_at_ms — 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    created_at_ms INTEGER NOT NULL,
    -- 字典：updated_at_ms — 记录最后更新时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    updated_at_ms INTEGER NOT NULL,
    UNIQUE (project_id,operation_key),
    FOREIGN KEY (project_id,execution_id) REFERENCES executions(project_id,id),
    FOREIGN KEY (project_id,delivery_id) REFERENCES deliveries(project_id,id),
    CHECK ((execution_id IS NOT NULL) <> (delivery_id IS NOT NULL))
) STRICT;
```

**索引：**
- `ix_external_reconcile`：扫描待发送/已发送/结果未知的远端操作。
  `CREATE INDEX ix_external_reconcile ON external_operations(project_id,state,updated_at_ms,id) WHERE state IN ('INTENDED','SENT','UNKNOWN')`
- `sqlite_autoindex_external_operations_1`：SQLite 根据主键/UNIQUE 约束自动创建。
- `sqlite_autoindex_external_operations_2`：SQLite 根据主键/UNIQUE 约束自动创建。
- `uq_external_delivery_provider_ref`：全局唯一外部交付事实引用，禁止同一提供方实际操作跨交付意图重复认领。
  `CREATE UNIQUE INDEX uq_external_delivery_provider_ref ON external_operations(provider_ref) WHERE delivery_id IS NOT NULL AND provider_ref IS NOT NULL`

## `idempotency_receipts`

幂等回执：同主体、作用域、工具、键与参数摘要绑定原始成功响应。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `principal_id` | TEXT | 否 | — | 1 | 认证主体 UUID，来自受信任注册而非请求自称。 |
| `scope_key` | TEXT | 否 | — | 2 | 幂等作用域；GLOBAL 或实际 project_id。 |
| `project_id` | TEXT | 是 | — | — | 所属项目 UUID；复合外键明确项目隔离范围。 |
| `tool_name` | TEXT | 否 | — | 3 | 稳定 MCP 工具名称，不接受任意 SQL/状态指令。 |
| `idempotency_key` | TEXT | 否 | — | 4 | 同一次业务意图的客户端幂等键；重试使用同值。 |
| `request_sha256` | TEXT | 否 | — | — | 规范业务请求参数 SHA-256，不含传输 ID 与易变时刻。 |
| `result_json` | TEXT | 否 | — | — | 已提交业务响应的 JSON 对象，用于丢包重放。 |
| `created_at_ms` | INTEGER | 否 | — | — | 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |
| `purge_after_ms` | INTEGER | 是 | — | — | 幂等回执允许清理时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
CREATE TABLE idempotency_receipts (
    -- 字典：principal_id — 认证主体 UUID，来自受信任注册而非请求自称。
    principal_id TEXT NOT NULL REFERENCES principals(id),
    -- 字典：scope_key — 幂等作用域；GLOBAL 或实际 project_id。
    scope_key TEXT NOT NULL,
    -- 字典：project_id — 所属项目 UUID；复合外键明确项目隔离范围。
    project_id TEXT REFERENCES projects(id),
    -- 字典：tool_name — 稳定 MCP 工具名称，不接受任意 SQL/状态指令。
    tool_name TEXT NOT NULL,
    -- 字典：idempotency_key — 同一次业务意图的客户端幂等键；重试使用同值。
    idempotency_key TEXT NOT NULL,
    -- 字典：request_sha256 — 规范业务请求参数 SHA-256，不含传输 ID 与易变时刻。
    request_sha256 TEXT NOT NULL CHECK (length(request_sha256)=64),
    -- 字典：result_json — 已提交业务响应的 JSON 对象，用于丢包重放。
    result_json TEXT NOT NULL CHECK (json_valid(result_json) AND json_type(result_json)='object'),
    -- 字典：created_at_ms — 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    created_at_ms INTEGER NOT NULL,
    -- 字典：purge_after_ms — 幂等回执允许清理时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    purge_after_ms INTEGER,
    PRIMARY KEY (principal_id,scope_key,tool_name,idempotency_key),
    CHECK ((project_id IS NULL AND scope_key='GLOBAL') OR (project_id IS NOT NULL AND scope_key=project_id))
) STRICT;
```

**索引：**
- `ix_receipt_purge`：枚举可到期幂等回执。
  `CREATE INDEX ix_receipt_purge ON idempotency_receipts(purge_after_ms) WHERE purge_after_ms IS NOT NULL`
- `sqlite_autoindex_idempotency_receipts_1`：SQLite 根据主键/UNIQUE 约束自动创建。

## `audit_events`

追加审计事实和脱敏元数据，不作事件溯源状态表；显式工作流迁移记录真实旧新策略和阶段转换。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `seq` | INTEGER | 否 | — | 1 | 审计全局自增序号，用于不透明分页和增量读取。 |
| `project_id` | TEXT | 是 | — | — | 所属项目 UUID；复合外键明确项目隔离范围。 |
| `aggregate_type` | TEXT | 否 | — | — | 事件所属业务聚合类别。 |
| `aggregate_id` | TEXT | 否 | — | — | 事件关联聚合标识。 |
| `event_type` | TEXT | 否 | — | — | 真实业务事实类型；WORKFLOW_RUN_MIGRATED 与 WORKFLOW_PHASE_MIGRATED 记录经授权的旧运行迁移，不代表执行或验收完成。 |
| `actor_id` | TEXT | 否 | — | — | 真实触发操作的认证主体 UUID。 |
| `request_id` | TEXT | 否 | — | — | 服务端生成的相关请求标识，便于链路诊断。 |
| `payload_json` | TEXT | 否 | — | — | 脱敏 JSON；流程迁移记录旧新策略版本/摘要、Review 策略、workflow 与实际转换工作项，阶段迁移记录原候选 SHA/epoch 和前后阶段；不含密钥或完整敏感正文。 |
| `occurred_at_ms` | INTEGER | 否 | — | — | 审计事实发生时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
CREATE TABLE audit_events (
    -- 字典：seq — 审计全局自增序号，用于不透明分页和增量读取。
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    -- 字典：project_id — 所属项目 UUID；复合外键明确项目隔离范围。
    project_id TEXT REFERENCES projects(id),
    -- 字典：aggregate_type — 事件所属业务聚合类别。
    aggregate_type TEXT NOT NULL,
    -- 字典：aggregate_id — 事件关联聚合标识。
    aggregate_id TEXT NOT NULL,
    -- 字典：event_type — 发生的明确业务事实类型。
    event_type TEXT NOT NULL,
    -- 字典：actor_id — 真实触发操作的认证主体 UUID。
    actor_id TEXT NOT NULL REFERENCES principals(id),
    -- 字典：request_id — 服务端生成的相关请求标识，便于链路诊断。
    request_id TEXT NOT NULL,
    -- 字典：payload_json — 脱敏审计事件 JSON 对象，不包含密钥、完整敏感正文。
    payload_json TEXT NOT NULL CHECK (json_valid(payload_json) AND json_type(payload_json)='object'),
    -- 字典：occurred_at_ms — 审计事实发生时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    occurred_at_ms INTEGER NOT NULL
) STRICT;
```

**索引：**
- `ix_audit_aggregate`：按聚合读取其审计历史。
  `CREATE INDEX ix_audit_aggregate ON audit_events(project_id,aggregate_type,aggregate_id,seq)`
- `ix_audit_project_seq`：按项目全局序号增量审计。
  `CREATE INDEX ix_audit_project_seq ON audit_events(project_id,seq)`

## `identity_accounts`

本地身份：真人登录名及Argon2id口令摘要，独立角色绑定。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `principal_id` | TEXT | 否 | — | 1 | 认证主体 UUID，来自受信任注册而非请求自称。 |
| `login_name` | TEXT | 否 | — | — | 明确登记的本地登录名。 |
| `password_phc` | TEXT | 否 | — | — | Argon2id加盐口令摘要，禁止回显。 |
| `is_admin` | INTEGER | 否 | — | — | 是否由本机明确登记为独立全局管理员，不继承项目角色。 |
| `enabled` | INTEGER | 否 | 1 | — | 启用标志，0=禁用、1=启用；具体影响由领域规则决定。 |
| `created_at_ms` | INTEGER | 否 | — | — | 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |
| `recovery_digest` | TEXT | 是 | — | — | 本人才持有的一次性高熵恢复凭据的SHA-256摘要；NULL表示尚未本人登记。 |
| `credential_revision` | INTEGER | 否 | 1 | — | 每次真实凭据换入的正整数代次。 |
| `credential_checkpoint` | TEXT | 是 | — | — | 非秘密随机审计检查点，灾备时比对独立可信最新凭据代次，NULL表示未登记。 |
| `restore_locked` | INTEGER | 否 | 0 | — | 备份恢复先锁定原生登录；禁止用旧备份秘密自动复活。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
CREATE TABLE "identity_accounts" (
    -- 字典：principal_id — 认证主体 UUID，来自受信任注册而非请求自称。
    principal_id TEXT PRIMARY KEY REFERENCES principals(id),
    -- 字典：login_name — 明确登记的本地登录名。
    login_name TEXT NOT NULL UNIQUE,
    -- 字典：password_phc — Argon2id加盐口令摘要，禁止回显。
    password_phc TEXT NOT NULL,
    -- 字典：is_admin — 是否由本机明确登记为独立全局管理员，不继承项目角色。
    is_admin INTEGER NOT NULL CHECK(is_admin IN (0,1)),
    -- 字典：enabled — 启用标志，0=禁用、1=启用；具体影响由领域规则决定。
    enabled INTEGER NOT NULL DEFAULT 1 CHECK(enabled IN (0,1)),
    -- 字典：created_at_ms — 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    created_at_ms INTEGER NOT NULL
, recovery_digest TEXT CHECK(recovery_digest IS NULL OR length(recovery_digest)=64), credential_revision INTEGER NOT NULL DEFAULT 1 CHECK(credential_revision>=1), credential_checkpoint TEXT, restore_locked INTEGER NOT NULL DEFAULT 0 CHECK(restore_locked IN (0,1))) STRICT;
```

**索引：**
- `sqlite_autoindex_identity_accounts_1`：SQLite 根据主键/UNIQUE 约束自动创建。
- `sqlite_autoindex_identity_accounts_2`：SQLite 根据主键/UNIQUE 约束自动创建。

## `identity_configuration`

本地身份：唯一固定签发方（singleton 固定1，原生使用不透明令牌摘要，不保存签名密钥）。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `singleton` | INTEGER | 否 | — | 1 | 固定1，唯一内置 issuer 配置；原生令牌不透明，无签名密钥。 |
| `issuer` | TEXT | 否 | — | — | 认证签发方的稳定标识；与 subject 组成真实身份。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
CREATE TABLE "identity_configuration" (
    -- 字典：singleton — 单例常量 1；保证同一数据库所有进程使用相同签名密钥。
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    -- 字典：issuer — 认证签发方的稳定标识；与 subject 组成真实身份。
    issuer TEXT NOT NULL UNIQUE
) STRICT;
```

**索引：**
- `sqlite_autoindex_identity_configuration_1`：SQLite 根据主键/UNIQUE 约束自动创建。

## `identity_admin_events`

本地身份：管理员操作、授权与撤销审计，不含秘密。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `id` | TEXT | 否 | — | 1 | 本地身份 UUID；服务端生成规范小写字符串。 |
| `principal_id` | TEXT | 是 | — | — | 实际通过认证的管理员或邀请/回执绑定的执行主体UUID；非身份事件可为空。 |
| `client_id` | TEXT | 是 | — | — | 事件所涉及客户端的公开标识符；密钥事件记录已登记客户端，不以密钥ID冒充。 |
| `event_name` | TEXT | 否 | — | — | 仅记录明确操作类型。 |
| `created_at_ms` | INTEGER | 否 | — | — | 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。 |
| `credential_checkpoint` | TEXT | 是 | — | — | 非秘密随机审计检查点，灾备时比对独立可信最新凭据代次，NULL表示未登记。 |
| `key_id` | TEXT | 是 | — | — | 密钥变更后的公开UUID（撤销或删除时指被操作的密钥）；不含秘密或摘要。 |
| `previous_key_id` | TEXT | 是 | — | — | 轮换前密钥的公开UUID；非轮换事件为空。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
CREATE TABLE "identity_admin_events" (
    -- 字典：id — 原生OAuth UUID；服务端生成规范小写字符串。
    id TEXT PRIMARY KEY,
    -- 字典：principal_id — 认证主体 UUID，来自受信任注册而非请求自称。
    principal_id TEXT REFERENCES principals(id),
    -- 字典：client_id — 预登记OAuth客户端唯一标识。
    client_id TEXT,
    -- 字典：event_name — 仅记录明确操作类型。
    event_name TEXT NOT NULL,
    -- 字典：created_at_ms — 记录创建时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。
    created_at_ms INTEGER NOT NULL
, credential_checkpoint TEXT, key_id TEXT, previous_key_id TEXT) STRICT;
```

**索引：**
- `sqlite_autoindex_identity_admin_events_1`：SQLite 根据主键/UNIQUE 约束自动创建。

## `identity_login_rate`

本地身份：有界持久登录速率保护（singleton 固定1，限速窗口，无签名密钥）。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `singleton` | INTEGER | 否 | — | 1 | 固定1，持久全局登录限速窗口；不含签名密钥。 |
| `window_sec` | INTEGER | 否 | — | — | 登录限流UTC epoch秒窗口。 |
| `attempt_count` | INTEGER | 否 | — | — | 当前窗口尝试数。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
CREATE TABLE "identity_login_rate" (
    -- 字典：singleton — 单例常量 1；保证同一数据库所有进程使用相同签名密钥。
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    -- 字典：window_sec — 登录限流UTC epoch秒窗口。
    window_sec INTEGER NOT NULL,
    -- 字典：attempt_count — 当前窗口尝试数。
    attempt_count INTEGER NOT NULL CHECK(attempt_count>=0)
) STRICT;
```

**索引：**

## `identity_account_rate`

本地身份：账号摘要对应的短期限速窗口。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `login_digest` | TEXT | 否 | — | 1 | 用于限速的登录名摘要，不存放原始输入。 |
| `window_sec` | INTEGER | 否 | — | — | 登录限流UTC epoch秒窗口。 |
| `attempt_count` | INTEGER | 否 | — | — | 当前窗口尝试数。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
CREATE TABLE "identity_account_rate" (
    -- 字典：login_digest — 用于限速的登录名摘要，不存放原始输入。
    login_digest TEXT PRIMARY KEY,
    -- 字典：window_sec — 登录限流UTC epoch秒窗口。
    window_sec INTEGER NOT NULL,
    -- 字典：attempt_count — 当前窗口尝试数。
    attempt_count INTEGER NOT NULL CHECK(attempt_count>=0)
) STRICT;
```

**索引：**
- `sqlite_autoindex_identity_account_rate_1`：SQLite 根据主键/UNIQUE 约束自动创建。

## `identity_web_setup`

一次性Web初始化授权：本机可信操作员签发、消费后永久关闭、持久限速。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `singleton` | INTEGER | 否 | — | 1 | 单例常量 1；保证同一数据库所有进程使用相同签名密钥。 |
| `ticket_digest` | TEXT | 是 | — | — | 高熵一次性授权的SHA256摘要，不存原值。 |
| `expires_sec` | INTEGER | 否 | 0 | — | UTC epoch秒过期时间。 |
| `consumed_sec` | INTEGER | 是 | — | — | UTC epoch秒首次消费时间。 |
| `window_sec` | INTEGER | 否 | 0 | — | 登录限流UTC epoch秒窗口。 |
| `attempt_count` | INTEGER | 否 | 0 | — | 当前窗口尝试数。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
CREATE TABLE "identity_web_setup" (
    -- 字典：singleton — 单例常量 1；保证同一数据库所有进程使用相同签名密钥。
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    -- 字典：ticket_digest — 高熵一次性授权的SHA256摘要，不存原值。
    ticket_digest TEXT CHECK(ticket_digest IS NULL OR length(ticket_digest)=64),
    -- 字典：expires_sec — UTC epoch秒过期时间。
    expires_sec INTEGER NOT NULL DEFAULT 0,
    -- 字典：consumed_sec — UTC epoch秒首次消费时间。
    consumed_sec INTEGER,
    -- 字典：window_sec — 登录限流UTC epoch秒窗口。
    window_sec INTEGER NOT NULL DEFAULT 0,
    -- 字典：attempt_count — 当前窗口尝试数。
    attempt_count INTEGER NOT NULL DEFAULT 0 CHECK(attempt_count>=0)
) STRICT;
```

**索引：**

## `identity_web_invites`

人类独立登记邀请：真实管理员签发，本人设置密码，短时可撤销。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `id` | TEXT | 否 | — | 1 | 人类独立登记邀请 UUID；服务端生成规范小写字符串。 |
| `ticket_digest` | TEXT | 否 | — | — | 高熵一次性授权的SHA256摘要，不存原值。 |
| `login_name` | TEXT | 否 | — | — | 明确登记的本地登录名。 |
| `display_name` | TEXT | 否 | — | — | 便于人阅读的主体显示名称，不用作认证凭证。 |
| `is_admin` | INTEGER | 否 | — | — | 是否由本机明确登记为独立全局管理员，不继承项目角色。 |
| `invited_by` | TEXT | 否 | — | — | 真实签发邀请的人类管理员主体UUID。 |
| `created_sec` | INTEGER | 否 | — | — | UTC epoch秒创建时间。 |
| `expires_sec` | INTEGER | 否 | — | — | UTC epoch秒过期时间。 |
| `consumed_sec` | INTEGER | 是 | — | — | UTC epoch秒首次消费时间。 |
| `revoked_sec` | INTEGER | 是 | — | — | UTC epoch秒撤销时间。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
CREATE TABLE "identity_web_invites" (
    -- 字典：id — 人类独立登记邀请 UUID；服务端生成规范小写字符串。
    id TEXT PRIMARY KEY,
    -- 字典：ticket_digest — 高熵一次性授权的SHA256摘要，不存原值。
    ticket_digest TEXT NOT NULL UNIQUE CHECK(length(ticket_digest)=64),
    -- 字典：login_name — 明确登记的本地登录名。
    login_name TEXT NOT NULL,
    -- 字典：display_name — 便于人阅读的主体显示名称，不用作认证凭证。
    display_name TEXT NOT NULL,
    -- 字典：is_admin — 是否由本机明确登记为独立全局管理员，不继承项目角色。
    is_admin INTEGER NOT NULL CHECK(is_admin IN(0,1)),
    -- 字典：invited_by — 真实签发邀请的人类管理员主体UUID。
    invited_by TEXT NOT NULL REFERENCES principals(id),
    -- 字典：created_sec — UTC epoch秒创建时间。
    created_sec INTEGER NOT NULL,
    -- 字典：expires_sec — UTC epoch秒过期时间。
    expires_sec INTEGER NOT NULL,
    -- 字典：consumed_sec — UTC epoch秒首次消费时间。
    consumed_sec INTEGER,
    -- 字典：revoked_sec — UTC epoch秒撤销时间。
    revoked_sec INTEGER
) STRICT;
```

**索引：**
- `sqlite_autoindex_identity_web_invites_1`：SQLite 根据主键/UNIQUE 约束自动创建。
- `sqlite_autoindex_identity_web_invites_2`：SQLite 根据主键/UNIQUE 约束自动创建。
- `uq_identity_pending_invite_login`：每个真人登录名最多一个待领取邀请。
  `CREATE UNIQUE INDEX uq_identity_pending_invite_login ON identity_web_invites(login_name) WHERE consumed_sec IS NULL AND revoked_sec IS NULL`

## `identity_web_receipts`

授权管理幂等凭据：仅非秘密结果及请求摘要，重试不得重复签发秘密。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `principal_id` | TEXT | 否 | — | 1 | 认证主体 UUID，来自受信任注册而非请求自称。 |
| `operation_id` | TEXT | 否 | — | 2 | 客户端幂等意图ID，不含秘密。 |
| `request_digest` | TEXT | 否 | — | — | 授权页面绑定随机值摘要。 |
| `result_json` | TEXT | 否 | — | — | 已提交业务响应的 JSON 对象，用于丢包重放。 |
| `created_sec` | INTEGER | 否 | — | — | UTC epoch秒创建时间。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
CREATE TABLE "identity_web_receipts" (
    -- 字典：principal_id — 认证主体 UUID，来自受信任注册而非请求自称。
    principal_id TEXT NOT NULL REFERENCES principals(id),
    -- 字典：operation_id — 客户端幂等意图ID，不含秘密。
    operation_id TEXT NOT NULL,
    -- 字典：request_digest — 授权页面绑定随机值摘要。
    request_digest TEXT NOT NULL,
    -- 字典：result_json — 已提交业务响应的 JSON 对象，用于丢包重放。
    result_json TEXT NOT NULL CHECK(json_valid(result_json)),
    -- 字典：created_sec — UTC epoch秒创建时间。
    created_sec INTEGER NOT NULL,
    PRIMARY KEY(principal_id,operation_id)
) STRICT;
```

**索引：**
- `sqlite_autoindex_identity_web_receipts_1`：SQLite 根据主键/UNIQUE 约束自动创建。

## `mcp_invitations`

机器登记邀请：授权者绑定接入主体及权限上限，单次领取。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `id` | TEXT | 否 | — | 1 | 服务端生成的公开标识符，不是授权凭据。 |
| `digest` | TEXT | 否 | — | — | 随机秘密的单向摘要；不保存明文。 |
| `actor_id` | TEXT | 否 | — | — | 管理员指定的现有执行者。 |
| `grantor_id` | TEXT | 否 | — | — | 签发邀请的人类管理员。 |
| `read_only` | INTEGER | 否 | — | — | 为1时禁止此客户端执行写入工具。 |
| `created_sec` | INTEGER | 否 | — | — | UTC epoch秒创建时间。 |
| `expires_sec` | INTEGER | 否 | — | — | UTC epoch秒过期时间。 |
| `consumed_sec` | INTEGER | 是 | — | — | UTC epoch秒首次消费时间。 |
| `revoked_sec` | INTEGER | 是 | — | — | UTC epoch秒撤销时间。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
CREATE TABLE mcp_invitations (
    -- 字典：id — 服务端生成的公开标识符，不是授权凭据。
    id TEXT PRIMARY KEY,
    -- 字典：digest — 随机秘密的单向摘要；不保存明文。
    digest TEXT NOT NULL UNIQUE CHECK(length(digest)=64),
    -- 字典：actor_id — 管理员指定的现有执行者。
    actor_id TEXT NOT NULL REFERENCES principals(id),
    -- 字典：grantor_id — 签发邀请的人类管理员。
    grantor_id TEXT NOT NULL REFERENCES identity_accounts(principal_id),
    -- 字典：read_only — 为1时禁止此客户端执行写入工具。
    read_only INTEGER NOT NULL CHECK(read_only IN(0,1)),
    -- 字典：created_sec — UTC epoch秒创建时间。
    created_sec INTEGER NOT NULL,
    -- 字典：expires_sec — UTC epoch秒过期时间。
    expires_sec INTEGER NOT NULL CHECK(expires_sec>created_sec AND expires_sec<=created_sec+1800),
    -- 字典：consumed_sec — UTC epoch秒首次消费时间。
    consumed_sec INTEGER,
    -- 字典：revoked_sec — UTC epoch秒撤销时间。
    revoked_sec INTEGER
) STRICT;
```

**索引：**
- `ix_mcp_invitation_time`：分页查询最近邀请。
  `CREATE INDEX ix_mcp_invitation_time ON mcp_invitations(created_sec DESC,id)`
- `sqlite_autoindex_mcp_invitations_1`：SQLite 根据主键/UNIQUE 约束自动创建。
- `sqlite_autoindex_mcp_invitations_2`：SQLite 根据主键/UNIQUE 约束自动创建。

## `mcp_clients`

已登记客户端：所属邀请及独立停用状态。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `id` | TEXT | 否 | — | 1 | 服务端生成的公开标识符，不是授权凭据。 |
| `invitation_id` | TEXT | 否 | — | — | 完成登记时消费的唯一邀请。 |
| `name` | TEXT | 否 | — | — | 客户端展示名称。 |
| `version` | TEXT | 否 | — | — | 客户端自行声明的版本，不参与鉴权。 |
| `created_sec` | INTEGER | 否 | — | — | UTC epoch秒创建时间。 |
| `revoked_sec` | INTEGER | 是 | — | — | UTC epoch秒撤销时间。 |
| `receipt_digest` | TEXT | 是 | — | — | 仅限领取首个密钥的短时回执摘要。 |
| `receipt_expires_sec` | INTEGER | 是 | — | — | 领取回执失效的UTC秒数。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
CREATE TABLE mcp_clients (
    -- 字典：id — 服务端生成的公开标识符，不是授权凭据。
    id TEXT PRIMARY KEY,
    -- 字典：invitation_id — 完成登记时消费的唯一邀请。
    invitation_id TEXT NOT NULL UNIQUE REFERENCES mcp_invitations(id),
    -- 字典：name — 客户端展示名称。
    name TEXT NOT NULL CHECK(length(name) BETWEEN 1 AND 96),
    -- 字典：version — 客户端自行声明的版本，不参与鉴权。
    version TEXT NOT NULL CHECK(length(version)<=64),
    -- 字典：created_sec — UTC epoch秒创建时间。
    created_sec INTEGER NOT NULL,
    -- 字典：revoked_sec — UTC epoch秒撤销时间。
    revoked_sec INTEGER,
    -- 字典：receipt_digest — 仅限领取首个密钥的短时回执摘要。
    receipt_digest TEXT UNIQUE CHECK(receipt_digest IS NULL OR length(receipt_digest)=64),
    -- 字典：receipt_expires_sec — 领取回执失效的UTC秒数。
    receipt_expires_sec INTEGER,
 CHECK((receipt_digest IS NULL)=(receipt_expires_sec IS NULL))
) STRICT;
```

**索引：**
- `sqlite_autoindex_mcp_clients_1`：SQLite 根据主键/UNIQUE 约束自动创建。
- `sqlite_autoindex_mcp_clients_2`：SQLite 根据主键/UNIQUE 约束自动创建。
- `sqlite_autoindex_mcp_clients_3`：SQLite 根据主键/UNIQUE 约束自动创建。

## `mcp_access_keys`

客户端访问密钥：仅存高熵随机密钥摘要，不可导出。

| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |
|---|---|---|---|---|---|
| `id` | TEXT | 否 | — | 1 | 服务端生成的公开标识符，不是授权凭据。 |
| `client_id` | TEXT | 否 | — | — | 密钥所属的已登记客户端。 |
| `digest` | TEXT | 否 | — | — | 随机秘密的单向摘要；不保存明文。 |
| `label` | TEXT | 否 | — | — | 用户指定的密钥名称。 |
| `created_sec` | INTEGER | 否 | — | — | UTC epoch秒创建时间。 |
| `expires_sec` | INTEGER | 是 | — | — | UTC epoch秒过期时间。 |
| `last_used_sec` | INTEGER | 是 | — | — | 最后一次使用的UTC秒数，精度为一分钟。 |
| `revoked_sec` | INTEGER | 是 | — | — | UTC epoch秒撤销时间。 |

**约束（实际 DDL，主键、外键、唯一性、CHECK）：**

```sql
CREATE TABLE mcp_access_keys (
    -- 字典：id — 服务端生成的公开标识符，不是授权凭据。
    id TEXT PRIMARY KEY,
    -- 字典：client_id — 密钥所属的已登记客户端。
    client_id TEXT NOT NULL REFERENCES mcp_clients(id),
    -- 字典：digest — 随机秘密的单向摘要；不保存明文。
    digest TEXT NOT NULL UNIQUE CHECK(length(digest)=64),
    -- 字典：label — 用户指定的密钥名称。
    label TEXT NOT NULL CHECK(length(label) BETWEEN 1 AND 96),
    -- 字典：created_sec — UTC epoch秒创建时间。
    created_sec INTEGER NOT NULL,
    -- 字典：expires_sec — UTC epoch秒过期时间。
    expires_sec INTEGER CHECK(expires_sec IS NULL OR expires_sec>created_sec),
    -- 字典：last_used_sec — 最后一次使用的UTC秒数，精度为一分钟。
    last_used_sec INTEGER,
    -- 字典：revoked_sec — UTC epoch秒撤销时间。
    revoked_sec INTEGER
) STRICT;
```

**索引：**
- `ix_mcp_keys_client`：按客户端列出访问密钥。
  `CREATE INDEX ix_mcp_keys_client ON mcp_access_keys(client_id,created_sec DESC,id)`
- `sqlite_autoindex_mcp_access_keys_1`：SQLite 根据主键/UNIQUE 约束自动创建。
- `sqlite_autoindex_mcp_access_keys_2`：SQLite 根据主键/UNIQUE 约束自动创建。
