# 原生 OAuth / 并发 Worktree / 独立阶段与人工审核：资格说明

以用户批准一次交付的三个需求为准；原 V3 d1311fd、先前 a5da159 已有功能保留。新版本不增加独立服务或数据库。以 Git SHA 与工件 SHA256SUMS 为准。

## 可复跑门禁
- `cargo test --locked --workspace`、fmt、严格 Clippy、四层架构门禁、中文数据库字典与真实迁移。
- `scripts/native_oauth_e2e.py`：隔离真实 SQLite、TTY 初始化/口令、独立 owner/角色、TLS 发现、实际标准 OAuth 授权、客户端与资源绑定、错误 PKCE/CSRF、独立刷新撤销与并发重放、原 V3 RSA 入口；真正 Chromium 工作台授权与 WSS；官方 MCP SDK 接入和独立令牌；重启恢复及明确备份授权失效。依赖仅在测试环境，不安装至正式服务。
- `scripts/migrate_v3_e2e.py`：独立 V3 程序生成非空库，经 0008–0013 保全全部旧表旧列值，然后从一致性副本恢复原 V3。
- `scripts/mcp_stdio_smoke.py --validate-schema / --human-browser / --delivery-caps`、`scripts/mcp_http_smoke.py`、`scripts/observer_browser_e2e.py`、`scripts/mcp_concurrent_reaper.py`：41 工具、旧协议、原 UI/WSS、角色/租约/工作树及真实独立人工审查合成测试。

所有真实账号/证书只在临时测试库生成，测试本人不是 Rui。实际现有部署、Pingap 证书及路由、真正 Muse/Dot 产品支持、真人 OWNER 的真实身份和决策、ARM64 现场容量与正式切换并不由这些测试代替。独立张飞审核与最终工件、现场验收结果另列。

## 已实测的候选证据（非现场）
- 隔离云 x86_64 Debug 本机完整流程通过：真实 TTY 初次管理员与已存在 OWNER 合法绑定、老 RSA/JWKS 独立、标准发现、PKCE/CSRF/resource/redirect 负例；官方 MCP SDK 1.29.0 自动 OAuth 发现/登录/41工具、原生 Chromium 工作台登录/WSS/退出；旋转和并发重放、独立撤销、admin scope 缩小、慢请求撤销后不泄露数据；真实旧备份恢复前授权失效、机器秘密不可复活、纯原生启动无需旧密钥。
- x86_64 调试构建一次实际全流程（测试 Chromium、TLS bridge、同时编译其他工件）：冷启动 508.86ms，单 Rust 进程全流程峰值 163892KiB、累计 CPU 5.92s；授权表单口令核验样本 538–774ms、成功 token 样本约 8–58ms；重启后 RSS/HWM 56240KiB。并发 16 个真正 TLS 请求全部 200，临时 TLS bridge 端到端尾部约 1.09s，包含其排队与握手，**不代表104上的延迟SLA**。没有 JVM/额外身份进程。
- 真 V3 非空库迁移 0008–0013：旧 28 表 18 行全部旧列值完整、SQLite integrity/FK 正常、从备份用原版重新查询成功。
- 独立复跑隔离实际 TLS 请求并分离临时 TLS 反代：16 并发真实 MCP 本机受控 loopback HTTP 读全 200，样本 20.88–66.54ms；全流程冷启 428.35ms，口令核验样本 434.81–507.04ms，token 3.99–46.45ms，峰值 136128KiB、累计 CPU 5.05s。两项相互验证，仍是 x86_64 Debug 云端小样本；实际 ARM64 要单独测。完整 63 Rust、41 MCP、严格 Clippy、审核和工作树真实租约、WebSocket 及旧库恢复均通过。

## 独立账号生命周期补充门禁
0013 增量，不改既有迁移。验证上一候选实际 0012 的已登记账户迁移至 0013；无恢复摘要时拒绝恢复，现密码重认证后私有 TTY 首次建立恢复证明、同一 UUID/issuer/sub及角色。真实 Chromium 本人改密、原生登录限速与当前口令校验；真实 TTY 的私有恢复凭据一次性轮换、禁止非OWNER/跨账户/旧凭据再用、并发CAS与失效旧code/access/refresh/WS、独立其他主体与旧V3仍可用。灾备锁住全部原生账号，拒绝使用较旧备份废弃秘密配合独立可信最新 checkpoint 的恢复路径，未验证者保持隔离。

- 0013 真实程序复验：独立上一候选的实际 0012 native 管理员库，迁移时恢复摘要/checkpoint 为 NULL，直接恢复被拒；本人旧口令在实际 TTY 通过后首次旋转换密及生成恢复证明/checkpoint，旧 UUID、issuer、subject、admin 属性及项目角色完全保持。真 V3 迁移 0008–0013 和独立备份恢复同样通过。
- 真 Chromium 的本人现口令改密、旧授权撤销；真实 TTY 正常改密、禁用后本人原 OWNER/admin 恢复、跨账户/错误/旧凭据重放和非OWNER恢复被拒，独立主体/旧V3不受影响。另用真实较旧 SQLite 备份（早于口令轮换）锁住旧登录；独立保全的最新非秘密 credential checkpoint 与较旧库不匹配时，即使提供旧恢复凭据也拒绝，保持隔离。
- 最终恢复版本本机完整 OAuth/TLS/官方SDK/Chromium/灾备和纯原生模式再次通过。隔离 x86_64 Debug、16并发实际私有loopback读全200，样本25.72–67.19ms；该次真实临时TLS bridge含握手排队、尾部1.28s；全流程 单 Rust 进程峰值135544KiB、累计CPU 5.64s、冷启567.49ms；无额外身份服务。实际 ARM64/Pingap 和真人产品接入仍须独立现场验收。

## CP02 独立审核补充：实际执行停止与工作树回收

独立验收发现先前只按租约终结扫描物理回收，会在外部进程未真实停止时删除干净工作树。统一全部物理回收入口；异常/取消/到期/撤权均保留 PENDING，必须有绑定具体终结执行/fence 的独立 OWNER STOPPED 对账；NO_EFFECT、NEEDS_INPUT 不自动回收。正常 verified SUCCEEDED 仅在无待确认外部操作及实际非force干净检查下回收。执行者必须先真实结束所有子进程再提交正常完成。服务无不受管真实进程终止能力，不能把 fence 当 kill。

云端真 Git SHA1/SHA256、同仓两个独立 Registry 并发及同幂等领取、真实活 OS worker 取消后目录保留、fixture 操作者实际终止该进程后独立证明并回收、正常成功保留分支、失败与到期仅 STOPPED 后回收、NO_EFFECT 保留、临时真实目录锁与持久化退避边界、dirty/ignored/assume-unchanged 隐藏数据保留均验证通过；通过同一行持久写权限重检消除晚创建与重复清理。作用域独立 repo attestation 修正同样由此实测覆盖。独立目标测试63.02秒，含最终隐藏索引负例的全 65 Rust 并行测试为 65/0/0（领域21项64.69秒）；严格 Clippy、架构与字典门禁通过。既有 native OAuth/Credential/DB 0013 基线保持，不改迁移，不部署生产。

## Web-first 0014 管理与独立空白运行库

真实浏览器、真实本机TTY和隔离TLS反代中验证：首次管理员一次性授权旋转、错Origin/CSRF拒绝、首次原子消费；真正第二真人在独立浏览器自行接受邀请和建立口令；新建项目、改名、真实所有者和项目角色、独立审阅员/执行器档案；需求Markdown/验收条件、版本追加、归档恢复及实际可信基准SHA激活、不自动执行。修复切换管理分类时旧topic数据污染新表，最终真实浏览器零JS异常。官方 MCP Python SDK 原生标准 OAuth、S256、41工具及独立代理项目访问通过。

扩大真实负例：普通真人拒绝管理员scope及越权项目变更；明确授予另一真人管理员及撤回时旧个人授权立即失效；另一管理员也不得停用最后项目OWNER；正在运行的需求拒绝归档；主体修改/停用、邀请幂等和撤销、授权家族/client撤销及旧token/refresh拒绝；一次性秘密的幂等回放仅返回非秘密事实，实际数据库按值核验无明文密码、access、refresh、setup、邀请、恢复或客户端secret。使用同一个真实合成HTTPS issuer开启另一隔离空白数据库，上一实例access和机器secret失效，真实并发setup仅一人成功，初始化消费后不可再次签发；旧测试库不被删除、不被新实例读取。正式104仍需另行受控加密备份和准确现场验收，云端不操作真实身份或实际旧库。

## 独立审阅整改：实际可登录身份、邀请生命周期、新库仓库配准

同一候选事务内校验有效真人原生登录、管理员和 OWNER 的最后可用身份；旧V3未启原生-only且未完成Web初始化时保留既有行为。实际降权原子撤销未消费邀请，登录停用、改密和灾备同时废止未消费邀请；持久撤销后重新授予不复活。灾备恢复亦清除未消费旧 setup 授权，需由本机受控操作员重新明确签发。普通项目角色不可越过状态/实际登录条件；保留真正可登录的最后本人，不伪造 IAM 审核历史。

真实 Chromium／TTY／HTTP竞态及官方MCP SDK回归入口 `scripts/web_admin_e2e.py`：只列出预登记的可信仓库 URL、拒绝任意 URL、旧UUID不授新UUID、未绑定可编辑草稿但无法激活；受控操作员为新UUID明确绑定后实际重启，浏览器回读、选择可信基线、冻结真实SHA，代理只手动领取并实际生成独立Git工作树；实际独立真人 EDITOR 在受限视图选择仓并保存草稿，仍无OWNER激活权。测试空项目 grants 预登记、竞态降权/邀请消费、再次授予后旧邀请拒绝、TTY最后有效OWNER/admin保护、停用其他账号后其历史principal不能冒充仍可登录的OWNER。同域全新库拒绝旧 access／机器secret；灾备拒绝恢复前已发出的旧setup；真实并发初始化仍只有一人成功。真实旧库和104不在这些操作范围。精确候选执行结果独立记录，不以构建或云测试代替正式ARM64设备及实际用户验收。
