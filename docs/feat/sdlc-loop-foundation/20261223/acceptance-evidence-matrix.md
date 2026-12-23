# T01–T18 验收证据与未完成边界（本地候选）

按正式工作流/测试设计。以下是隔离云 Linux + SQLite/Git fixture/native RMCP 的实测，不等同实际远程生产验收。**41项MCP入口全部实调 != 生产发布条件通过。**

| 测试 | 当前状态 | 已有证据与仍需验证 |
|---|---|---|
| T01–03 | 本地通过 | 项目、需求版本、激活冻结、并发CAS、权限及幂等 |
| T04 | 部分 | 32真实SQLite并发claim一胜，跨进程stdio及多个隔离worktree完整场景仍需 |
| T05 | 部分 | 持久租约重开、expired fail closed；常驻背景自动reaper待完成 |
| T06 | 本地通过 | 真实heartbeat单调序列/原始幂等 |
| T07 | 部分 | 撤权/fence与迟到心跳和报告拒绝；旧fence完整report/evidence/review组合待扩展 |
| T08 | 部分 | 项目私有锁/保留对账，真实共享全局资源manager待接 |
| T09 | 部分 | 实际延迟重试新fence、代码修复循环；策略冲突/次数耗尽及各阶段异常待扩展 |
| T10 | 本地通过 | NEEDS_INPUT原子决策/合法回应后恢复原阶段 |
| T11 | 部分 | Git真实新候选epoch2、依赖回退/越权路径负例；同SHA新epoch和多节点完整anchor流程待实测 |
| T12 | 本地通过 | 累计贡献者排除、多人独立审查、权威新证据失效和重审 |
| T13 | 部分 | MANUAL_ACCEPT精确候选、撤授权、目标变化、无Git副作用；真实可信merge/release未接 |
| T14 | 部分 | 受信本地OS launcher/私有SQLite/角色边界；真实HTTP远程身份待实现 |
| T15 | 本地通过 | 审计seq和分页、敏感摘要不保存凭据 |
| T16 | 部分 | native stdio真实41工具+82 schema、HMAC游标；HTTP多客户端/限额待实现 |
| T17 | 未通过生产 | 真实外部执行、真实CI提供方与实际交付未集成；fixture不可替代 |
| T18 | 部分 | 本地事务rollback/真实DB重开；进程崩溃/外部durable intent恢复待实测 |

任何未通过项不得以mock、fixture或编译绿冒充生产验收。远端PR仍保持原版本，当前本地候选不合并、不正式发布。
