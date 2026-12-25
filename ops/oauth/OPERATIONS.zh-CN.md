# Co-Partner 原生 OAuth、并发工作树与独立审核：配置、验收、回退

本版本基于 V3 d1311fd / 联合候选 a5da159，三项一次交付。授权服务器、资源服务器、业务、静态工作台都在同一 Rust 进程和 SQLite 中；不安装 Keycloak、其他身份提供服务、JVM、额外数据库、Python 服务或定时任务。老 V3 Dot 的 RSA/JWKS 资源入口保持独立并兼容。

## 1. 正式部署前的受控配置

- 现有系统继续监听 104 的 `127.0.0.1:18442`，18441 与现有生产容器不动。Pingap 保留私有 HTTPS、准确 Host/Origin、WSS Upgrade 与 WebSocket 子协议；禁止通过转发头构造身份，禁止公开后端端口。
- 使用真实独立 HTTPS origin（例如用户批准的私有域名与实际端口），以 `CO_PARTNER_NATIVE_OAUTH_ORIGIN=https://<真实域名[:端口]>` 配置；不含末尾斜杠，资源为同 origin 的 `/mcp`，授权签发方即此 origin。原 V3 的 `CO_PARTNER_OAUTH_ISSUER` / `RESOURCE` / `JWKS_FILE` / 原管理员子集配置原样保留。两套资源、issuer 和入口不可相同，也不会相互回退。
- 新安装确实无旧入口时显式 `CO_PARTNER_NATIVE_ONLY=1`，并且不设任何旧 RSA/JWKS 或外部 federation 配置，无需伪造旧密钥。默认仍要求完整旧配置以防误伤。上个候选的外部 federation 适配仅为源码兼容，默认禁用；`CO_PARTNER_FEDERATED_PROFILE` 与内置配置互斥。正式本次**不启用外部配置**。
- 数据库目录及实际文件沿用私有 0700/0600，禁止共享账户与不可信读写。TLS 只终止于信任的本机反代；防止 HTTP 降级、Cache、Callback 查询串、Authorization/Set-Cookie、表单 body 及 OAuth 响应秘密进入反代日志。所有操作只在实际管理员被授权的终端进行，不能让代理、后台任务或第三方替代真人。

## 2. 真实本人首次初始化、恢复现有 OWNER（无 OWNER_TOKEN 死循环）

先在停写且已备份的私有**复制库**演示。使用真实服务账户/受控 OS 操作员与同一真实配置（包括现有受信 Git 与资源注册配置），手动打开私有交互终端。以下用 `$BIN` 与 `$DB` 表示两个实际绝对路径，`$SITE` 为已核实 origin。仅由真人执行：

```sh
export CO_PARTNER_LOCAL_OPERATOR=1
export CO_PARTNER_NATIVE_OAUTH_ORIGIN="$SITE"
"$BIN" oauth-init "$DB"
"$BIN" oauth-enroll-admin "$DB" <管理员登录名> <真实姓名或显示名>
```

1. 首次初始化要求精确确认 `INITIALIZE NATIVE OAUTH`，固定 issuer、创建内置公开浏览器客户端；无默认密码、默认管理员或自动授权。
2. 真实系统所有者交互确认 `ENROLL <登录名>` 并私下输入两遍自选长口令，不回显，禁止写入命令行、环境变量或聊天。Argon2id（m=19456KiB,t=2,p=1）随机盐摘要持久化。第一次独立管理员登记返回不可变 UUID；重复管理员创建拒绝。此身份仅有明确的全局管理职责，**没有任何旧项目 OWNER 成员权**。
3. 如实际旧 OWNER 的合法 OAuth 凭据不存在，由真实系统所有者先在授权环境只读核验既有真人 UUID、显示名、issuer/sub、真实人员对应关系及已存在 OWNER 成员清单；未知、非真人、非 OWNER 或无法确认即停止。不要从聊天昵称猜测身份。
```sh
"$BIN" oauth-recover-owner "$DB" <已核验的原OWNER-UUID> <本人的新本地登录名>
```
此时程序显示真实旧身份、当前项目名单并等待本人精确输入 `BIND OWNER <UUID> AS <登录名>`，随后在本机不回显地设置本人专属密码。提交前再次验证完整身份与成员集合的快照。仅多绑定一个 native 认证手段，原 issuer/sub、UUID、项目角色、历史与权限均不修改；不自动提升 admin；不允许覆盖任何已有登录绑定。此入口没有 HTTP/MCP 暴露、拒绝非 TTY，依赖受保护操作系统权威、真实操作员和本人合法身份核验。审计含 UUID、操作类型和时间，不含密码、令牌。无法独立确认身份时不以此代签。
4. 真人专用本地 console（不是给代理的客户端）：
```sh
"$BIN" oauth-register-human-console "$DB" <唯一console-id> http://127.0.0.1:17170/callback <本人UUID>
```
本人确认客户端及回调。已登记、已启用的 HUMAN 同时为授权者/主体，不能绑定给其他人。标准本机回调允许仅端口变化、主机/路径完全相同。使用任何合法支持预登记与 S256 的本机 MCP 客户端；也提供可选的 `local_owner_console.py`（用户客户端，需要 Python MCP SDK 1.29.0，并非服务运行依赖）。运行时通过浏览器本人登录授权，不复制 token：
```sh
# 在该真人的本机专用 Python 环境安装官方 MCP SDK（不要在服务实例安装）
python3 -m pip install 'mcp==1.29.0'
python3 local_owner_console.py --resource "$SITE/mcp" --client-id <console-id>
# 受信 HUMAN 管理员才可以自行显式指定 --admin；OWNER 本人无需 --admin
python3 local_owner_console.py --resource "$SITE/mcp" --client-id <console-id> --tool co_partner_project_member_set --args-file <本人审阅的本机JSON>
```
客户端用真实 OAuth 发现、PKCE 及动态本机端口回调，严格核 iss/state。调用写工具前展示参数并要求本人确认，退出时撤销授权；token 仅在本进程内存。持有真实 OWNER 的原成员权限，经正常 `co_partner_project_member_set` 使用当前 revision 批准新主体的具体项目角色；真实全局管理员另用 `co_partner_executor_register` 等依法定职责执行。禁止把真人 console、密码或 token 提供给代理、禁止猜测旧主人。对于独立 HUMAN 审核员可通过同一私有 TTY 使用 `oauth-enroll-human`（没有 admin/项目角色），由现有 OWNER 授予 REVIEWER，另由独立管理员登记人工审核能力。

## 凭据自助变更、恢复与独立检查点

- 初次真人登记/OWNER 绑定会在本人受保护交互终端**仅一次**显示高熵随机恢复凭据（256-bit）及非秘密随机 credential checkpoint。恢复凭据妥善私下保存（例如独立加密密码库）；绝不粘贴到聊天、命令参数、环境变量或过程日志。SQLite 仅存其 SHA-256 摘要，非可逆加密；密码仅 Argon2id PHC。所有数据库备份仍须加密、限权。凭据不进入自动化输出或普通日志。
- 当前已登录的真实 HUMAN 可在工作台点击“修改密码”，输入当前及新口令，强制同站 Origin、本次 bearer、当前口令再次认证和持久限速。HTTP 绝不发放、显示或重置恢复凭据；原保存的独立恢复凭据仍有效。改密之后全部原 native 授权（包括本人此前授权的代理授权家族、尚未消费 code、access、refresh、活跃 WS）失效，须重新登录授权。其他真实授权者和机器凭据不受正常改密影响。旧 issuer/subject 与项目角色保持不变。
- 本人本地完整旋转（同时换密码和高熵恢复凭据），或忘记/禁用后真实同一管理员/当前 OWNER 恢复：
```sh
"$BIN" oauth-change-password "$DB" <本人登录名>
"$BIN" oauth-recover-login "$DB" <本人登录名>
"$BIN" oauth-account-checkpoint "$DB" <本人登录名>
```
第一条真实当前口令重认证，不允许改其他账号；第二条要求独立已保存的恢复凭据，且该本人仍为既有 native admin 或当前实际项目 OWNER。先检查精确已登记身份和角色、确认该本人，再输入不回显的原独立恢复凭据与新口令；不接受任意 UUID、普通非OWNER复权或仅凭本地操作员声明。原子撤销原授权家族、更新 Argon2id/恢复摘要和单调代次；新恢复凭据只显示一次，旧值不能重复使用。任何主体、issuer/sub、原权限或 admin 标志均不得改动。缺恢复证明则不自动恢复。
- 增量迁移 0013：先前 native 账户 recovery_digest NULL 不提供强行恢复；已启用且能证明原口令的本人应执行正常本地改密，建立首个独立恢复凭据和 checkpoint，历史角色不改。若原来无恢复凭据且已遗忘密码/禁用，须独立真实治理，不能靠 UUID、猜测账号或借用代理权限开启。现有 104 的 V3 不曾建立 native 账户。
- 每次登记或改密/恢复都更新非秘密 credential checkpoint UUID 和单调 credential revision，并落审计。日常备份创建不执行失效命令，保留实际运行；在独立可信加密备份/审计记录中同时留存实际最新 checkpoint（正常 web 改密后也通过私有 TTY `oauth-account-checkpoint` 读取、保全真实最新记录）。锁住的恢复库不会提供其 checkpoint 供照抄。
- 灾备恢复必须在隔离态先核对**恢复前独立可信最新**审计/credential checkpoint，而不是信任较旧备份本身。恢复命令默认锁住全部 native 账户，不复活旧密码或旧授权；恢复真实本人只输入真正从分别保全的最新记录取得的 checkpoint，程序要求与恢复库一致，再验证该本人独立恢复凭据。较旧备份早于有效轮换时，即使持有旧恢复凭据，也不能用最新 checkpoint 通过。缺最新可信见证、旧摘要与当前凭据不一致即保持锁定：选择最新已验证加密副本或由实际负责的独立治理重新确认，不从聊天猜测或凭本地 UUID 接管。普通非Owner的失效账号由真正OWNER在正常授权路径中重新核实、明确登记/授权；不恢复原隐藏权限。

## 3. Muse / Dot 独立客户端及标准协议

核实真实产品版本、支持的 OAuth 客户类型、合法 redirect URI、client_id 预登记方法。MCP 允许预登记；本机不接受未知客户端、动态无限注册或未经核实的 CIMD URL 获取，不为猜测中的产品生成永久凭证。

独立 EXECUTOR 由受控操作员为真实产品创建普通身份（现有本机 `provision-executor`，使用 native issuer 并由真实 OWNER 授予项目角色）。每客户端有独立 actor，不继承真人权限：
```sh
"$BIN" provision-executor "$DB" <新的唯一EXECUTOR-UUID> "$SITE" <真实独立产品subject> <真实产品显示名>
"$BIN" oauth-register-public "$DB" <独立client-id> <准确redirect-uri> <已登记真人授权者UUID> <EXECUTOR-UUID>
# 若产品明确要求机密授权码客户端：
"$BIN" oauth-register-confidential "$DB" <独立client-id> <准确redirect-uri> <真人UUID> <EXECUTOR-UUID>
# 若真正是无人值守且能安全保管秘密：
"$BIN" oauth-register-service "$DB" <独立服务ID> <EXECUTOR-UUID>
```
实际本机命令要求精确确认。机密客户端随机高熵 secret 仅在本人私有终端展示一次，安全保存，禁止日志/聊天/配置提交；库仅保存 SHA-256。机器 grant 使用标准 client_secret_basic/post + client_credentials，短期 access，无 refresh，不代表真人。公开/机密 interactive 客户端授权者在浏览器明确确认；发放的主体是独立 EXECUTOR，不可能因真人授权者是管理员而获得其 admin/OWNER 或人工审批资格。实际权限始终由项目成员、阶段能力与冻结/当前策略控制。

- RFC 9728 资源元数据 `GET /.well-known/oauth-protected-resource/mcp`（401 challenge 含 resource_metadata 和 scope）。
- RFC 8414 `GET /.well-known/oauth-authorization-server`，RFC 9207 authorization response `iss`；不声称 OIDC ID Token 或 OpenID discovery。
- `/oauth/authorize` 只允许登记 client_id、精确 URI、code + S256 PKCE + state + 精确 RFC 8707 resource；本人浏览器明示授权，短期一次性 cookie/CSRF，防跨站及 iframe，限制请求和 Argon2 并发。
- `POST /oauth/token` x-www-form-urlencoded authorization_code / refresh_token / 允许的 client_credentials。授权码 60 秒；access 300 秒，refresh 闲置 30 天、授权绝对 180 天，旋转后旧 access 停止、旧 refresh 或 code 被重放则事务性销毁该家族，不影响另一客户端；不扩大 scope。刷新同样指定精确 resource。
- `POST /oauth/revoke` RFC 7009。已登记客户端可撤销自己授权，已失效/不存在令牌幂等，不撤销其他独立客户端。RFC 7662 的在线资源端判断在同一 Rust 进程内部执行，不额外暴露公开内省接口；MCP/HTTP/WS 均重验授权和当前角色。
- 本人私有管理 `oauth-disable-client DB CLIENT` 只撤销指定客户端所有家族、不可恢复旧 secret；须新 ID 正常登记。必要时 `oauth-disable-login DB LOGIN` 原生登录失效/授权撤销，不修改任何旧角色或旧凭据。必须先确认另有合法本人管理员/OWNER 恢复路径，不得禁用唯一可用身份或冒充。
- 请核对真实客户端是否兼容；在标准支持尚未知时只标注未验收，保留当前 Dot 原连接。不要替用户人工审阅或自动调度、领取、派发。

## 4. 并行工作树和人工审核

`CO_PARTNER_GIT_REGISTRY` 为受控 JSON，记录 repository_url、checkout、workspace_root、projects（明确的项目 UUID）。每个受信仓独立私有 checkout 和专用空根（0700），目录不重叠；禁止外部请求任意决定路径、协议、仓。需求冻结授权 repo/ref/SHA；每次有效领取服务端独立分支及目录，幂等重试使用原租约。基线变动拒绝；工作目录严格由独立执行 ID 推导，准备路径前后在 SQLite 写事务校验 fence。所有物理回收统一走有界退休流程：已正常验证且执行者明确完成的 SUCCEEDED 可在检查无外部待确认操作后回收；撤权、取消、过期、异常报告仅使 fence 失效，**绝不代表机器上的 worker 已停止**，其 PENDING 目录必须保留，直到实际独立 OWNER 核实旧进程已停止、以绑定同一执行/fence/终结时刻的 MANUAL_ATTEST/STOPPED 证据完成对账。不能自审；单独 NO_EFFECT 仅确认无外部副作用，不证明进程停止，NEEDS_INPUT 也可能仍有本地进程，均保留待真实操作员核实处理。该服务不会尝试杀死不受管理的远端/本地进程。Git 证明、准备、回收统一遵守同仓互斥与跨进程锁；回收在最新持久化权威校验、原目录及双向Git标记、拒绝隐藏索引标记、非force干净检查之后执行，保留分支。不删除分支或自动 merge/push。脏目录、忽略数据或未知身份安全保留；暂时锁忙最多六次，1/2/4/8/16 秒从实际失败时间退避后保留。管理员须避免在受管 checkout 上绕过协作锁并行执行维护操作；状态异常先核实真实进程、目录和分支再记入审计。
工作台 WS 查任务、准确进度及 SHA。真实独立 HUMAN 对 REVIEW 候选亲自领取、检查证据、在租约内主动选择通过/退回、填写理由、提交并回读；续期或过期后须合规对账才能再领。DEVELOP/VALIDATE/REVIEW/DELIVER 冻结各阶段能力，并在活跃策略变动、撤销、再领、心跳和操作中复核。历史不改写。

## 5. 一次切换及回退

1. 正式维护前停旧写入，保存 V3 可重开的数据库一致性备份（SQLite Online Backup API，不拷贝活跃 WAL 的单独 db），完整校验 SHA、integrity_check/FK、角色、项目、Run/审核审计计数、旧程序及静态包/配置。私有文件 0600，目录 0700，加密限权。
2. 已批准的同 SHA ARM64 候选先在另一个 loopback 端口和复制库演练 0008–0013 增量迁移、恢复、实际 TLS、WS/MCP、容量；不要误用本机模拟身份作为 Rui，旧路径原样验收。强制保持自动执行关。
3. 同一批准窗口切换 18442 与静态包，可信 Pingap 内部转接；真人初始化/恢复其身份并使用真实客户端验收，分别测原 Dot、native Muse、native Dot、人工独审、41 个工具、并发及进度。未实际完成的现场项不得称通过。
4. 切换前可完全恢复备份副本。接受新业务写入后不可盲目旧版覆盖恢复，应先冻结、备份新库、由有权人员审核对账及受控迁移。若恢复的是含 native OAuth 的备份，**不准先开放新入口或启动外部请求**；真人执行 `oauth-invalidate-grants DB` 并确认 `INVALIDATE ALL NATIVE GRANTS AND LOGINS`，使所有历史 access/refresh/code/未完成授权失效，同时锁住所有 native 登录并禁用所有非工作台客户端（包括机器凭据，避免较旧备份让撤销凭据复活）。独立核对最新已撤销账户、真实角色与审计，先禁用不再可信的恢复账户；之后仅可新登记已重新核实的客户端 ID，并由真人重新授权。原 V3 Dot 不受 native 失效操作影响。
5. 新服务资源预算由真实 ARM64 上测量，不引入额外身份服务进程。云端 x86_64 资格证明与现场容量、真 Muse/Dot、Rui 决定是不同门禁。

## 6. 空白实例 Web 首次初始化与图形管理（0014）

本版本支持新的空白实例。实际旧运行库重置由系统所有者另行批准并执行；不得在开发、验收阶段触碰真实104。备份是隔离、限权、加密的回退副本，不挂载到新服务、不允许通过旧账号/令牌读新实例。停旧服务后用 SQLite Online Backup 完整一致备份、核对加密恢复、确认旧 WAL/SHM 已隔离后，创建新的绝对路径、私有目录和空库。禁止将旧 DB/WAL/SHM、旧 JWKS、旧OAuth签发/客户端配置复制回新实例。设置 CO_PARTNER_NATIVE_ONLY=1 和精确固定 canonical HTTPS origin；旧兼容代码仍在，仅显式配置使用，与这次新实例不同。不允许旧 JWT、旧 rubick、旧 Dot access/refresh、旧机密客户端凭据继续认证。

受控本地一次执行（真实部署操作员私有交互TTY，禁止代理代签或在聊天索取setup code）：

    export CO_PARTNER_LOCAL_OPERATOR=1
    export CO_PARTNER_NATIVE_ONLY=1
    export CO_PARTNER_NATIVE_OAUTH_ORIGIN='https://<实际可信域名及端口>'
    "$BIN" oauth-setup-issue "$NEW_DB"

本人核对确切新空库与 HTTPS origin 后输入 ISSUE WEB SETUP，获得仅十分钟有效的随机一次性授权。未消费时可以在同一受控 TTY 显式旋转；已有业务、身份或已完成初始化一律拒绝再次签发。该授权不进URL、环境变量、日志、普通备份或聊天；数据库持久化仅不可逆摘要。打开实际 HTTPS 首页，输入授权、本人登录名/显示名以及自选长密码。真实首次管理员事务中原子检查空库并消费，只有一个并发请求成功；无默认密码或首访者自动授权。初始化成功后永久关闭 setup，同一页面仅一次显示恢复凭据及非秘密独立 checkpoint，请本人保存在独立安全位置。默认进入正常登录，明确选择“管理员登录”请求标准 admin scope；普通账号不能获取该权限。

所有管理读取走既有认证 WebSocket 观测通道（分页、版本与权限隔离）；Web 修改经同站 HTTP、真实短期OAuth token、业务Domain CAS/幂等/审计执行，不启用自动任务分发。操作界面含：
- 项目：新建明确指定真实 OWNER（全局管理员不自动继承已有项目角色）；实际 owner 可改显示名、追加策略版本、停用/启用。仓库及项目默认ref不原地修改，冻结历史不可变；需求级可信仓库和Base Branch仍独立配置。真实Git目录/外部证据提供者继续由部署操作员以受信registry配准，网页不能自行读取任意服务器路径。管理员仅可选择由操作员登记的 URL。空库初始化后仓库配置可使用明确的空 `projects: []`（允许列出 URL，但无项目执行授权）；原库项目 UUID 不可作为新库 UUID。新建项目后页面显示新 UUID 和“待操作员绑定”，操作员在已受控 `CO_PARTNER_GIT_REGISTRY` 的准确仓库条目中明确加入该新 UUID 并以受控方式重启同服务。例（路径均必须是本机实际已核验私有目录）：

    [
      {
        "repository_url": "https://github.com/real-owner/real-repository",
        "checkout": "/private/verified/clone",
        "workspace_root": "/private/verified/isolated-worktrees",
        "projects": []
      }
    ]

仅下一步将 `projects` 改为准确的新 UUID 列表，不允许通配符或从旧实例猜测；确认文件所有权和安全权限、目录互不重叠。不会重新改项目身份。随后 Web 回读“已绑定可信仓库”，需求中选择实际仓库与 Base Branch；原生新实例没有明确基线及该项目的受控绑定时，即使直接调用 MCP 也拒绝激活。可先保存草稿。这里是唯一额外 OS 仓库配准工序；不会自动 clone/fetch/merge/push、读取无关目录或启自动执行。
- 人类：一次性24小时邀请，经实际目标本人自设密码/恢复凭据，管理员不代持；独立人类审阅员由不同真人按权限登记；代理建立独立主体及能力档案。更正显示名、明确授予或撤回另一真人的管理员资格（撤销其旧个人授权；降权原子废止其未消费邀请，即使以后恢复管理员也不可复活），停用主体并撤销其关联授权/有效执行资格；不删除审计或角色历史，不允许停用自己或最后有效管理员/项目OWNER。原生-only及Web完成初始化的库中，最后 OWNER 与管理员均按真实有效本人登录（principal、native login均启用、未灾备锁定）计算；本机登录停用也执行同一终局保护，成员管理不能以仅保留历史principal或已停用本地登录绕过。改密、登录停用及灾备锁定同时撤销未消费邀请。显式灾备锁定允许暂时锁住全部登录，但不允许自动恢复旧秘密。停用主体是永久状态，不能重新启用并复活旧凭据；若确需重新参与，以新的独立真人/代理身份走正规邀请及授权。
- 成员：真实项目 OWNER 添加、替换或撤销角色，决定仍由原 Domain 授权和审计；执行失效只切断 fence，工作树继续依据独立真实停止对账安全回收。
- 需求：创建、修改正文及验收/引用、版本、优先级、选择 Base Branch、激活冻结 SHA、查看进度，取消/暂停/恢复、独立停止对账、待决策。删除表达为归档；有未终结轮次必须先取消并完成合法对账，已归档可还原，既有版本、候选提交、审阅、审计不删除。MCP列表不再提议已归档需求，直接历史查询仍保留，修改/激活须先恢复。
- OAuth 客户端与授权：以实际独立代理主体注册精确回调的 PUBLIC/CONFIDENTIAL 或仅机器 SERVICE；机密秘密/邀请仅第一次响应显示，不存明文；丢失即撤销重新注册。更新回调或 secret 不能悄悄修改旧信任绑定，须新客户端 ID；撤销指定客户端或授权家族，旧凭据立即失效。Web管理本身必须是独立实际真人工作台授权，代理不能冒充后台管理。
- 正常自动化任务仍关闭。没有Python运行依赖，测试用脚本仅用于真实回归；管理日常无需CLI，初始 setup授权和灾备恢复仍由受控本机操作员保护。

如需回退，必须由实际用户再次确认恢复范围。新实例接受新业务写入后不得盲目覆盖恢复旧库；冻结并备份新运行库、独立对账；旧加密副本不自动恢复授权或开放。实际ARM64/Pingap/用户首次授权需独立现场验收。
