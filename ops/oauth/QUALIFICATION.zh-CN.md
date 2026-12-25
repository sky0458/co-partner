# 原生 OAuth / 并发 Worktree / 独立阶段与人工审核：资格说明

以用户批准一次交付的三个需求为准；原 V3 d1311fd、先前 a5da159 已有功能保留。新版本不增加独立服务或数据库。以 Git SHA 与工件 SHA256SUMS 为准。

## 可复跑门禁
- `cargo test --locked --workspace`、fmt、严格 Clippy、四层架构门禁、中文数据库字典与真实迁移。
- `scripts/native_oauth_e2e.py`：隔离真实 SQLite、TTY 初始化/口令、独立 owner/角色、TLS 发现、实际标准 OAuth 授权、客户端与资源绑定、错误 PKCE/CSRF、独立刷新撤销与并发重放、原 V3 RSA 入口；真正 Chromium 工作台授权与 WSS；官方 MCP SDK 接入和独立令牌；重启恢复及明确备份授权失效。依赖仅在测试环境，不安装至正式服务。
- `scripts/migrate_v3_e2e.py`：独立 V3 程序生成非空库，经 0008–0012 保全全部旧表旧列值，然后从一致性副本恢复原 V3。
- `scripts/mcp_stdio_smoke.py --validate-schema / --human-browser / --delivery-caps`、`scripts/mcp_http_smoke.py`、`scripts/observer_browser_e2e.py`、`scripts/mcp_concurrent_reaper.py`：41 工具、旧协议、原 UI/WSS、角色/租约/工作树及真实独立人工审查合成测试。

所有真实账号/证书只在临时测试库生成，测试本人不是 Rui。实际现有部署、Pingap 证书及路由、真正 Muse/Dot 产品支持、真人 OWNER 的真实身份和决策、ARM64 现场容量与正式切换并不由这些测试代替。独立张飞审核与最终工件、现场验收结果另列。

## 已实测的候选证据（非现场）
- 隔离云 x86_64 Debug 本机完整流程通过：真实 TTY 初次管理员与已存在 OWNER 合法绑定、老 RSA/JWKS 独立、标准发现、PKCE/CSRF/resource/redirect 负例；官方 MCP SDK 1.29.0 自动 OAuth 发现/登录/41工具、原生 Chromium 工作台登录/WSS/退出；旋转和并发重放、独立撤销、admin scope 缩小、慢请求撤销后不泄露数据；真实旧备份恢复前授权失效、机器秘密不可复活、纯原生启动无需旧密钥。
- x86_64 调试构建一次实际全流程（测试 Chromium、TLS bridge、同时编译其他工件）：冷启动 508.86ms，单 Rust 进程全流程峰值 163892KiB、累计 CPU 5.92s；授权表单口令核验样本 538–774ms、成功 token 样本约 8–58ms；重启后 RSS/HWM 56240KiB。并发 16 个真正 TLS 请求全部 200，临时 TLS bridge 端到端尾部约 1.09s，包含其排队与握手，**不代表104上的延迟SLA**。没有 JVM/额外身份进程。
- 真 V3 非空库迁移 0008–0012：旧 28 表 18 行全部旧列值完整、SQLite integrity/FK 正常、从备份用原版重新查询成功。
- 独立复跑隔离实际 TLS 请求并分离临时 TLS 反代：16 并发真实 MCP 本机受控 loopback HTTP 读全 200，样本 20.88–66.54ms；全流程冷启 428.35ms，口令核验样本 434.81–507.04ms，token 3.99–46.45ms，峰值 136128KiB、累计 CPU 5.05s。两项相互验证，仍是 x86_64 Debug 云端小样本；实际 ARM64 要单独测。完整 63 Rust、41 MCP、严格 Clippy、审核和工作树真实租约、WebSocket 及旧库恢复均通过。
