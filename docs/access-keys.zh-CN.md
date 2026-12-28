# Co-Partner 客户端接入与切换说明

**机器客户端只有一种认证方式：向同源 HTTPS /mcp 发送 Authorization: Bearer 加访问密钥。** 这是项目选用的静态凭据认证，不是 MCP 标准规定的通用授权流程。支持自定义 Bearer 头的客户端可以直接接入；只能自动发现 OAuth 的客户端不适用。人类浏览器工作台使用独立的 Web JWT（七天、HttpOnly Cookie，支持撤销），不能用机器密钥登录，浏览器 JWT 也不能用于 MCP。

## 管理员：邀请已有代理
1. 使用管理员账号进入管理 → 接入邀请。在可搜索的下拉中选一个启用的执行代理；如果代理尚不存在，先在用户与代理中新建，按需授予项目角色。
2. 默认只读。若需要写入，可选“沿用该代理现有项目权限”。这是上限，不会授予管理员或 OWNER。项目角色、阶段权限及冻结/现行策略中明确要求的独立 Review/Test 仍逐次校验。
3. 生成并通过受信渠道交付邀请链接，一条链接只登记一个客户端，15 分钟过期。不要贴到聊天、工单、日志或仓库。点开、预览链接均不消耗邀请，只有主动提交登记才消耗。

## Muse / Dot：从链接到工具
打开完整邀请链接 → 输入客户端名（版本可选）→ 登记并生成访问密钥。在连接器选择 **Streamable HTTP**，复制页面显示的 **MCP 地址**；认证选择 **Bearer**，凭据输入框只粘贴密钥本身，不要加引号、Basic、Base64 或重复前缀。如客户端配置的是 HTTP 标头，则填写头名 Authorization，值为 `Bearer <access_key>`。凭据只进入客户端保险库，不要贴入普通对话。连通验证顺序：initialize → tools/list → co_partner_project_list，成功返回空项目列表表示已接入但没有可见项目，不等于认证失败。

## Agent 领取与执行（AI-native）

连接成功不代表获得项目权限。普通 AI Agent 在新流程中授予项目 `DEVELOPER`（界面“通用 Agent”）即可按实际授权领取 Develop、Review、Test；无需额外角色或虚构不同账号。`VALIDATOR`、`REVIEWER` 用于明确专职人员；`VERIFIER` 是独立证据权威核验职责，并非每个 AI 阶段都需要该角色。

先通过 `co_partner_project_list`、`co_partner_requirement_get`、`co_partner_work_item_list` 确认可见性及真实当前阶段，再使用 `co_partner_work_item_claim`；遵守返回的真实候选和 lease/fence。不要固定假设下一个阶段、把模型名当身份、在同一 lease 中跨阶段完成，或调用 OWNER 的审批动作冒充用户。[完整当前流程与迁移契约](feat/ai-native-unified-agent/20261228/workflow.zh-CN.md)优先于旧流程样例。自动领取/定时执行保持关闭，除非另行批准。

## API（集成端可不使用网页）
- 邀请网址为 `https://<host>/connect#invite=<invitation>`。片段不应送给 HTTP 服务器、遥测或第三方。所有请求必须走管理员配置的规范 HTTPS 来源；局域网可使用内部 DNS 解析同一域名，不使用裸 IP 或明文传密钥。
- `POST /api/clients/register`，JSON `{"invitation":"<one-time-invite>","name":"Muse","version":"1"}`。不需要 Authorization、回调、scope、resource 或手填账号 ID。服务端在同一事务内完成登记和首把密钥签发；201 返回 `client_id`、`mcp_url`、`key:{id,client_id,access_key,expires_sec}`。名称/版本不参与身份判断，不能指定绑定主体或提升权限。
- 如需分两步，登记时发送 `"defer_key":true`；返回只可领取该客户端首把密钥的 `receipt` 和到期时间。五分钟内 `POST /api/clients/first-key`，JSON `{"client_id":"<returned-id>","receipt":"<receipt>"}`。回执不能调用 MCP、不能用于其他客户端、不可重放。响应丢失不重显秘密：请管理员在该客户端条目生成另一把密钥并撤销遗失项。
- 400/422：字段或形状错误；401：凭据无效、已消费、过期或已撤销；403：来源/权限不符；429：繁忙或被限速；503：服务端存储未就绪。切勿为解决 401 删库或去掉校验。错误排查仅共享时间、HTTP 状态和公开请求编号，不发送标头或正文里的秘密。

## 密钥管理
管理员在“接入客户端”下新建命名密钥，选择有效期；每个客户端可拥有多把独立密钥。访问密钥页显示所属客户端、到期/最后使用（分钟粒度）和状态。若要无中断更换，先新建一把，更新客户端并验证，再废弃旧密钥。“轮换”是原子替换，会立即使旧密钥失效；“废弃”保留记录且不可恢复；“删除”移除密钥记录，保留操作审计；撤销客户端使整个客户端的所有密钥失效。密钥原文只显示一次，数据库只存摘要；没有恢复原文的管理入口。

## 运维切换（不自动执行）
1. 在独立目录复制一致的 SQLite 备份（使用 SQLite backup API，不得丢弃 WAL），记录现网版本、入口配置、数据库校验和；离线试还原，比较账号/项目/需求/角色/审计和 FK 完整性，不向客户或 CI 复制生产秘密。
2. 在隔离候选验证 v17 迁移，HTTPS + 规范 Host/Origin；配置 CO_PARTNER_ORIGIN、受控 loopback 监听、静态目录。不暴露裸后端。用测试管理员和测试客户端检查项目和权限，确认 Web 登录仍正常。
3. 和操作者约定窗口及恢复方式；保留独立管理员登录，**不要用将失效的 Dot 机器凭据作为唯一控制途径**。获正式切换批准再停写，备份，迁移，启动，核对关键数据与权限。旧机器凭据不会自动升级。
4. 用仍有效的人类登录分别邀请 Dot、Muse，登记并通过各自安全输入界面保存新 key；逐个验证 read-only 或授权项目功能，旧凭据返回 401、旧换票路由不可用。没有真实客户端结果时不得宣称验收完成。
5. 失败保持写入冻结，停候选，恢复经过验证的原版本和原库，不在新 schema 上直接跑老二进制；恢复操作也可能带回旧凭据，保持隔离直至核对撤销记录并经授权重新开放。不得将生产备份提交至 Git；整个检查不启用自动任务。

## AI-native 与外部结案的接入顺序

已登记的 Access Key 与 Web JWT 不因工作流或外部结案升级而轮换、注销或重新登记。Mac 小O手动 helper v4 固定了三套明确的服务端形状：现役 dac4784（41/16）、核心 c355904（41/16，策略更新增加可选 migrate_run）、外部结案（42/16，Owner 专属新增 co_partner_requirement_close_external）。它仍仅授权原有 41 种客户端操作（16 只读、25 手动写）；精确发现新工具但不允许普通 Agent 本地 plan/read/apply 调用它。verify 的 tools 仍是41个受支持接口，在42服务上额外报告 server_tools 和 owner_only_tools。未知/变更的工具名、权限标记、输入字段与必填项仍拒绝发现；旧服务未公布新可选字段时拒绝提交该意图。外部结案通过真实人类项目 Owner 的管理入口完成，不伪造身份。

正式部署顺序：先隔离Mac真实Swift/TLS三套协议验收；按现有安装的同一公开 issuer/client profile 编译候选，Keychain命名空间与已保存条目完全不变。仅在授权部署时原位替换 helper 并验证旧实际服务仍可读/写，再按明确批准的备份和迁移方案升级核心或外部结案服务，验证相应精确协议及现有项目。失败不得自动重新登记、删除Keychain项或降级白名单。普通 Muse MCP 客户端继续使用原 Bearer Access Key，重新发现 catalog 可见服务端42接口，但 Owner-only 由服务端实际角色门禁拒绝，原41行为保留。

## Mac helper 手动写入：私有结果目录

手动 `apply` 仍必须提交与 `plan` 完全相同的原始请求字节、未过期的意图摘要、批准引用以及原幂等键。结果文件必须**尚不存在**，其父目录应是当前用户拥有的本地 0700 私有目录，且无扩展 ACL。推荐直接使用系统 `mktemp -d`，不需要手工解析符号链接：

```sh
result_dir="$(mktemp -d /tmp/copartner-result.XXXXXX)"
# 如果希望使用系统 per-user TMPDIR，亦可使用 result_dir="$(mktemp -d)"。
# 继续使用已经审批的 --intent、--approval-ref 和完全相同的标准输入；
# 仅将 --result 的值设为 "$result_dir/result.json"。
```

允许 macOS 固定的根级 `/tmp` 与 `/private/tmp`、`/var` 与 `/private/var` 两组等价拼写。helper 对字面系统别名核验 root 所有权、固定目标与 inode，再从固定根逐组件用 `O_NOFOLLOW` 打开物理目录；`/private/tmp` 是 root-owned 1777 sticky 共享锚点，不允许直接写结果。不是一般的 realpath 或任意符号链接支持；嵌套符号链接、非私有目录、已存在文件或链接、换 inode、扩展 ACL/硬链接均拒绝。提交前与原子无覆盖发布前均重新核验路径和保留项，结果只保存到已校验的 0600 文件，不进入 stdout/日志。

本地路径错误额外输出固定安全码，如 `RESULT_PARENT_NOT_PRIVATE`（请使用新 0700 私有目录）、`RESULT_PARENT_PATH_UNSAFE`（普通符号链接或目录不安全）、`RESULT_TARGET_UNAVAILABLE`（目标不为空或不可确认）、`RESULT_RESERVATION_CHANGED`（路径或私有保留项在过程中发生变化）。其他固定码区分路径形状、系统锚点、保留/存储/发布错误。错误不会回显提交路径、请求字节、凭据或结果正文；仍以 `Rejected before mutation` 和 `Write outcome unconfirmed` 两类阶段提示区分是否已发出业务调用。若已发出调用，先查真实项目/审计；如需人工重试，保持审批绑定、原请求字节与原幂等键，使用新的私有空目标，切勿自动重试或另造幂等键。此修复不改变 41/16 客户端、42 Owner-only 服务端发现、Access Key、原用户 profile/Keychain 命名空间或后端部署。
