# CP-01 / CP-02 / CP-03：同一候选的配置、验收与回退

适用范围：V3 d1311fd2184073d7b75b2c07f04b54a8d90f22d5 上的统一改动。此文不是发布批准；云端演练不等于 104 或真实 Muse/Dot/真人审核验收。程序集不提供自签通行凭证，不发行永久 bearer，不自动认领、合并或执行任务。

## 一、确认真正的身份提供方和客户端
优先使用家庭环境已管理、能提供 RFC 7662 与 RFC 7009 的成熟授权服务器。确认真实 Muse 的产品、版本、client 类型、合法回调、是否支持 RFC 8707、S256 PKCE、刷新及撤销；用同样方式确认实际 Dot。二者采用**不同** client ID、主体、授权与会话，不能把测试客户端替换为产品名称来充数。无适配证明则保持原接入，记录该项未通过。只有真实产品明确支持时才独立登记机密 Client Credentials 客户端；它代表服务主体，不代表真人，通常不发 refresh token。人工审核一律为 HUMAN。

本仓库提供 Keycloak 空 realm 模板作为一种选项，不是另一套 OAuth 服务。在**空的新环境**由管理员运行 `python3 ops/oauth/keycloak_realm.py --site https://<真实私有工作台域名[:端口]>` 查看并导入配置；模板不含用户、密码和任何项目授权。不要把模板导入同名运行中 realm；变更现有 IdP 走其管理员控制台与备份流程。
- HTTPS、confidential introspection client（client ID 与完整资源 URI 一致）、精确 HTTP-origin/回调、S256、公有客户端无 secret、禁止 password / implicit grant、access 5 分钟、refresh 旋转且旧值不可再用。不得给工作台/代理配置动态任意回调。为 Muse/Dot 单独注册真实回调，不能复用示例工作台地址；定制角色/范围由该 IdP 管理。
- 默认只发 `co-partner:mcp`；维护身份确有需要时，由独立 IdP 管理员仅对获准的 HUMAN 客户端和人员配置 `co-partner:admin`。签发此范围**不等于**项目 OWNER。普通工作台不会申请该范围。
- 服务注册的 issuer 与 introspection endpoint 同源。授权方需在 introspection 答复提供 active、iss、唯一精确 aud、sub、client_id、scope、iat、exp、Bearer 类型。ASCII 大小写/斜线一致；不允许同一 sub 同时绑定两个 client 以避免身份混用。Keycloak 要求内省调用方位于 audience，所以模板的保密客户端 ID 就是该资源 URI，而不是放开 audience 校验；通过标准 subject mapper 输出 sub。
- 操作员通过 IdP 管理面独立核实已经存在的人员/服务主体的不可变 sub，选择一个合法 UUID；本机 `provision-human` / `provision-executor` 由受控服务操作员执行：顺序参数为绝对数据库路径、UUID、合法 issuer、核实过的 sub、显示名，要求 `CO_PARTNER_LOCAL_OPERATOR=1` 和受保护操作系统账户。只登记身份，不授予项目成员资格。不可用聊天昵称或令牌中的未经验证值冒充上述核实。
- 对**既有**项目，由既有独立且有权的真实 OWNER，通过授权身份正常调用 `co_partner_project_member_set`，带当前 revision，只授予批准的项目/职责。登记审核员另由独立 HUMAN 管理员登记 human-review 执行资料。初始项目只能经正规管理员 `co_partner_project_register` 指定已登记且独立的真实项目 OWNER。若当前无法确认任何负责的管理员或 OWNER，先由实际部署管理人恢复其正规 IdP/账户；停止写入，不借令牌、不直接改 SQLite、不自我提权。
- 身份密钥由 IdP 托管；Co-Partner 仅使用范围最小的内省凭据文件（0600），不保存 AS 签名密钥、用户密码或 refresh token。运维日志只允许错误类别，不记录 Authorization、密码、票据或 OAuth callback 查询串。

## 二、两个入口并存，一次部署
保留旧 V3 Dot 的完整 CO_PARTNER_OAUTH_RESOURCE、ISSUER、JWKS、可信主机/Origin 配置和项目 READER 权限。不要替换其 audience；同一进程只接受两组不同且精确的 HTTPS origin，不在两种身份间回退。新域名由已有 Pingap 私有转接；后端 104 仍只监听 127.0.0.1:18442，18441 不动。Pingap 要保留核准的 Host、浏览器 Origin、WSS Upgrade 与 WebSocket 子协议，只允许两个明确的虚拟主机，不能用 X-Forwarded-* 构造身份或接受任意外部来源。旧客户端的原有私有链路保持原状。基础配置示例（全部为占位，不是生产可用参数）：
```json
{"issuer":"https://idp.example.invalid/realms/family","resource":"https://work.example.invalid:8443/mcp","introspection_endpoint":"https://idp.example.invalid/realms/family/protocol/openid-connect/token/introspect","introspection_client_id":"https://work.example.invalid:8443/mcp","introspection_secret_file":"/etc/co-partner/secure/introspection","workbench_client_id":"co-partner-workbench","clients":{"co-partner-workbench":{"kind":"HUMAN","subjects":["<independently-verified-reviewer-sub>"]},"<registered-Muse-client>":{"kind":"EXECUTOR","subjects":["<distinct-muse-sub>"]},"<registered-Dot-client>":{"kind":"EXECUTOR","subjects":["<distinct-dot-sub>"]}}}
```
绝对路径指向此配置（CO_PARTNER_FEDERATED_PROFILE）；非公有 CA 另加 ca_pem_file，证书链与 SAN 必须正确。预注册 HUMAN 的 admin_subjects 仅在独立审核通过后可配置，默认空。在内省服务故障时新通道拒绝请求，不回退为旧信任。已开 WSS 再校验；UI bearer 仅存内存，PKCE 临时状态单次使用后清理。工作台必须位于真正的 HTTPS 上，静态文件由同一 Rust 服务提供。

如需新设 Keycloak：单节点仅供小规模试点。104 ARM64 必须独立确认镜像 manifest 含 linux/arm64，按官方上游非变更镜像摘要固定版本及供应链；正常生产模式、独立服务账户、宿主内部网络、TLS/固定 hostname、受限管理入口、单独的持久 PostgreSQL 数据库、健康检查和恢复过的数据库备份，绝不用 dev-mem。云端 x86_64 单机三次登录的小样本**不是** ARM64 容量证明。起点建议另外预留至少 1 GiB 封顶/约 2 vCPU 给授权服务，另计数据库、内核可用空间、更新/备份和现有12容器；部署前在104只读核实 CPU/内存/磁盘实际余量，按压力测量调整，不足则复用既有 IdP 或另机。不要搬迁测试 realm/账号、替换家庭现有 IdP、开放公网管理端口。

2026-12-25 的 104 只读预检：总内存 3794 MiB、可用 1209 MiB、swap 已用 628 MiB、load 约 3.1，已有 12 个容器。**不建议在原机直接混部 Keycloak 与数据库**；优先受控的独立节点。若选择同机，须另行在 ARM64 隔离资源配额和真实负载下验证峰值、交换、冷启、重启、续期与旧服务延迟，再决定。轻量替代也须满足完整协议；例如 Rauthy [该版本的内省结构](https://github.com/sebadob/rauthy/blob/6b51df0/src/api_types/src/oidc.rs) 尚不能证明提供此资源端要求的 iss/token_type，不能把缺省字段当作通过。Kanidm [官方 stable 内省实现](https://kanidm.github.io/kanidm/stable/rustdoc/src/kanidmd_lib/idm/oauth2.rs.html#2920-2933) 的用户活动令牌将 aud 和 client_id 都取当前 client ID；与这里所需的多客户端共用同一精确资源 URI 不同。不允许为兼容而共享客户端身份。

## 三、仓库与人工审核
CO_PARTNER_GIT_REGISTRY 指向权限受控的 JSON 数组。每条记录包含 repository_url、checkout、workspace_root、projects（批准的项目 UUID 列表）。每仓有独占私有 checkout 和独占空 worktree 根；使用真实标准绝对路径、0700、同服务账号、目录不重叠；先通过现有受信发布流程取得源仓及目标分支，不接收请求提供的路径、协议或任意远端。源不新鲜时先经正常 Git 流程同步；分支头与激活 SHA 不符须重新核实，绝不静默改基线。需求冻结 repo/ref/SHA；每次有效新领取服务端另建分支和目录；同一幂等请求沿用原租约，取消/到期只收已核验且干净的目录，未跟踪或被忽略的数据也保留，不删 branch，不自动 merge/push。暂时锁忙或 Git 服务不可用时，最多尝试六次，按 1、2、4、8、16 秒持久退避；超过上限、脏目录或未知身份均保留给运维核实。
工作台 WS 读取任务、精确 SHA、进度与归属。具备真实项目职责且独立的 HUMAN 对 REVIEW 候选：领取 → 核实 SHA、逐项证据 → 主动选择通过或退回并填写理由 → 提交后回读。仅有 REVIEW 标签不是授权。既有冻结 Run 默认保留旧策略，不重写历史；新 Run 可逐阶段冻结能力，领取、重试、心跳和操作重新核验。

## 四、一次验收与回退
1. 在正式变更窗口确认无进行中的旧应答/租约写入，停旧写入入口；用 SQLite Online Backup API（或 sqlite3 .backup）做一致性副本，保留 V3 程序、静态包、配置和启动方法。备份与恢复文件由服务账号在 0700 目录内以 0600 预创建，避免工具默认 0644 被拒，且避免瞬时暴露。不要只复制活跃 WAL 的 .db 文件。记录文件 SHA、PRAGMA integrity_check/foreign_key_check、项目/版本/Run/审核/审计计数；备份加密、限权。
2. 先在独立复制库和不同 loopback 端口运行**同 SHA**服务+前端；保持自动执行关闭，执行权限/并发/迁移/完整真客户端检查。V3→新库迁移为增量 0008–0011；为旧任务保留 NULL/默认行为，不能反过来让 V3 在新 schema 写入。已存在历史不得重写。
3. 在批准的同一窗口切换 18442，Pingap 仍私有。验证旧 Dot 不变、新 Muse/Dot 各自登录/刷新/任务查询/隔离撤销，WS 真实 UI、两仓/多分支、本人完整独立审核、健康/41工具/审计/无自动调度。真实人类只做自己的决定，不照抄示例、不由代理签批。未经人类确认不宣称这些验收完成。
4. 若尚未开放新写入，立即停新实例并用已核验 V3 备份副本和同版本程序切回原端点。若已接受新业务写入，先冻结并备份**新**库和审计，再逐项对账/采用前向修复或经授权的数据迁移；禁止直接覆盖恢复造成丢失。确认旧 Dot 服务健康；单独撤回新 Pingap/IdP 客户端配置，不撤销原 Dot 访问。
