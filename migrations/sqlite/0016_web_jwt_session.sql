-- 0016 independent browser sessions
-- 字典：独立浏览器 JWT 私有签发密钥；仅本机保护库访问，轮换使旧会话失效。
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
-- 字典：浏览器独立七日会话与持久撤销黑名单；仅保存标识摘要、绝不保存原 JWT。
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
-- 字典：浏览器本人会话、到期及撤销的有限分页。
CREATE INDEX ix_web_session_principal ON web_jwt_sessions(principal_id,expires_sec,revoked_sec);
-- 字典：浏览器会话新增、撤销、密钥轮换的独立追加审计。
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
