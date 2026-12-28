# 真实外部完成与替代结案
- 状态：独立实现候选，已通过本地 Release/真实入口/Mac 兼容验收；2026-12-28。尚未合并、部署或操作现役需求。
- 问题：旧需求可能已在 Co-Partner 外真实完成，或旧方案已由新方案根因替换。当它仍处于 DRAFT/READY，重跑、伪造开发/审查/Test或标普通 DONE 都会扭曲事实。独立历史导入不能改变原需求当前状态，直接归档只隐藏而不结案。
- 决定：仅实际 HUMAN 项目 OWNER 可显式选择 EXTERNAL_COMPLETED（外部完成）或 SUPERSEDED（已被替代），在同一事务追加特定不可变需求版本的外部结案记录、真实记录时间、可选确知的外部发生时间、理由和 1–20 个 HTTPS 证据指针。它是 Owner 声明，不是 Co-Partner 自动认证外部证据。当前 head 可由此派生两个独立终态；真实平台 Run DONE 保持原义。只接受尚无当前运行的 DRAFT 或没有执行/候选/对账/外部副作用的完全排队 READY；READY 在双 CAS 下取消原计划和 Run，保留全部事实，不创建任何执行/审查/Test/交付。不可通过新激活复活已结案版本；新内容版可显式重新开始。原历史需求、run及证据不删除。
- 验收：Owner、角色与项目隔离，版本/Run CAS、幂等、并发 claim 与结案排他、安全回滚、不可伪造旧验收；MCP/HTTP/WS/前端详情列表一致、分页/统计不混入平台 DONE，真实旧数据库仅新增空表。先完整验证、再交付。
- 备选：重跑已完成开发不符合用户要求；直接将旧run改DONE会伪造证据；仅归档不表示外部真完成；仅历史导入不更新原需求。均不采用。

## 真实入口
- 在工作台的需求详情打开当前 head，只对可结案的真实 HUMAN Owner 显示“外部结案”；显式选择外部完成或被替代、填写事实及证据指针并确认。历史详情显示对应不可变版本的外部结案；尚无结案的新版本可正常激活。
- MCP 工具新增 `co_partner_requirement_close_external`（服务端42工具/16只读）。普通 Agent 不获得 OWNER 权限；Mac helper 固定对外仍41工具/16只读，不能调用此 Owner-only 工具。下面是契约形状示例，不是对现役需求的操作指令：

```json
{
  "project_id": "<project UUID>",
  "requirement_id": "<requirement UUID>",
  "expected_revision": "1",
  "expected_version": "1",
  "idempotency_key": "<unique key, 16-128 printable characters>",
  "disposition": "SUPERSEDED",
  "reason": "Owner attests the old approach was replaced by the linked result.",
  "evidence_refs": [
    {"label": "Replacement result", "uri": "https://example.invalid/replacement", "sha256": null}
  ]
}
```

READY 还必须传入当前 Run 的 `expected_run_revision`；DRAFT 不得传入。可选 `occurred_at` 为确知且不晚于记录时间的 RFC3339 时间；不确定则省略。证据链接必须 HTTPS、无用户信息/查询/片段，最多20项，不自动抓取或宣称已经独立认证。重复发起同一内容仅可使用原 idempotency key。显式重新编辑生成新需求版本，而非重写旧结案。

## 隔离验收实证
- Rust 77 项、Python18 项、前端10 项、格式/Clippy、双配置四层架构与词典/schema 指纹检查通过。新增真实 MCP 脚本覆盖角色、版本/Run双CAS、幂等与不合法输入、三轮独立进程 claim/closure 排他竞态、旧版本保留、新版激活、状态统计及无伪造业务事实。
- 真实 TLS/Chromium：Owner DRAFT外部完成、READY替代结案、Reader前端禁用和直接HTTP拒绝、旧run真实 CANCELLED、旧结案版本不能再激活、历史/新head一致、现有Web admin和原Access Key/JWT/WS/MCP、60秒人工/lease旧门禁均通过。
- 真实 Release 10k任务、20份延迟样本：P95热读48.4ms、实际MCP提交到浏览器可见59.2ms、Rust fixture HWM175240KiB；核心 c355 同机48.5ms/62.2ms/153500KiB。原预算不放松，重型页面分页和权限撤销仍通过。
- 真实隔离 v18 迁移：原47表、26行逐表一致，新增空结案表及2索引/2触发器，新增迁移账本记录；SQLite integrity/FK通过，48表服务健康204。旧可执行文件拒绝新账本；真实旧快照恢复健康204。原有迁移不修改。

## 客户端兼容、发布与回退
- Mac helper v4r2 对旧dac4784的41/16、核心c355904的41/16（policy_update可选migrate_run）、此候选42/16三套精确catalog均通过真实Mac arm64 Swift6.3.3+合成存储/TLS wire。保留原41项客户端接口，扩展工具不可由普通Agent的本地调用白名单执行，错绑定/旧schema/未授权输入均拒绝。真实原Keychain命名空间和公开配置相同，现役helper与Keychain未改。标准Muse继续原Bearer，服务端实际角色校验。
- 隔离验收源码包（51830字节）SHA256 `ecdfd357a04f3418257db45531afc6e233968d93284f27d245618fa011dbaccc`；Mac已核验候选Mach-O（315408字节）SHA256 `1ca725ba818b483fe235e61c4a9687fc2c5893e89ac1e44c86a234e03a17c324`。不是现役安装结果。
- 经Owner批准后，先备份helper并替换候选、用旧服务验证原接口及仍有效的Keychain凭据；不重新登记、不轮换密钥。停写及一致性备份，验证逐表数据、权限及原入口，然后按批准范围升级服务端。新 schema 和新 workflow 数据不直接复用旧二进制；仅在明确无新写入的情况下用核验过的原快照回退，发生新写入先保存完整新库并分析，不能静默丢数据。现役历史需求的外部声明必须由真实Owner另行执行，不由开发/部署脚本自动代填。
