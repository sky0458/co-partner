# T01–T18 验收证据与未完成边界（本地候选）

按正式工作流/测试设计。以下是隔离云 Linux + SQLite/Git fixture/native RMCP 的实测，不等同实际远程生产验收。**41项MCP入口全部实调 != 生产发布条件通过。**

| 测试 | 当前状态 | 已有证据与仍需验证 |
|---|---|---|
| T01–03 | 本地通过 | 项目、需求版本、激活冻结、并发CAS、权限及幂等 |
| T04 | 本地加强 | 32真实独立stdio进程同时claim一胜，两个实际独立Git worktree及work_ref不串写 |
| T05 | 本地通过 | 真实进程强杀及全进程退出，60秒真实到期后restart自动reaper、一次性审计、持久PENDING |
| T06 | 本地通过 | 真实断开重连、原始完整回执、同key异参拒绝 |
| T07 | 部分 | 真实过期后旧fence heartbeat/report/evidence均拒，REVIEW组合待扩展 |
| T08 | 部分 | 项目私有锁/保留对账，真实共享全局资源manager待接 |
| T09 | 部分 | 实际延迟重试新fence、代码修复循环、冲突窗口阻塞及策略修正恢复；次数耗尽及各阶段异常待扩展 |
| T10 | 本地通过 | 累计贡献者排除、多人独立审查、权威新证据失效和重审 |
| T11 | 部分 | Git真实新候选epoch2、依赖回退/越权路径负例；同SHA新epoch和多节点完整anchor流程待实测 |
| T12 | 本地通过 | NEEDS_INPUT原子决策/合法回应后恢复原阶段、暂停与取消对账 |
| T13 | 部分 | MANUAL_ACCEPT精确候选、撤授权、目标变化、无Git副作用；真实可信merge/release未接 |
| T14 | 部分 | 受信本地OS launcher/私有SQLite/角色边界；实际回环HTTP RSA签名、issuer/sub独立认证；真实外部IdP/TLS部署待验 |
| T15 | 本地通过 | 真实SQLite WAL/FK/busy、reopen/rollback、实际唯一约束及完整schema指纹 |
| T16 | 部分 | native stdio真实41工具+82 schema、HMAC游标；实际HTTP多客户端隔离、限额及Origin/Host/body否决；真实远程部署待验 |
| T17 | 未通过生产 | 真实外部执行、真实CI提供方与实际交付未集成；fixture不可替代 |
| T18 | 部分 | 本地事务rollback/实际进程崩溃及真实DB重开；外部durable intent恢复待实测 |

任何未通过项不得以mock、fixture或编译绿冒充生产验收。远端PR仍保持原版本，当前本地候选不合并、不正式发布。
