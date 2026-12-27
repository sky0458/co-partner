-- Native first-party OAuth 2.1 authorization server, separated from legacy principal credentials.
-- 字典：原生OAuth：唯一固定签发方。
CREATE TABLE oauth_configuration (
    -- 字典：singleton — 单例常量 1；保证同一数据库所有进程使用相同签名密钥。
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    -- 字典：issuer — 认证签发方的稳定标识；与 subject 组成真实身份。
    issuer TEXT NOT NULL UNIQUE
) STRICT;
-- 字典：原生OAuth：真人登录名及Argon2id口令摘要，独立角色绑定。
CREATE TABLE oauth_accounts (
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
) STRICT;
-- 字典：原生OAuth：独立预登记客户端与授权者、执行主体关系。
CREATE TABLE oauth_clients (
    -- 字典：client_id — 预登记OAuth客户端唯一标识。
    client_id TEXT PRIMARY KEY,
    -- 字典：redirect_uri — 精确核准回调 URI。
    redirect_uri TEXT,
    -- 字典：grantor_id — 实际登录并授权的本地真人主体。
    grantor_id TEXT REFERENCES oauth_accounts(principal_id),
    -- 字典：actor_id — 真实触发操作的认证主体 UUID。
    actor_id TEXT REFERENCES principals(id),
    -- 字典：secret_digest — 高熵客户端秘密的SHA256摘要。
    secret_digest TEXT,
    -- 字典：client_type — 客户端类型及可用授权方式。
    client_type TEXT NOT NULL CHECK(client_type IN ('WORKBENCH','PUBLIC','CONFIDENTIAL','SERVICE','HUMAN_CONSOLE')),
    -- 字典：enabled — 启用标志，0=禁用、1=启用；具体影响由领域规则决定。
    enabled INTEGER NOT NULL DEFAULT 1 CHECK(enabled IN (0,1)),
    CHECK ((client_type='WORKBENCH' AND redirect_uri IS NOT NULL AND actor_id IS NULL AND grantor_id IS NULL AND secret_digest IS NULL)
        OR (client_type='HUMAN_CONSOLE' AND redirect_uri IS NOT NULL AND actor_id=grantor_id AND grantor_id IS NOT NULL AND secret_digest IS NULL)
        OR (client_type='PUBLIC' AND redirect_uri IS NOT NULL AND actor_id IS NOT NULL AND grantor_id IS NOT NULL AND secret_digest IS NULL)
        OR (client_type='CONFIDENTIAL' AND redirect_uri IS NOT NULL AND actor_id IS NOT NULL AND grantor_id IS NOT NULL AND secret_digest IS NOT NULL)
        OR (client_type='SERVICE' AND redirect_uri IS NULL AND actor_id IS NOT NULL AND grantor_id IS NULL AND secret_digest IS NOT NULL))
) STRICT;
-- 字典：每个主体仅有一个有效独立客户端；撤销后仅允许新ID重新登记。
CREATE UNIQUE INDEX uq_oauth_live_client_actor ON oauth_clients(actor_id) WHERE enabled=1 AND actor_id IS NOT NULL;
-- 字典：原生OAuth：有界、一次性短期授权交互记录。
CREATE TABLE oauth_pending (
    -- 字典：request_digest — 授权页面绑定随机值摘要。
    request_digest TEXT PRIMARY KEY,
    -- 字典：csrf_digest — 跨站伪造防护一次性随机值摘要。
    csrf_digest TEXT NOT NULL,
    -- 字典：client_id — 预登记OAuth客户端唯一标识。
    client_id TEXT NOT NULL REFERENCES oauth_clients(client_id),
    -- 字典：redirect_uri — 精确核准回调 URI。
    redirect_uri TEXT NOT NULL,
    -- 字典：resource — 精确受保护资源 URI。
    resource TEXT NOT NULL,
    -- 字典：oauth_scope — 核准 OAuth 权限范围。
    oauth_scope TEXT NOT NULL,
    -- 字典：oauth_state — 客户端发起授权的关联参数。
    oauth_state TEXT NOT NULL,
    -- 字典：pkce_challenge — S256 PKCE公开挑战。
    pkce_challenge TEXT NOT NULL,
    -- 字典：expires_sec — UTC epoch秒过期时间。
    expires_sec INTEGER NOT NULL
) STRICT;
-- 字典：查找过期授权交互。
CREATE INDEX ix_oauth_pending_expiry ON oauth_pending(expires_sec);
-- 字典：原生OAuth：按客户端/授权人/资源隔离的授权家族。
CREATE TABLE oauth_grants (
    -- 字典：grant_id — 一次独立授权家族不透明标识。
    grant_id TEXT PRIMARY KEY,
    -- 字典：client_id — 预登记OAuth客户端唯一标识。
    client_id TEXT NOT NULL REFERENCES oauth_clients(client_id),
    -- 字典：actor_id — 真实触发操作的认证主体 UUID。
    actor_id TEXT NOT NULL REFERENCES principals(id),
    -- 字典：grantor_id — 实际登录并授权的本地真人主体。
    grantor_id TEXT REFERENCES oauth_accounts(principal_id),
    -- 字典：resource — 精确受保护资源 URI。
    resource TEXT NOT NULL,
    -- 字典：oauth_scope — 核准 OAuth 权限范围。
    oauth_scope TEXT NOT NULL,
    -- 字典：redirect_uri — 精确核准回调 URI。
    redirect_uri TEXT,
    -- 字典：pkce_challenge — S256 PKCE公开挑战。
    pkce_challenge TEXT,
    -- 字典：created_sec — UTC epoch秒创建时间。
    created_sec INTEGER NOT NULL,
    -- 字典：expires_sec — UTC epoch秒过期时间。
    expires_sec INTEGER NOT NULL,
    -- 字典：revoked_sec — UTC epoch秒撤销时间。
    revoked_sec INTEGER
) STRICT;
-- 字典：查找绝对到期授权家族。
CREATE INDEX ix_oauth_grants_expiry ON oauth_grants(expires_sec);
-- 字典：限制同客户端主体活动授权数量。
CREATE INDEX ix_oauth_grants_actor ON oauth_grants(client_id,actor_id);
-- 字典：原生OAuth：授权码与不透明令牌的不可逆摘要、消费和有效期。
CREATE TABLE oauth_tokens (
    -- 字典：token_digest — 令牌的SHA256单向摘要。
    token_digest TEXT PRIMARY KEY,
    -- 字典：grant_id — 一次独立授权家族不透明标识。
    grant_id TEXT NOT NULL REFERENCES oauth_grants(grant_id) ON DELETE CASCADE,
    -- 字典：token_kind — 授权码、访问或刷新令牌类型。
    token_kind TEXT NOT NULL CHECK(token_kind IN ('CODE','ACCESS','REFRESH')),
    -- 字典：created_sec — UTC epoch秒创建时间。
    created_sec INTEGER NOT NULL,
    -- 字典：expires_sec — UTC epoch秒过期时间。
    expires_sec INTEGER NOT NULL,
    -- 字典：consumed_sec — UTC epoch秒首次消费时间。
    consumed_sec INTEGER
) STRICT;
-- 字典：核对授权家族下令牌。
CREATE INDEX ix_oauth_tokens_grant ON oauth_tokens(grant_id);
-- 字典：原生OAuth：有界持久登录速率保护。
CREATE TABLE oauth_login_rate (
    -- 字典：singleton — 单例常量 1；保证同一数据库所有进程使用相同签名密钥。
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    -- 字典：window_sec — 登录限流UTC epoch秒窗口。
    window_sec INTEGER NOT NULL,
    -- 字典：attempt_count — 当前窗口尝试数。
    attempt_count INTEGER NOT NULL CHECK(attempt_count>=0)
) STRICT;
-- 字典：原生OAuth：账号摘要对应的短期限速窗口。
CREATE TABLE oauth_account_rate (
    -- 字典：login_digest — 用于限速的登录名摘要，不存放原始输入。
    login_digest TEXT PRIMARY KEY,
    -- 字典：window_sec — 登录限流UTC epoch秒窗口。
    window_sec INTEGER NOT NULL,
    -- 字典：attempt_count — 当前窗口尝试数。
    attempt_count INTEGER NOT NULL CHECK(attempt_count>=0)
) STRICT;
-- 字典：原生OAuth：管理员操作、授权与撤销审计，不含秘密。
CREATE TABLE oauth_admin_events (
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
) STRICT;
