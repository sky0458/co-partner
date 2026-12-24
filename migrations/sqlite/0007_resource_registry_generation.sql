-- 字典：全局共享资源注册配置代际及规范摘要；所有数据库事务比对启动配置，旧实例不得继续授权。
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
