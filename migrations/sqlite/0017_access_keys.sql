-- Hard cut-over: no copying/converting bearer secrets, grants or machine clients.
DROP TABLE oauth_pending;
DROP TABLE oauth_tokens;
DROP TABLE oauth_grants;
DROP TABLE oauth_clients;
ALTER TABLE oauth_configuration RENAME TO identity_configuration;
ALTER TABLE oauth_accounts RENAME TO identity_accounts;
ALTER TABLE oauth_admin_events RENAME TO identity_admin_events;
-- 字典：密钥事件中的公开 UUID；密钥删除后仍保留审计，不建立密钥外键。
ALTER TABLE identity_admin_events ADD COLUMN key_id TEXT;
-- 字典：轮换前密钥的公开 UUID；非轮换事件为空。
ALTER TABLE identity_admin_events ADD COLUMN previous_key_id TEXT;
ALTER TABLE oauth_login_rate RENAME TO identity_login_rate;
ALTER TABLE oauth_account_rate RENAME TO identity_account_rate;
ALTER TABLE oauth_web_setup RENAME TO identity_web_setup;
ALTER TABLE oauth_web_invites RENAME TO identity_web_invites;
ALTER TABLE oauth_web_receipts RENAME TO identity_web_receipts;
DROP INDEX uq_oauth_pending_invite_login;
CREATE UNIQUE INDEX uq_identity_pending_invite_login ON identity_web_invites(login_name) WHERE consumed_sec IS NULL AND revoked_sec IS NULL;
-- 字典：MCP 一次性登记邀请，绑定签发人、执行主体与权限上限，不保存邀请明文。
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
-- 字典：列示管理员生成的一次性邀请。
CREATE INDEX ix_mcp_invitation_time ON mcp_invitations(created_sec DESC,id);
-- 字典：登记客户端，一次邀请仅对应一个；凭证领取回执不能访问 MCP。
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
-- 字典：每个已登记客户端单独管理的随机静态访问密钥；仅保留摘要。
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
-- 字典：按客户端列出密钥并查找当前有效的密钥。
CREATE INDEX ix_mcp_keys_client ON mcp_access_keys(client_id,created_sec DESC,id);
