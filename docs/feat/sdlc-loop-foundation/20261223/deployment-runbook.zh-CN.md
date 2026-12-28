# Co-Partner v1 部署与正式验收操作手册

> **历史基础设计（2026-12-23）**：原强制独立、先验证后审查契约仅适用于旧冻结流程。新建/更新项目策略及当前客户端以 [AI-native 现行流程与角色契约](../../ai-native-unified-agent/20261228/workflow.zh-CN.md) 为准；其余未被替代的安全、存储及证据约束保留。

**候选代码不等于生产发布。** 仅使用用户授权的Linux服务账户、Git仓库、认证提供方、外部执行器和网络。下列是真实部署前需确认的配置与可复现验收，不是已执行的部署。当前远端PR仍为原基线，未合并/发布。

## 1. 构建、备份与迁移

- Rust稳定工具链，固定 Cargo.lock。执行 cargo fmt --all -- --check、cargo test --workspace --locked、cargo clippy --workspace --locked --all-targets -- -D warnings、cargo build --release --locked -p co-partner-bootstrap。Python只用于独立工程测试与字典门禁，成品MCP服务无Python运行依赖。
- 独立受信Linux账户；SQLite数据库必须绝对路径、专用0700目录/0600文件，不能共享写入、链接逃逸。一个数据库/同一服务控制平面覆盖全局锁；不通过直接SQL更改业务状态。当前暂不支持其他平台存储安全降级，也未接PostgreSQL。
- 迁移0007前必须停止所有旧版二进制和本地CLI（旧版不识别配置代际）；升级后各新实例以DB代际CAS防止旧配置继续业务事务。备份使用受信SQLite一致性在线备份或停服务后冷备完整数据库；不要从活库仅复制主文件忽略WAL。备份加密/私有权限，游标签名密钥属于库内敏感数据，不提交Git。恢复后核验完整migration/schema指纹、完整性、当前配置代际和历史资源hold，不擅自清空待对账记录。
- 真实多机共享资源不得仅依赖单任务fence编号：外部目标需要自己的全局资源lease/fence、幂等和撤销语义。当前SQLite锁只能保护经本控制服务领取的合法执行，不直接控制设备或外部进程。

## 2. 受信启动配置与身份

- 本地开发仅使用受信OS launcher的 CO_PARTNER_LOCAL_STDIO=1、CO_PARTNER_PRINCIPAL_ID 和必要operator/admin开关，**不得暴露至网络/非受信进程**。
- 远程部署使用 serve-http，CO_PARTNER_HTTP_ENABLED=1、CO_PARTNER_HTTP_BIND=127.0.0.1:8080、精确 CO_PARTNER_OAUTH_ISSUER、CO_PARTNER_OAUTH_RESOURCE=https://<授权域名>/mcp、CO_PARTNER_OAUTH_JWKS_FILE=<canonical的operator-owned公钥文件>。仅接入TLS反向代理；限制严格Host/Origin、连接头部超时/大小、未认证频率和并发，禁止外部访问内部明文端口。每请求处理deadline≤60秒且不超过token有效期；反向代理须支持Streamable HTTP配置。
- 当前只接受预配置RS256 JWK、RFC9068风格at+jwt、精确issuer/sub/aud/exp/iat/可选nbf和co-partner:mcp scope，管理员额外scope与明确subject allowlist及HUMAN身份。真实IdP需发行兼容access token，issuer+subject逐个配给主体；不接收MCP参数自称身份或Bearer转传。真实账号/授权签发、域名证书、密钥轮换需用户确认。公钥轮换在受信配置进行；不得把实际token、私钥、真实账户信息写入仓库/日志/测试样本。
- Trusted CLI仅受信operator预配human/executor；项目OWNER和DEVELOPER/VALIDATOR/REVIEWER/VERIFIER分离。实际交付前检查撤权、旧token、错issuer/audience、不同项目隔离、慢body过期、Host/Origin注入、密钥轮换与真实TLS代理，确保拒绝非法后再开启业务访问。

## 3. 真实Git与外部执行链

- 受管独立可信checkout配置 CO_PARTNER_TRUSTED_GIT_URL 与 CO_PARTNER_TRUSTED_GIT_CHECKOUT，确保operator所有且无外部执行者写权限、无链接/替代对象/partial clone、完整Git对象。控制服务不自动clone/fetch/push。必须由授权外部同步管理器更新准确目标ref和各assignment work_ref；保留候选source ref至交付确认。外部执行者在独立、受限工作区用真实MCP领取并持续heartbeat，按execution_id/fence报告，不从需求内容提取任意shell命令或扩大权限。
- 先注册Project、冻结policy/requirements与DAG，管理员登记executor engine/capabilities。外部agent/runner按“查询可领取提示→work_item_claim→使用精确checkout/base/work_ref与允许路径→持续heartbeat→execution_report”循环。只有claim授权；列表不是授权、模型名不是身份。传输中断保持idempotency key；旧fence拒，不猜测是否成功，不自动重发不明外部操作。实际provider executor需真实账户及最小权限，由用户选择/授权，不自动执行Codex CLI或传真实账户。
- 验证者提供真实独立测试/CI；VERIFIER使用可信provider核对实际SHA/epoch/结论；reviewer独立评审并不能是累计代码贡献者。真实provider负例：同SHA新epoch旧run无效、CI迟到旧PASS不能覆盖新FAIL、权威CONFLICT保留、审批引用当前全部必需有效证据。

## 4. GitHub只读权威与交付

- CO_PARTNER_GITHUB_BINDINGS_FILE指向受信私有配置。明确真实repo URL/数值ID、workflow数值ID、精确文件路径、经过审计的immutable Git workflow blob OID、source=github-actions:<workflow_id>、check_key及allowed_events（push/workflow_dispatch）。候选形成后必须实际在assignment唯一工作分支启动新的workflow；push事件可能早于报告，通常需授权CI orchestrator主动workflow_dispatch，旧run/rerun不能冒充新候选。当前服务只读取官方Github HTTPS API、固定Host、不重定向，不触发dispatch或merge。
- 私有库需要用户批准的只读最小权限GitHub访问凭据，按deployment secret管理显式提供 CO_PARTNER_GITHUB_READ_TOKEN；禁止从用户MCP输入/现有账户中自动搜集凭据。验证真实API GET、可信GitHub仓库数值身份、workflow blob及可信传递依赖。重新配置workflow须经受信审批，不把候选自行改CI当合法结果。
- 真实外部merge/release authority配置 CO_PARTNER_GITHUB_DELIVERY_BINDINGS_FILE。delivery_prepare只记录确切候选、目标、当前门禁和OWNER授权，不执行真实外部写。授权外部人员/runner操作后，delivery_confirm重新观察可信外部事实与最新CI/审查。原型只有精确fast-forward或精确双亲、candidate tree不改变的merge；不推断squash/rebase。Release需已验证ARTIFACT完整摘要集合、可信构建来源、授权后新发布、精确tag与资产稳定读取；当前GitHub CI-only manager不能提供ARTIFACT来源，生产需明确可信制品提供方，禁止以任意现有Release替代。
- 外部事实已观测但门禁失效，应持久事实并留UNKNOWN；新有效CI+独立复审+明确OWNER reauthorize后才可接收同一效果，绝不重新merge/release。取消Run后实际外部事实保留并安全收尾CANCELLED而非DONE。无法证明no-effect的远端保持hold，不能以当下ref相等、客户端自称“已停止”或旧结果作释放依据。真实远端独立负面证明及未知效果对账需要provider协议/授权。
- 本地受信Git merge no-effect只适用于operator独占目标ref且外部执行方已停止，授权前后完整reflog摘要及确切ref重复核对；移动再撤回仍不能判无效果。

## 5. 生产验收步骤（需现场权限后逐项执行）

1. 用户选择目标Linux服务机、专用账户、数据路径及可信Git checkout；确认仅测试项目，不直接使用实际业务仓库。
2. 用户确认真实身份提供方/域名/TLS代理及专用只读GitHub授权和CI workflow。完成真实访问与失败边界测试，验证TLS与JWKS更新。
3. 创建受信registry generation、项目角色及独立executor/validator/reviewer/verifier，分别真实登录；确认global资源端自己的lease/fence生效。
4. 真实外部agent或runner通过公开MCP协议完成开发、实际Git工作分支、真实CI、独立review、真实外部候选merge；仅在用户授权的测试repo/ref操作，不触碰正式发布目标。验证重试、同SHA新epoch、撤权限、过期、重复键和网络断开。
5. 在授权测试repo验证真实Release及独立构建产物摘要、provider故障和未知结果/真实否定对账；不能仅用本地fixture或CI绿代替。
6. 测真实多客户端、规模/延迟、长时稳定和备份恢复；记录原生/网络端到端/外部服务证据。最后独立审核T01–T18与安全/合规门禁，用户明确确认发布范围。任何未完成项不认定生产GO。
