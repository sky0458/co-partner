-- 字典：服务端分页签名配置：单实例本地私有数据库仅保存不可公开的游标签名密钥。
CREATE TABLE cursor_signing (
    -- 字典：singleton — 单例常量 1；保证同一数据库所有进程使用相同签名密钥。
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    -- 字典：signing_key — 32 字节高熵服务端 HMAC 密钥；启动时由系统随机源生成，禁止 API 暴露。
    signing_key BLOB NOT NULL CHECK(length(signing_key)=32)
) STRICT;
