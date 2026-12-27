> 历史版本验收记录，仅供审计，不是当前客户端接入步骤。当前说明见 [访问密钥](../access-keys.zh-CN.md)。

# Web 登录会话、授权后台及历史补录

本版对已部署 520f7ab 运行库做**增量**迁移 0015、0016。不是重新初始化、清库或重置身份。原有独立 MCP OAuth 客户端、项目、任务、签发密钥以外的配置和授权照常；不创建定时任务、不自动领取或执行，也不改变现有人工审核角色。

## Web 登录与机器 OAuth 边界

- 正常 Web 页面统一使用已经本人注册的 Co-Partner 登录名和密码。账号初始化仍需本机真实操作员一次性短时授权；既有已初始化库不会重开首次入口。
- 首次 Web 登录时，服务端在受保护本地 SQLite 库中以操作系统随机源生成独立 256 位签发密钥。使用固定 HS256、独立 `typ=cp-web+jwt`、`iss=<canonical HTTPS origin>/web-session`、`aud=<canonical HTTPS origin>/ui`，随机 jti 与独立公开会话 ID。绝对有效期七天，不滚动延长。JWT 只写 Secure/HttpOnly/Path=/、无 Domain 的 SameSite=Strict `__Host-cp_web_session` cookie；浏览器不保存 bearer 到 localStorage、sessionStorage 或 URL。
- 同源 HTTPS 登录与写入（包括 WS 一次性握手票据）须通过确切 Host、Origin、独立随机 CSRF。管理员管理依旧服务端按当前身份、真实授权/项目角色与数据库事务重验。管理角色不等于项目 OWNER。MCP 客户端只能使用原标准 OAuth 的独立短 access token 与受控旋转 refresh/client-credentials；Web JWT 不能访问 MCP、不能签出 OAuth 授权或替代人类 Review。原有明确配置的非 native 资源入口仍受原独立身份与信任方案限制。
- Web JWT 验证签名、算法、issuer/audience/type/key ID、subject、jti、绝对时间、当前真实启用真人及角色、密码修订号、会话黑名单。保存 jti 与 CSRF 的单向摘要，不保存原 JWT。密码修改、停用、管理员角色变更、项目权限撤销、退出/手动撤销会话使相关 Web JWT 失效。服务端每次敏感调用重新检查，相应已连接 WebSocket 也在活动查询前后和空闲周期复核；最长约三秒复核空闲 WebSocket。多页面共享浏览器 Cookie，不共享明文 JWT。
- 管理工作台的 Web 登录会话页可撤销自己的会话，管理员可查看及撤销当前保留的其他受管会话。签名密钥紧急轮换需实际管理员本人重新验证当前口令与确认，原有 Web 会话全部撤销，新的密钥立即生效；机器 OAuth 不因 Web 专用签名密钥轮换而变化。黑名单维持至原绝对到期，真实审计独立保留。登入阻止暴力尝试：Web、OAuth 共享现有全局每分钟40次、单账号每分钟8次口令验证预算和密码哈希并发上限，错误显示不区分账号是否存在。
- 当前全局最多保留4096条未到期会话（含黑名单），单账号128条未到期、24条活跃。达到限制须等待到期或撤销活跃会话；不提前删未过期黑名单。七天会话不能保证遭盗的 JWT 在发现前无法被滥用；应立即撤销该会话、必要时轮换 Web 密钥/本人密码。不要把原 JWT、会话 cookie、口令、恢复凭据、私有签发密钥提交聊天、Git、日志、命令参数或工单。
- 必须维持 canonical HTTPS，反向代理不得记录 Authorization、Cookie、Set-Cookie、密码/登录请求正文及带授权码的查询字符串，不应向外开放受信的 loopback 应用明文端口。Web JWT 密钥是私有库的一部分，受原目录0700/数据库0600等存储保护；备份必须加密，不可把包含密钥的 SQLite 导出共享。
- 备份回退：本版上线前做一致性私密 SQLite 加密快照（包括 WAL/SHM 状态的一致性，使用 SQLite backup API 并核验完整性/FK），保留当前旧服务二进制、静态资源和环境配置。新版迁移后不要用旧程序直接打开已升级库。任何较旧库恢复可能包含已撤销旧授权/旧凭据；灾难恢复按已有 `oauth-invalidate-grants` 真实操作员流程，在重新开放入口之前使旧授予、客户端和登录 fail-closed，Web JWT 签发密钥及会话同样失效，按独立最新凭据checkpoint/审计重新核验恢复。正常升级无需注销原机器授权、不得清空当前数据库；回退另行审阅实际恢复后的身份与权限。

## 历史补录（管理员本人明确确认）

管理工作台 → 历史补录 → 上传经过整理、不含秘密的 JSON。每批最多 20 个项目/200 条任务、规范内容最大480KiB；提交另有 HTTP 大小限制。文件中的实际 owner ID、关联执行方式**不会被浏览器静默信任**。管理员通过实时搜索选择当前真实启用真人，逐项决定独立元数据、明确关联现有同标识同仓库且本人有 OWNER 权限的真实项目，或采用真实 OS 可信仓库配置建立正常项目。新项目 UUID 不是原有项目的 UUID；还需要实际部署操作员按现有受保护 Git registry 配准才能建立工作树/激活，不会自动访问磁盘目录或外部 Git。

示例（仅合成结构；真实事实以已核验的清单为准）：

```json
{
  "batch_id": "11111111-1111-4111-8111-111111111111",
  "projects": [
    {
      "key": "fixture-project",
      "name": "示例历史项目",
      "repository_url": "https://example.invalid/fixture-project",
      "owner_principal_id": null,
      "link": {"mode": "metadata"},
      "tasks": [
        {
          "key": "external-fact-1",
          "title": "外部候选已交付",
          "external_status": "CANDIDATE_DELIVERED",
          "completed_at": null,
          "evidence_at": "2025-01-01T00:00:00Z",
          "source": "真实独立证据描述",
          "source_url": "https://example.invalid/evidence",
          "commit_sha": null,
          "ci_url": null,
          "notes": "候选不代表正式部署或实机通过"
        }
      ]
    }
  ]
}
```

外部状态：`COMPLETED`、`CANDIDATE_DELIVERED`、`DEVICE_UNVERIFIED`、`PARTIAL`、`UNKNOWN`。完成时间有实际完成证据才填写且不晚于证据时刻；未知填 null，不从导入时间倒推。提交哈希仅完整40/64位小写合法哈希，证据URL不含凭据、查询或片段；无证据链接可填 null。仓库 metadata 不表示访问权限。

生成服务端预览后核对实际项目关联、变更数量和摘要。预览由当前真人、批次及实际关联计划绑定十分钟，输入或已关联项目状态变化必须重新预览。本人一次明确确认后全部原子提交；相同请求可幂等回读，不重复生成事实；如管理员明确委托给其他真实 OWNER 且从未取得该项目任何成员资格，首次及重放仅返回本人原批次标识、成功状态及原请求摘要；不显示项目、条目或权限。此受限回读须由该批真实创建审计证明。任何曾有成员权限后撤销者继续拒绝回读。不覆盖冲突内容，不在权限撤销后重放敏感回执。外部事实与软件内真实 Requirement/Run/Lease/Review/Delivery 完全分离，`HISTORICAL_IMPORTED` 不是正式 DONE，不会创建伪造执行/审阅/交付、工作树或自动任务。历史项目可从统一项目导航查看独立目录及列表、状态、证据、外部完成日期、补录真人和审计。未绑定明确标识。受授权管理员且具有实际关联 OWNER 权限的人可对历史任务逻辑归档/恢复，事实及原来源不删除。需要后续转为可信普通项时使用新批次、同一历史标识及元数据、明确关联，不能把外部历史任务变成伪造的正式执行。

## 现场升级验收

真实操作员保留现有服务身份、canonical HTTPS、loopback 绑定、受信 Git registry；不要把合成测试账号/路径/授权带到现场。在云端复验 schema 字典、旧 520 非空库迁移前后旧表值、现有 OAuth access/refresh 与41 MCP接口、全 Rust/静态前端及真实浏览器负例；目标 ARM64 架构包与同一源提交绑定。现场保留私密加密备份并核验、部署及健康检查后由真实管理员登录，检查现有身份、项目和机器客户端仍在。最后通过真实本人 UI 对真实已核验历史清单预览并确认。合成测试通过不代表真实用户的部署/补录已执行。
