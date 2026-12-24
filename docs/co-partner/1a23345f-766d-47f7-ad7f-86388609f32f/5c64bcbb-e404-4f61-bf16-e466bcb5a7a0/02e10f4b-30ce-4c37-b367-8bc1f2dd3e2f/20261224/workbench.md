# 任务观察台：接口、运行与验收

## 用户流程
从同源 HTTPS 工作台登录，先看实际数据的项目、需求和代理。点击指标卡按该状态筛选；在列表和看板间切换，共用筛选、排序、页码、选中的需求与同一条订阅。当前看板只画出**当前页**内的状态，不是全项目总量；总量取自服务端。点击标题打开详情，Esc 回到原行。手机使用底部导航和侧滑详情。外观有亮、暗、随系统三档。本页没有领取、审批、执行或开关调度的入口。

- 草稿：当前需求版本没有 Run，不可领取。
- 待执行：已有正式激活的 ACTIVE Run、还没有 execution；**不等于当前人一定可领取**。详情通过原领域 `work_item_list(eligible_only=true)` 判断当前身份的资格；当下一页未排除时显示待确认。
- 进行中/暂停/取消中/取消/完成：来自当前 head_version 的最新 Run，不以进度百分比推断。关注项是实际阻塞、需输入或未关闭决策。过期租约不能显示为活跃代理。
- 详情使用当前需求原始数据、版本、验收、Run/工作项、可用候选提交、执行、证据（包含 CI 的来源与核验）、审查、发现、交付、决策和审计。当记录不存在，不把它当作已通过。

## 权限与通道
所有业务观察均走 `/observe` WebSocket；不从浏览器读数据库，不以 HTTP 轮询代替订阅。首次/重连均由同源 `POST /ui/session` 携 OAuth bearer，复用原 MCP 身份映射；客户端每次换票生成唯一 UUID v4，通过 X-Co-Partner-Attempt 请求头发送；201 JSON 返回同一 nonce 与随机单次 proof（20 秒，no-store）。无身份 Cookie。WebSocket 在同源 TLS 握手的 Sec-WebSocket-Protocol 提供固定协议名、attempt、proof；服务端仅选择固定协议名、核验同一尝试并原子消耗 proof，不把 proof 或 bearer 放在 URL。已消费、超时、错绑与已注销的票据均无效；注销会尝试 DELETE 同一 nonce，取消请求与短期 tombstone 防止迟到签发。客户端 epoch/sock 检查防止旧响应和旧连接影响当前会话。每主体16个票据/取消标记，全应用256个；原每主体/全局连接限额保留。反向代理禁止记录 Authorization、Sec-WebSocket-Protocol 证明或换票响应正文。首次 HTTPS 会话不等于后续无限制读；WS 的项目查询在数据库事务内检查当前授权并限制到原 token 的有效期。不要把 bearer 放入 URL、日志或本地存储。浏览器只在显式登录后将它保存在本页内存；刷新页面需要重新登录。运行端需已有可信同源 HTTPS；反向代理转发 Upgrade，不能将 Rust loopback 端口暴露公网。

客户端发 `subscribe`（订阅 ID、请求 ID、类型化查询）、`unsubscribe` 和 `ping`，不接受写操作。先发全量页面 snapshot，随后发送有序 delta：upsert/remove/order，meta，base/version/seq。身份变更清理缓存，断网保留上次快照并标记不可视作当前结果，重连重新授权/取得新 snapshot；去重、refcount、跳号重订和最多 8 个活动查询防止乱序/重复。后端只保留有限上次页面。统一所有Topic的snapshot/delta先按真实UTF-8序列化，超过原768KiB物理帧时按Unicode边界拆为最多256KiB原始JSON片段的part帧（外层转义后仍低于768KiB）；4MiB逻辑包上限。每批共享2秒写入预算。只允许当前socket、订阅ID、request、seq的有序片段在客户端完整合成，并原子更新同一逻辑页面；缺失/乱序不提交部分内容。合法多帧不重连、不改变页码/筛选/total。超过合理逻辑页、单连接12MiB或全局32MiB缓存计费（序列化值及每行预留1KiB）以明确订阅错误返回，不引起断连循环；全局最多4个投影/序列化/发送批次。慢端断开重新同步。SQLite 审计位点及最近租约到期作为内部失效信号（不发送给用户）；同进程提交后唤醒，外部进程更改由轻量位点复核补偿。权限撤销、JWT 到期与离线是不同状态。detail meta 包含当前正文版本；body 查询绑定 project/requirement/version/page，始终重新授权、验证当前 head_version，按 8192 个 Unicode scalar 分页（每页最坏 JSON <64KiB）。版本改变拒绝旧页，客户端重置第一页；需求切换、权限丢失或离线时正文不再显示。历史运行、验收及证据继续独立分页。目录中的超长Git目标引用不截断，显示按需读取入口，通过projectRef按8192 Unicode scalar完整分页。任务列表展示活跃代理代表及精确独立主体数；详情activeAgents Query绑定当前版本，分页查看每个活跃代理及执行数量。完整项目、代理目录分页可选择超过筛选下拉首次100条的项。下拉跨页只显示通用已选项，不缓存旧主体的项目/代理名字。选中项目与代理分别经当前授权WS子查询确认仍可读且启用；撤权时清相应筛选和详情。退出、票据超时、新登录清身份相关选区、关键词/防抖、详情及引用。按稳定排序后的JSON UTF-8累计字节及请求行数共同划页，页组512KiB；检查实际序列化后不超过640KiB，保留WebSocket envelope/delta余量。合法最大验收条件文本、审查/执行/问题等记录不被截断，异常长交付目标引用按有序分片表示。

## 构建与部署边界
在仓库根编译 Rust，在 `frontend-svelte/` 独立构建 SvelteKit 静态产物。工作台只消费现有 Co-Partner 业务数据；目录、筛选、分页和详情禁止跨未授权项目。原有 MCP 入口、41 个工具、所有写入与持久化语义保持不变；架构仍是入口→服务→领域→基础设施。运行期无需 Node、构建工具或 CDN。不改变任何现有实例的监听或调度配置。

## 可复现实验
1. `cd frontend-svelte && npm ci && npm run check && npm run lint && npm test && npm run build`，使用 Node 24。
2. 仓库根 `cargo fmt --all -- --check && cargo test --locked --workspace && cargo clippy --locked --workspace --all-targets -- -D warnings && cargo build --locked --release -p co-partner-bootstrap`，按原 CI 执行全部架构与 MCP 门禁。
3. 在已有浏览器与 Python 测试依赖的 Linux 隔离环境，`python3 scripts/observer_browser_e2e.py target/release/co-partner --performance`。如使用受信任的现成 Chromium，可指定 `OBSERVER_CHROME` 的绝对路径，否则先在前端目录执行 `npx playwright install --with-deps chromium`。
4. 此脚本只启动本机测试 issuer、临时数据库和 TLS 代理。业务数据变化由实际 MCP 提交；10,000 条压测样本和一条显式终态 DONE 历史 SQL 投影夹具由隔离测试事务预置（不宣称真实交付）。另通过实际 MCP 激活、取消、更新需求，检验 v2 草稿的新旧版本隔离。登录、切换、详情、两身份隔离、订阅、丢线重建、实际绘制和有限 DOM 用真实 Chromium 检查。当前用例含真实 Git 基线、独立开发者的领取及心跳、代理目录中的活跃执行，以及在详情打开时实际授予/撤销读权限。另设独立压力主体，用真实MCP登记101个最大合法字段项目、101个最大合法字段代理、25个最大合法标题活跃任务并检查三Topic真实浏览器多片snapshot、一次授权新增大delta、撤权、断线重新登录、目录尾页和超长引用完整访问；真实多连接压测全局预算且释放订阅后恢复，不改变全局帧上限。同一 Chromium context 两标签登录，延迟旧登录响应、快速重登、并发票据、重放、取消和 nonce 错配均实测；完整 256KiB（多字节、NUL、转义/换行）按页逐字比对，正在阅读时切换新版本及撤权检测。性能输出分开记录筛选输入→可见和变更→可见，不能拿 API 返回时间代替。测试数据与隔离机结果不等于私有实例真数据验收或生产发布。
5. 独立实例验收需另行核对候选 SHA、签发主体、项目可见范围、实际 Run/Task/Evidence、浏览器登录和筛选结果；不应复制长期身份凭据，不应授予更多角色、启用调度或替用户发起业务操作。


6. 可使用 `--screenshots /absolute/private/fixture-ui` 保存本次真实浏览器的桌面浅色和手机深色截图；图中仅有临时测试数据，不包含令牌。
