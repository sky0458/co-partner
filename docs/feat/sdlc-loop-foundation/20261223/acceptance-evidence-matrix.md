# T01–T18 验收证据与未完成边界（本地候选）

按正式工作流/测试设计。以下是隔离云 Linux + SQLite/Git fixture/native RMCP 的实测，不等同实际远程生产验收。**41项MCP入口全部实调 != 生产发布条件通过。**

| 测试 | 当前状态 | 已有证据与仍需验证 |
|---|---|---|
| T01–03 | 本地通过 | 项目、需求版本、激活冻结、并发CAS、权限及幂等 |
| T04 | 本地加强 | 32真实独立stdio进程同时claim一胜，两个实际独立detached Git worktree文件隔离；原生代理交接另用独立checkout及assigned work_ref |
| T05 | 本地通过 | 真实进程强杀及全进程退出，60秒真实到期后restart自动reaper、一次性审计、持久PENDING |
| T06 | 本地通过 | 真实断开重连、原始完整回执、同key异参拒绝 |
| T07 | 部分 | 真实过期后旧fence heartbeat/report/evidence均拒；真实60s REVIEW自然到期后完整旧审查拒，独立对账及真实等待后合法新fence恢复 |
| T08 | 部分 | 受信canonical global key+项目allowlist+SQLite持久配置代际；实际跨项目竞争一胜/转移、撤权后PENDING持锁、重授不复活、真实STOPPED才释放、项目私有锁/持久对账；外部物理设备执行端仍需尊重 fence |
| T09 | 部分 | 实际延迟重试新fence、代码修复循环、冲突窗口阻塞及策略修正恢复；实际DEVELOP与VALIDATE transient失败、REVIEW自然过期，对账/真实延迟后新fence；次数耗尽BLOCKED、取消并新Run恢复；实际外部执行故障仍待生产验收 |
| T10 | 本地通过 | 累计贡献者排除、多人独立审查、权威新证据失效和重审 |
| T11 | 部分 | Git真实新候选epoch2、依赖回退/越权路径负例；实际相同Git SHA的新epoch拒旧记录/旧证据审查，GitHub provider fixture拒历史run；实际A/B两依赖独立验证审查DONE、真实Git祖先合并与anchor完整交付DONE |
| T12 | 本地通过 | NEEDS_INPUT原子决策/合法回应后恢复原阶段、暂停与取消对账 |
| T13 | 部分 | MANUAL_ACCEPT精确候选、撤授权、目标变化、无Git副作用；真实隔离Git merge完整正例、late FAIL保留事实与重审重新授权；GitHub只读merge/release adapter已接，实际公网provider/真实release未验 |
| T14 | 部分 | 受信本地OS launcher/私有SQLite/角色边界；实际回环HTTP RSA签名、issuer/sub独立认证；真实外部IdP/TLS部署待验 |
| T15 | 本地通过 | 真实SQLite WAL/FK/busy、reopen/rollback、实际唯一约束及完整schema指纹 |
| T16 | 部分 | native stdio真实41工具+82 schema、HMAC游标；实际HTTP多客户端隔离、限额及Origin/Host/body否决；真实远程部署待验 |
| T17 | 未通过生产 | 真实原生Dot两独立主体通过真实MCP完成合成需求领取、Rust TDD开发、独立验证和review、隔离Git交付（见phase-27）；真实外部GitHub CI/Release、生产IdP/TLS与实际用户仓库尚未验收 |
| T18 | 部分 | 真实业务写未提交时实际kill并全量回滚、同key重试唯一；本地事务rollback/实际进程崩溃及真实DB重开；外部durable intent在全部服务关闭后真实隔离Git目标更新、新进程确认；实际独立确认进程在fact commit/settle之间被杀、跨进程重启恢复; 双并发同key精确回执/一次事实；取消时pending执行对账后终止。真正外部网络操作故障对账待验 |

任何未通过项不得以mock、fixture或编译绿冒充生产验收。远端PR仍保持原版本，当前本地候选不合并、不正式发布。
