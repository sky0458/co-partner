# 任务观察台：接口、运行与验收

## 用户流程
从同源 HTTPS 工作台登录，先看实际数据的项目、需求和代理。点击指标卡按该状态筛选；在列表和看板间切换，共用筛选、排序、页码、选中的需求与同一条订阅。当前看板只画出**当前页**内的状态，不是全项目总量；总量取自服务端。点击标题打开详情，Esc 回到原行。手机使用底部导航和侧滑详情。外观有亮、暗、随系统三档。本页没有领取、审批、执行或开关调度的入口。

- 草稿：当前需求没有 Run，不可领取。
- 待执行：已有正式激活的 ACTIVE Run、还没有 execution；**不等于当前人一定可领取**。详情通过原领域 `work_item_list(eligible_only=true)` 判断当前身份的资格；当下一页未排除时显示待确认。
- 进行中/暂停/取消中/取消/完成：来自最新 Run，不以进度百分比推断。关注项是实际阻塞、需输入或未关闭决策。过期租约不能显示为活跃代理。
- 详情使用当前需求原始数据、版本、验收、Run/工作项、可用候选提交、执行、证据（包含 CI 的来源与核验）、审查、发现、交付、决策和审计。当记录不存在，不把它当作已通过。

## 权限与通道
所有业务观察均走 `/observe` WebSocket；不从浏览器读数据库，不以 HTTP 轮询代替订阅。首次/重连均由同源 `POST /ui/session` 携 OAuth bearer，复用原 MCP 身份映射；服务返回单次使用、20 秒、限定路径的 HttpOnly / Secure / SameSite=Strict cookie。首次 HTTPS 会话不等于后续无限制读；WS 的项目查询在数据库事务内检查当前授权并限制到原 token 的有效期。不要把 bearer 放入 URL、日志或本地存储。浏览器只在显式登录后将它保存在本页内存；刷新页面需要重新登录。运行端需已有可信同源 HTTPS；反向代理转发 Upgrade，不能将 Rust loopback 端口暴露公网。

客户端发 `subscribe`（订阅 ID、请求 ID、类型化查询）、`unsubscribe` 和 `ping`，不接受写操作。先发全量页面 snapshot，随后发送有序 delta：upsert/remove/order，meta，base/version/seq。身份变更清理缓存，断网保留上次快照并标记不可视作当前结果，重连重新授权/取得新 snapshot；去重、refcount、跳号重订和最多 8 个活动查询防止乱序/重复。后端只保留有限上次页面，写入有超时和单帧上限，慢端断开重新同步。SQLite 审计位点及最近租约到期作为内部失效信号（不发送给用户）；同进程提交后唤醒，外部进程更改由轻量位点复核补偿。权限撤销、JWT 到期与离线是不同状态。

## 构建与部署边界
在仓库根编译 Rust，在 `frontend-svelte/` 独立构建 SvelteKit 静态产物。工作台只消费现有 Co-Partner 业务数据；目录、筛选、分页和详情禁止跨未授权项目。原有 MCP 入口、41 个工具、所有写入与持久化语义保持不变；架构仍是入口→服务→领域→基础设施。运行期无需 Node、构建工具或 CDN。不改变任何现有实例的监听或调度配置。

## 可复现实验
1. `cd frontend-svelte && npm ci && npm run check && npm run lint && npm test && npm run build`，使用 Node 24。
2. 仓库根 `cargo fmt --all -- --check && cargo test --locked --workspace && cargo clippy --locked --workspace --all-targets -- -D warnings && cargo build --locked --release -p co-partner-bootstrap`，按原 CI 执行全部架构与 MCP 门禁。
3. 在已有浏览器与 Python 测试依赖的 Linux 隔离环境，`python3 scripts/observer_browser_e2e.py target/release/co-partner --performance`。如使用受信任的现成 Chromium，可指定 `OBSERVER_CHROME` 的绝对路径，否则先在前端目录执行 `npx playwright install --with-deps chromium`。
4. 此脚本只启动本机测试 issuer、临时数据库和 TLS 代理。业务数据变化由实际 MCP 提交；仅 10,000 条压测样本由测试事务预置。登录、切换、详情、两身份隔离、订阅、丢线重建、实际绘制和有限 DOM 用真实 Chromium 检查。当前用例含真实 Git 基线、独立开发者的领取及心跳、代理目录中的活跃执行，以及在详情打开时实际授予/撤销读权限。性能输出分开记录筛选输入→可见和变更→可见，不能拿 API 返回时间代替。测试数据与隔离机结果不等于私有实例真数据验收或生产发布。
5. 独立实例验收需另行核对候选 SHA、签发主体、项目可见范围、实际 Run/Task/Evidence、浏览器登录和筛选结果；不应复制长期身份凭据，不应授予更多角色、启用调度或替用户发起业务操作。


6. 可使用 `--screenshots /absolute/private/fixture-ui` 保存本次真实浏览器的桌面浅色和手机深色截图；图中仅有临时测试数据，不包含令牌。
