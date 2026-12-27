-- Web-first administration: operator-created one-time enrollment, never first visitor wins.
-- 字典：一次性Web初始化授权：本机可信操作员签发、消费后永久关闭、持久限速。
CREATE TABLE oauth_web_setup (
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
INSERT INTO oauth_web_setup(singleton) VALUES(1);
-- 字典：人类独立登记邀请：真实管理员签发，本人设置密码，短时可撤销。
CREATE TABLE oauth_web_invites (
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
-- 字典：每个登录名同一时刻只有一条未消费未撤销的邀请。
CREATE UNIQUE INDEX uq_oauth_pending_invite_login ON oauth_web_invites(login_name) WHERE consumed_sec IS NULL AND revoked_sec IS NULL;
ALTER TABLE requirements ADD COLUMN archived_at_ms INTEGER;
ALTER TABLE requirements ADD COLUMN archived_by TEXT REFERENCES principals(id);

-- 字典：授权管理幂等凭据：仅非秘密结果及请求摘要，重试不得重复签发秘密。
CREATE TABLE oauth_web_receipts (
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
