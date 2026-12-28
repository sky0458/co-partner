"""Generate human-readable Chinese schema documentation and check its coverage."""
import argparse
import hashlib
from pathlib import Path
import re
import sqlite3
import tempfile

ROOT = Path(__file__).resolve().parents[1]
DOC = ROOT / "docs/feat/sdlc-loop-foundation/20261223"
SCHEMA = DOC / "schema-design.sql"
MIGRATIONS = ROOT / "migrations/sqlite"
DICT = DOC / "data-dictionary.zh-CN.md"
FINGERPRINT = MIGRATIONS / "schema.sha256"
TABLE = {
    "requirement_external_closures": "需求外部结案事实：由真实授权 OWNER 记录特定不可变内容版本已在外部完成或被替代，保留证据来源及原运行取消关联，绝不伪造平台 DONE。",
    "web_jwt_signing":"独立浏览器 JWT 私有签发密钥；仅本机保护库访问，轮换使旧会话失效。",
    "web_jwt_sessions":"浏览器独立七日会话与持久撤销黑名单；仅保存标识摘要、绝不保存原 JWT。",
    "web_jwt_events":"浏览器会话新增、撤销、密钥轮换的独立追加审计。",
    "historical_import_previews":"外部历史补录预览：真实管理员、批次、内容和计划短时绑定。",
    "historical_import_batches":"真实历史补录批次：不可变请求及响应摘要。",
    "historical_projects":"独立历史项目元数据：无关联则不具运行权限。",
    "historical_tasks":"外部历史事实：永不创建虚假执行状态。",
    "historical_archive_events":"外部历史归档恢复追加审计。",

    "oauth_web_receipts":"授权管理幂等凭据：仅非秘密结果及请求摘要，重试不得重复签发秘密。",
    "oauth_web_setup":"一次性Web初始化授权：本机可信操作员签发、消费后永久关闭、持久限速。",
    "oauth_web_invites":"人类独立登记邀请：真实管理员签发，本人设置密码，短时可撤销。",
    "oauth_account_rate":"原生OAuth：账号摘要对应的短期限速窗口。",
    "oauth_configuration":"原生OAuth：唯一固定签发方（singleton 固定1，原生使用不透明令牌摘要，不保存签名密钥）。",
    "oauth_accounts":"原生OAuth：真人登录名及Argon2id口令摘要，独立角色绑定。",
    "oauth_clients":"原生OAuth：独立预登记客户端与授权者、执行主体关系。",
    "oauth_pending":"原生OAuth：有界、一次性短期授权交互记录。",
    "oauth_grants":"原生OAuth：按客户端/授权人/资源隔离的授权家族。",
    "oauth_tokens":"原生OAuth：授权码与不透明令牌的不可逆摘要、消费和有效期。",
    "oauth_login_rate":"原生OAuth：有界持久登录速率保护（singleton 固定1，限速窗口，无签名密钥）。",
    "oauth_admin_events":"原生OAuth：管理员操作、授权与撤销审计，不含秘密。",
    "resource_registry":"全局共享资源注册配置代际及规范摘要；所有数据库事务比对启动配置，旧实例不得继续授权。",
    "cursor_signing": "服务端分页签名配置：单实例本地私有数据库仅保存不可公开的游标签名密钥。",
    "principals": "认证主体：由可信认证环境预配，不存储凭据或密码。",
    "executor_profiles": "执行器档案：登记已预配主体的引擎、能力和启用状态，不以模型标签证明身份。",
    "projects": "项目：绑定单一代码仓库与目标引用，持有当前策略指针。",
    "project_members": "项目成员角色：授权与撤销历史，禁止撤销最后 OWNER（领域规则）。",
    "project_policies": "项目策略：不可变版本及内容摘要，Run 冻结使用指定版本。",
    "requirements": "需求稳定标识：当前内容版本指针与乐观并发修订号。",
    "requirement_versions": "需求不可变内容版本：正文、验收条目、引用、优先级及作者。",
    "requirement_runs": "运行轮次：冻结需求版本、策略及基准提交；一个需求至多一轮非终态。",
    "run_base_proofs": "运行基准证明：可信 Git manager 实际核验的仓库基准及当时目标提交；每次领取重新核验。",
    "work_items": "计划节点：冻结 DAG 的执行粒度，阶段和运行状态独立维护。",
    "work_item_dependencies": "任务依赖边：同一运行内前置节点关系；无环及 anchor 可达性由领域校验。",
    "executions": "独立执行尝试：租约、隔离引用、fence 和外部对账记录。",
    "candidates": "候选提交：每次开发成功形成不可变 epoch 和精确提交，累计贡献者由历史候选及依赖候选递归追溯。",
    "resource_reservations": "独占资源占用：旧执行失效后仍占用，直到证据确认安全释放；使用全局规范资源键。",
    "evidence": "工程证据：绑定候选 epoch/SHA、来源及独立核验，不以客户端时间判断可信证据新旧。",
    "evidence_provider_heads": "证据提供方水位：按候选及检查来源持久化独立可信最新版本，旧结果不得覆盖新失败。",
    "reviews": "独立审查记录：绑定候选 SHA、审查人、结论和验收逐项证据。",
    "findings": "审查缺陷：稳定指纹、级别及独立复审关闭凭证。",
    "review_finding_links": "审查与缺陷关系：本次报告或关闭哪条缺陷，保留重复报告历史。",
    "review_evidence": "审查证据关系：本次审查引用的同项目、同任务证据。",
    "decisions": "人工决策：执行期间需要用户回答的结构化问题及结论。",
    "deliveries": "交付意图与确认：仅唯一 anchor，授权冻结目标提交，确认前重核最新门禁。",
    "delivery_evidence": "交付证据关系：证明实际交付结果及其来源。",
    "external_operations": "外部副作用意图：记录操作唯一键、状态与远端结果，未知结果必须对账。",
    "idempotency_receipts": "幂等回执：同主体、作用域、工具、键与参数摘要绑定原始成功响应。",
    "audit_events": "追加审计事件：记录事实与脱敏元数据，不作为事件溯源状态表。",
}
FIELD = {
    "batch_id":"真实补录批次UUID，不是运行轮次。",
    "plan_digest":"实际预览计划和匹配状态SHA256。",
    "consumed_at_ms":"预览实际确认UTC毫秒时间。",
    "expires_at_ms":"实际到期UTC毫秒时间。",
    "external_key":"外部事实稳定键，不可重复覆盖。",
    "owner_principal_id":"实际明确选择且可登录的真人UUID。",
    "linked_project_id":"明确关联真实项目UUID；空为独立不可执行。",
    "linked_batch_id":"实际明确建立关联的真实补录批次UUID。",
    "imported_at_ms":"真实补录时间，不表示外部完成。",
    "imported_by":"实际确认补录的管理员UUID。",
    "history_project_id":"独立历史项目UUID。",
    "external_status":"明确外部证据状态，绝非本系统执行DONE。",
    "task_id":"独立历史任务UUID，不可领取。",
    "archived":"历史归档状态，不抹除事实。",

    "credential_revision":"每次真实凭据换入的正整数代次。",
    "credential_checkpoint":"非秘密随机审计检查点，灾备时比对独立可信最新凭据代次，NULL表示未登记。",
    "restore_locked":"备份恢复先锁定原生登录；禁止用旧备份秘密自动复活。",
    "recovery_digest":"本人才持有的一次性高熵恢复凭据的SHA-256摘要；NULL表示尚未本人登记。",
    "login_digest":"用于限速的登录名摘要，不存放原始输入。",
    "login_name":"明确登记的本地登录名。",
    "password_phc":"Argon2id加盐口令摘要，禁止回显。",
    "is_admin":"是否由本机明确登记为独立全局管理员，不继承项目角色。",
    "client_id":"预登记OAuth客户端唯一标识。",
    "redirect_uri":"精确核准回调 URI。",
    "grantor_id":"实际登录并授权的本地真人主体。",
    "actor_id":"受限执行主体UUID。",
    "secret_digest":"高熵客户端秘密的SHA256摘要。",
    "client_type":"客户端类型及可用授权方式。",
    "request_digest":"授权页面绑定随机值摘要。",
    "csrf_digest":"跨站伪造防护一次性随机值摘要。",
    "resource":"精确受保护资源 URI。",
    "oauth_scope":"核准 OAuth 权限范围。",
    "oauth_state":"客户端发起授权的关联参数。",
    "pkce_challenge":"S256 PKCE公开挑战。",
    "expires_sec":"UTC epoch秒过期时间。",
    "created_sec":"UTC epoch秒创建时间。",
    "revoked_sec":"UTC epoch秒撤销时间。",
    "consumed_sec":"UTC epoch秒首次消费时间。",
    "grant_id":"一次独立授权家族不透明标识。",
    "token_digest":"令牌的SHA256单向摘要。",
    "token_kind":"授权码、访问或刷新令牌类型。",
    "window_sec":"登录限流UTC epoch秒窗口。",
    "attempt_count":"当前窗口尝试数。",
    "event_name":"仅记录明确操作类型。",
    "singleton":"固定为1的单行约束。",
    "workspace_cleanup_attempts":"结束执行的工作区清理临时故障计数，至多六次；超过后交人工检查。",
    "workspace_cleanup_after_ms":"下一次允许清理的毫秒时间；幂等 CAS 与指数退避避免热循环。",
    "workspace_phase":"受管 Git 工作区状态：等待创建、已就绪、安全回收、保留待人工检查；历史执行为空。",
    "workspace_path":"服务端生成的实际执行路径，不接收客户端输入；清理后仅为审计历史。",
    "repository_base_json":"需求版本所选择、运行激活时冻结的受信仓库和完整分支；NULL 使用原项目默认。",
    "phase_required_capabilities_json":"只读冻结阶段能力矩阵，包含 DEVELOP、VALIDATE、REVIEW、DELIVER；NULL 表示沿用原通用清单。",
    "generation":"受信部署配置代际，正整数且严格单调逐代CAS。",
    "registry_digest":"规范全局资源注册及项目授权列表SHA256摘要，64位小写十六进制。",
    "singleton": "单例常量 1；保证同一数据库所有进程使用相同签名密钥。",
    "signing_key": "32 字节高熵服务端 HMAC 密钥；启动时由系统随机源生成，禁止 API 暴露。",
    "id": "服务端生成的规范小写 UUID 主标识。",
    "project_id": "所属项目 UUID；复合外键明确项目隔离范围。",
    "requirement_id": "稳定需求 UUID，非内容版本或执行标识。",
    "run_id": "冻结运行轮次 UUID。",
    "work_item_id": "关联工作项 UUID。",
    "execution_id": "关联执行尝试 UUID，不代表调用者拥有该执行。",
    "principal_id": "认证主体 UUID，来自受信任注册而非请求自称。",
    "issuer": "认证签发方的稳定标识；与 subject 组成真实身份。",
    "subject": "签发方内唯一主体标识。",
    "kind": "实体分类；取值见枚举说明及对应 CHECK。",
    "display_name": "便于人阅读的主体显示名称，不用作认证凭证。",
    "enabled": "启用标志，0=禁用、1=启用；具体影响由领域规则决定。",
    "engine": "受信任登记或冻结的执行器引擎标签。",
    "model_label": "模型描述标签，仅用于展示与审计，不能证明身份。",
    "capabilities_json": "JSON 数组：经授权的执行能力标签。",
    "revision": "乐观并发修订号，正整数，更新用 expected_revision CAS，与内容版本不同。",
    "slug": "项目唯一、人可读的 URL 友好短标识。",
    "name": "项目显示名称。",
    "observed_target_sha": "可信 manager 核验时观察到的完整目标引用提交 OID。",
    "repository_url": "经允许的项目 Git 仓库 URL，注册后不可变。",
    "target_ref": "Git 完整目标引用，注册项目时确定；交付严格匹配。",
    "policy_version": "项目策略正整数版本；Run 指向冻结快照。",
    "role": "角色分类，项目角色或任务角色；以所在表 CHECK 为准。",
    "version": "所属聚合单调递增的正整数内容版本。",
    "policy_json": "规范化 JSON 对象：执行、租约、验证、审查及交付策略；按版本冻结。",
    "digest": "策略规范 JSON 的 SHA-256 摘要（64 位十六进制字符）。",
    "external_ref": "外部系统提供的相关引用；不是身份、真实性或成功的证明。",
    "head_version": "当前需求内容版本号，必须引用真实不可变版本。",
    "title": "需求或任务标题，当作数据而非执行系统指令。",
    "body_markdown": "冻结的标准 Markdown 需求正文。",
    "acceptance_json": "JSON 数组：验收项稳定 ID 与业务描述。",
    "references_json": "JSON 数组：有界授权引用 label/URI/可选 SHA-256，不自动访问。",
    "priority": "调度优先级整数，0–100，大值优先。",
    "content_sha256": "该需求版本规范化业务内容的 SHA-256（64 位十六进制字符）。",
    "requirement_version": "运行冻结的需求内容版本号，正整数。",
    "run_no": "同需求的运行轮次序号，正整数，保留历史。",
    "base_sha": "冻结基准 Git 完整对象 ID（40 或 64 位十六进制），实际执行前核验归属。",
    "delivery_item_id": "该运行唯一交付 anchor 的工作项 UUID。",
    "state": "实体当前状态；含义与可达转移由该表枚举及领域状态机规定。",
    "activated_by": "激活运行的授权主体 UUID。",
    "rerun_from_id": "可选重运行来源：同需求最新已终止的 Run UUID。",
    "plan_key": "冻结计划内唯一节点键，对依赖输入进行稳定映射。",
    "instructions": "冻结的节点工程指令，属不可信业务数据。",
    "criterion_ids_json": "JSON 数组：该节点负责的冻结验收条目 ID。",
    "allowed_paths_json": "JSON 数组：节点授权的规范仓库相对路径范围。",
    "required_capabilities_json": "JSON 数组：领取节点所需的登记能力。",
    "resource_keys_json": "JSON 数组：经过规范化的排他资源键，非任意客户端授权。",
    "phase": "工作阶段（开发、验证、审查、交付），独立于状态。",
    "block_reason": "阻塞原因编码/描述，说明需要决策、对账或其他合法前置条件。",
    "paused_from": "暂停前状态，恢复时只允许回到合法状态。",
    "candidate_epoch": "候选轮次整数；0=未形成候选，正整数绑定具体 SHA。",
    "candidate_sha": "当前/绑定候选 Git 完整对象 ID（40/64 位）；未产生时可空。",
    "fence_seq": "工作项单调递增栅栏序号，授予执行时原子增加。",
    "depends_on_id": "本节点前置依赖的工作项 UUID；禁止自依赖和跨 Run。",
    "attempt_no": "同工作项同阶段单调递增尝试序号，开发轮次变化也不重置。",
    "fence": "该次执行的栅栏令牌，旧执行不能使用过期或被撤销的令牌写入。",
    "lease_duration_ms": "租约有效时长，单位毫秒，自项目策略取得。",
    "heartbeat_seq": "执行心跳严格递增序号，初始为 0。",
    "work_ref": "由服务端分配的本次执行唯一隔离 Git 引用。",
    "outcome_code": "结构化执行结论/失败分类，不以任意字符串改变工作流。",
    "summary": "有界执行或审查摘要，不保存凭据及大段敏感日志。",
    "reconciliation_state": "失效执行的外部副作用核对状态。",
    "reconciliation_outcome": "可信证据确认的外部结果；UNKNOWN 不能释放资源或当作成功。",
    "reconciled_by": "完成外部副作用核对的授权主体 UUID。",
    "epoch": "工作项不可变候选轮次，正整数。",
    "sha": "不可变候选 Git 完整对象 ID（40/64 位）。",
    "development_execution_id": "生成该候选的开发执行 UUID。",
    "resource_key": "全局规范排他资源标识；项目私有键含项目命名空间，共享部署目标使用相同规范键。",
    "release_reason": "通过对账确认安全释放的原因。",
    "source": "证据真实来源类别/标识，只有受信任核验允许通过门禁。",
    "check_key": "验证门禁标识（如 CI 检查名），策略必需检查必须匹配。",
    "uri": "有界且受授权的证据引用 URI；绝不自动任意下载。",
    "sha256": "证据对象内容 SHA-256（64 位十六进制字符）。",
    "conclusion": "工程证据结论，不表示自身已经独立核验。",
    "metadata_json": "有界脱敏 JSON 对象：可附可信来源相关结构信息，不藏关键业务状态。",
    "verification": "证据来源核验状态，门禁只接纳合规已核验结果。",
    "source_check_ref": "可信系统/独立验证者核验凭证引用。",
    "provider_subject": "可信提供方稳定检查对象标识；含仓库、工作流/检查等规范全路径。",
    "provider_revision": "由可信提供方核验的单调检查版本序号（非客户端提交时刻）。",
    "verified_by": "来源核验的真实授权主体 UUID。",
    "target_sha": "审查绑定的精确候选 Git SHA，不接受短 SHA。",
    "reviewer_id": "实际独立审查主体 UUID，不可为当前或继承贡献者。",
    "verdict": "审查结论：批准或请求修改。",
    "criterion_results_json": "JSON 数组：验收 ID、结论与证据 ID；必须覆盖责任范围。",
    "origin_review_id": "首次报告该缺陷的 Review UUID。",
    "severity": "缺陷严重程度；阻断级别由冻结策略决定。",
    "fingerprint": "稳定缺陷指纹，同任务未关闭相同指纹不可重复。",
    "location": "可定位的代码路径/行号等缺陷位置，可为空。",
    "description": "缺陷业务描述及影响，有界文本。",
    "reproduction": "缺陷复现条件或步骤，有界文本。",
    "status": "缺陷是否待关闭或独立复审已关闭。",
    "resolution_review_id": "确认修复的独立复审 UUID。",
    "resolution_sha": "独立复审验证通过的修复候选完整 Git SHA。",
    "review_id": "关联审查 UUID。",
    "finding_id": "关联缺陷 UUID。",
    "relation": "审查报告或确认解决该缺陷的关系类别。",
    "evidence_id": "关联工程证据 UUID。",
    "question": "需要人工决策的具体问题。",
    "options_json": "JSON 数组：可选择的稳定 option ID 和中文标签/展示名称。",
    "allow_free_text": "是否允许自由回答，0=不允许、1=允许。",
    "response_json": "结构化决策回答，选项与自由文本二选一。",
    "requested_by": "发起人工决策的真实主体 UUID。",
    "resolved_by": "作出决策的授权主体 UUID。",
    "expected_target_sha": "授权时预期目标 Git 引用的完整 SHA，后续重核 CAS 条件。",
    "mode": "交付方式，人工认可、可信合并或可信发布；区别于实际结果。",
    "authorized_by": "显式授权交付的真实 OWNER UUID。",
    "confirmed_by": "根据可信结果完成合法确认的主体 UUID。",
    "observed_sha": "可信目标系统实际观测的完整 SHA；不等同候选已验收。",
    "reason": "授权、失败或其他操作原因，结构化记录事实。",
    "delivery_id": "关联交付意图 UUID。",
    "operation_kind": "外部副作用操作分类，必须来自受控适配器。",
    "operation_key": "持久且唯一的外部幂等操作键。",
    "input_digest": "规范操作参数 SHA-256 摘要（64 位十六进制字符）。",
    "provider_ref": "外部系统返回的稳定操作引用，用于对账。",
    "outcome_summary": "有界远端结果摘要，未知时不得推认为成功。",
    "scope_key": "幂等作用域；GLOBAL 或实际 project_id。",
    "tool_name": "稳定 MCP 工具名称，不接受任意 SQL/状态指令。",
    "idempotency_key": "同一次业务意图的客户端幂等键；重试使用同值。",
    "request_sha256": "规范业务请求参数 SHA-256，不含传输 ID 与易变时刻。",
    "result_json": "已提交业务响应的 JSON 对象，用于丢包重放。",
    "seq": "审计全局自增序号，用于不透明分页和增量读取。",
    "aggregate_type": "事件所属业务聚合类别。",
    "aggregate_id": "事件关联聚合标识。",
    "event_type": "发生的明确业务事实类型。",
    "actor_id": "真实触发操作的认证主体 UUID。",
    "request_id": "服务端生成的相关请求标识，便于链路诊断。",
    "payload_json": "脱敏审计事件 JSON 对象，不包含密钥、完整敏感正文。",
    "created_by": "创建记录的真实认证主体 UUID。",
}
TIME = {
    "created_at_ms":"记录创建", "updated_at_ms":"记录最后更新",
    "revoked_at_ms":"成员撤权", "ended_at_ms":"运行/任务/执行/交付进入终态",
    "available_at_ms":"任务最早可领取", "leased_at_ms":"租约授予",
    "lease_expires_at_ms":"租约到期", "hard_deadline_ms":"执行不可延长的硬截止",
    "last_heartbeat_at_ms":"最后一次成功续租", "reconciled_at_ms":"完成外部对账",
    "reserved_at_ms":"资源占用开始", "released_at_ms":"确认资源可安全释放",
    "verified_at_ms":"证据来源独立核验", "resolved_at_ms":"缺陷/决策完成解决",
    "purge_after_ms":"幂等回执允许清理", "occurred_at_ms":"审计事实发生",
}
ENUM = {
    "EXTERNAL_COMPLETED": "外部真实完成，由 OWNER 记录外部来源；不表示平台交付",
    "SUPERSEDED": "该内容版本已被替代，不影响新版本",
    "COMPLETED":"外部已完成，非本系统DONE",
    "CANDIDATE_DELIVERED":"候选已交付，非正式上线",
    "DEVICE_UNVERIFIED":"设备尚未实际验收",
    "PARTIAL":"外部部分完成",

    "HUMAN_CONSOLE":"本人预登记的本地控制台客户端，不供代理共享。",
"WORKBENCH":"内置真人工作台","PUBLIC":"公开客户端","CONFIDENTIAL":"机密授权码客户端","SERVICE":"机密服务客户端","CODE":"一次性授权码","ACCESS":"短期访问令牌","REFRESH":"旋转刷新令牌",
    "RETIRED":"工作区已安全回收（保留 Git 引用）","RETAINED":"有未保存文件或归属不能核实，已保留待人工复核",
    "CONFLICT":"同一权威版本出现矛盾结论，禁止通过门禁",
    "HUMAN":"人工认证主体", "EXECUTOR":"执行器主体", "SCHEDULER":"调度主体", "SYSTEM":"系统服务主体",
    "OWNER":"项目所有者", "EDITOR":"需求维护者", "DISPATCHER":"调度协调者",
    "DEVELOPER":"开发执行者", "VALIDATOR":"验证执行者", "REVIEWER":"独立代码审查者",
    "VERIFIER":"独立证据来源核验者", "READER":"项目只读成员",
    "ACTIVE":"运行已激活", "PAUSED":"人为暂停，不等同取消", "CANCELLING":"取消进行中/仍需对账",
    "CANCELLED":"已取消，不计为完成", "DONE":"满足领域门禁后完成",
    "CHANGE":"普通变更计划节点", "ANCHOR":"唯一最终整合及交付节点",
    "DEVELOP":"开发阶段", "VALIDATE":"验证阶段", "REVIEW":"独立审查阶段", "DELIVER":"交付阶段",
    "QUEUED":"等待领取", "RUNNING":"有效执行运行中", "RETRY_WAIT":"等待退避后重试",
    "BLOCKED":"存在阻塞/未核实副作用", "NEEDS_INPUT":"等待人工决策",
    "APPROVED":"已通过审查门禁，等待交付授权", "LEASED":"租约已授予",
    "SUCCEEDED":"该次执行成功", "FAILED":"该次操作失败", "ABORTED":"执行中止",
    "EXPIRED":"租约到期", "REVOKED":"权限/执行被撤销",
    "NOT_REQUIRED":"不需外部对账", "PENDING":"对账待完成", "RESOLVED":"已解决",
    "STOPPED":"外部工具确认停止", "NO_EFFECT":"确认未产生副作用",
    "EFFECT_OBSERVED":"已观测到外部效果", "UNKNOWN":"结果未知，不能视为成功",
    "COMMIT":"候选提交证据", "TEST":"测试证据", "CI":"流水线证据",
    "LOG":"诊断日志引用", "BUILD":"构建证据", "ARTIFACT":"构建产物证据",
    "RECONCILIATION":"对账证据", "DELIVERY":"交付结果证据",
    "PASS":"通过", "FAIL":"不通过", "INFO":"仅信息性",
    "REPORTED":"已报告，未独立核验", "VERIFIED":"可信来源已核验", "REJECTED":"核验拒绝",
    "APPROVE":"批准本次候选", "REQUEST_CHANGES":"要求修复后复审",
    "BLOCKER":"阻断级", "HIGH":"高", "MEDIUM":"中", "LOW":"低", "OPEN":"尚未解决",
    "MANUAL_ACCEPT":"人工认可，不宣称合并发布", "VERIFIED_MERGE":"可信 Git 合并",
    "VERIFIED_RELEASE":"可信正式发布", "AUTHORIZED":"交付已授权", "IN_FLIGHT":"外部操作进行中",
    "ACCEPTED":"满足交付门禁后确认", "INTENDED":"已持久化外部意图", "SENT":"已提交外部系统",
}
INDEX = {
    "ix_requirement_title_search_cover": "按项目扫描折叠后标题，覆盖需求与版本标识；子串搜索不读取正文，不改变授权或匹配语义",
    "ix_web_session_principal":"浏览器本人会话、到期及撤销的有限分页。",
    "ix_historical_preview_actor":"真实管理员的有界预览与到期。",
    "ix_historical_tasks_project_status":"历史项目、外部状态及归档分页。",

    "uq_oauth_pending_invite_login":"每个登录名同一时刻只有一条未消费未撤销的邀请。",
    "uq_oauth_live_client_actor":"每个主体仅有一个有效独立客户端；撤销后仅允许新ID重新登记。",
    "ix_oauth_pending_expiry":"查找过期授权交互。",
    "ix_oauth_grants_expiry":"查找绝对到期授权家族。",
    "ix_oauth_grants_actor":"限制同客户端主体活动授权数量。",
    "ix_oauth_tokens_grant":"核对授权家族下令牌。",
    "idx_execution_worktree_next_cleanup": "按退避截止时刻索引已结束执行的待清理工作区，公平分页，不扫描活跃租约",
    "idx_execution_worktree_retirement":"按工作区状态、执行状态定位需要安全回收的执行，避免扫描历史。",
    "ix_project_page":"项目全局稳定创建时间与标识分页",
    "ix_principal_page":"认证主体创建时间与标识分页",
    "ix_requirement_page":"需求按项目与创建时间稳定分页",
    "ix_work_page":"工作项按项目与创建时间稳定分页",
    "ix_execution_page":"执行记录按项目修订租约授予时间及标识分页",
    "ix_execution_latest":"任务最近执行按租约时间及栅栏顺序读取",
    "ix_evidence_page":"证据按项目创建时间与标识分页",
    "ix_review_page":"审查按项目创建时间与标识分页",
    "ix_finding_page":"缺陷按项目创建时间与标识分页",
    "ix_decision_page":"决策按项目创建时间与标识分页",
    "ix_delivery_page":"交付按项目、运行、创建时间与标识分页",

    "ix_member_principal":"按主体查找未撤销的项目成员资格",
    "ix_requirements_project":"项目需求按最近更新稳定分页",
    "uq_active_requirement_run":"同一需求最多一个非终态运行",
    "ix_run_project_state":"项目运行状态及时间分页",
    "uq_single_anchor":"每轮运行最多一个交付 anchor",
    "ix_claim_queue":"领取候选的阶段、优先级、可用时间及 ID 顺序",
    "ix_item_run_state":"按运行与状态读取工作项",
    "ix_dependency_reverse":"反向查找依赖该项的节点",
    "uq_live_attempt":"每个工作项最多一个有效执行",
    "ix_execution_expiry":"扫描到期活跃执行",
    "ix_exec_project_actor":"按项目和执行主体查询状态历史",
    "ix_exec_reconcile":"扫描等待外部对账的执行",
    "uq_active_resource":"全局相同资源键同时最多一条未释放预约",
    "ix_evidence_gate":"寻找精确候选、门禁来源及可信版本的证据",
    "ix_evidence_execution":"按执行查询证据历史",
    "ix_review_gate":"按候选和独立审查主体筛查结论",
    "uq_open_finding":"同一工作项相同缺陷指纹只能有一个未关闭项",
    "ix_finding_status":"按工作项、状态、严重度筛选缺陷",
    "uq_open_decision":"同一工作项最多一个开放人工决策",
    "ix_decision_run":"按运行和决策状态分页",
    "uq_open_delivery":"同一运行最多一个未穷尽交付意图",
    "uq_accepted_delivery":"同一运行最多一次确认验收交付",
    "uq_external_delivery_provider_ref":"全局唯一外部交付事实引用，禁止同一提供方实际操作跨交付意图重复认领",
    "ix_external_reconcile":"扫描待发送/已发送/结果未知的远端操作",
    "ix_receipt_purge":"枚举可到期幂等回执",
    "ix_audit_project_seq":"按项目全局序号增量审计",
    "ix_audit_aggregate":"按聚合读取其审计历史",
}
# Historical migration names remain only to annotate the independent design chain.
for _suffix in ("accounts","configuration","admin_events","login_rate","account_rate","web_setup","web_invites","web_receipts"):
    TABLE["identity_"+_suffix]=TABLE["oauth_"+_suffix].replace("原生OAuth：","本地身份：")
TABLE.update({"mcp_invitations":"机器登记邀请：授权者绑定接入主体及权限上限，单次领取。","mcp_clients":"已登记客户端：所属邀请及独立停用状态。","mcp_access_keys":"客户端访问密钥：仅存高熵随机密钥摘要，不可导出。"})
INDEX.update({"uq_identity_pending_invite_login":"每个真人登录名最多一个待领取邀请","ix_mcp_invitation_time":"分页查询最近邀请","ix_mcp_keys_client":"按客户端列出访问密钥"})
# The original DDL annotations and migration checksums are historical records.
# Keep annotate()/meaning() stable; render current domain semantics in prose instead.
CURRENT_TABLE = {
    "project_members": "项目成员角色：授权与撤销历史，新流程通用 Agent 与可选专职角色；禁止撤销最后 OWNER。",
    "project_policies": "不可变项目策略版本及内容摘要；workflow 决定阶段顺序，Run 绑定其冻结版本。",
    "requirement_runs": "运行轮次：冻结需求版本、策略及基准提交；仅符合条件并经 OWNER 明确双 CAS 迁移时更新策略指针，保留真实历史。一个需求至多一轮非终态。",
    "work_items": "计划节点：冻结 DAG 执行粒度；阶段与状态独立维护，按运行冻结流程推进。",
    "evidence": "工程证据：绑定候选 epoch/SHA、可信来源及真实核验；Agent 可按授权请求可信 provider 核验，但不可自证或以客户端时间判断新旧。",
    "reviews": "真实审查记录：绑定候选 SHA、实际审查人、结论及验收逐项证据；身份是否独立由冻结及现行策略决定。",
    "findings": "审查缺陷：稳定指纹、级别及实际复审关闭凭证；独立性按策略校验。",
    "audit_events": "追加审计事实和脱敏元数据，不作事件溯源状态表；显式工作流迁移记录真实旧新策略和阶段转换。",
}
CURRENT_FIELD = {
    ("projects", "policy_version"): "项目当前策略正整数版本；普通更新不改变历史运行冻结策略。",
    ("requirement_runs", "policy_version"): "绑定不可变策略正整数版本，决定运行阶段和冻结门禁；仅 OWNER 双 CAS 显式迁移符合条件的旧运行可更新，并追加旧新版本/摘要审计。",
    ("project_policies", "policy_json"): "规范化 JSON 执行策略：workflow 缺省/NULL 为旧冻结顺序；新写入补 workflow，默认同一通用 Agent 可承担 Develop、Review、Test，review 与独立 Test 可显式配置，验证/交付安全门禁保留。",
    ("project_members", "role"): "项目角色；新流程 DEVELOPER 是通用 Agent，VALIDATOR/REVIEWER 是可选专职；旧流程依原阶段角色和身份约束。",
    ("work_items", "phase"): "工作阶段，独立于状态。新流程 DEVELOP→REVIEW→VALIDATE（Test）→DELIVER；旧冻结流程 DEVELOP→VALIDATE→REVIEW→DELIVER。",
    ("executions", "phase"): "实际领取的独立阶段尝试（不是不同主体保证）；新旧顺序由运行冻结策略决定，交付不由 Agent 领取。",
    ("work_items", "phase_required_capabilities_json"): "冻结阶段能力矩阵；NULL 沿用原清单。新流程阶段标签不再形成机械身份阻塞，实际技术要求和授权仍检查。旧运行保留原规则。",
    ("evidence", "conclusion"): "工程证据结论，不等同真实可信 provider 核验或通过门禁。",
    ("evidence", "verification"): "REPORTED 是报告事实；VERIFIED 必须由服务端受信核验佐证精确候选及来源，不接受 Agent 自证；仅当前合规证据计入门禁。",
    ("evidence", "source_check_ref"): "可信来源核验凭证引用，不以客户端自报代替服务端验证。",
    ("evidence", "verified_by"): "真实授权核验请求主体 UUID；可为独立 VERIFIER 或新流程获准请求受信 provider 核验的 Agent，仍必须有真实来源证据。",
    ("reviews", "reviewer_id"): "真实认证审查主体 UUID；按冻结与现行策略显式独立时排除当前/继承开发贡献者，否则允许同一通用 Agent，不能虚构独立身份。",
    ("findings", "severity"): "缺陷严重程度；按冻结及现行策略阻断级别决定是否阻断交付。",
    ("findings", "status"): "缺陷未关闭或真实复审已关闭；复审独立性按明确策略执行。",
    ("findings", "resolution_review_id"): "确认修复的真实复审 UUID；须在较新候选验证，不伪造身份。",
    ("findings", "resolution_sha"): "实际复审验证的修复候选完整 Git SHA；不继承旧候选批准。",
    ("audit_events", "event_type"): "真实业务事实类型；WORKFLOW_RUN_MIGRATED 与 WORKFLOW_PHASE_MIGRATED 记录经授权的旧运行迁移，不代表执行或验收完成。",
    ("audit_events", "payload_json"): "脱敏 JSON；流程迁移记录旧新策略版本/摘要、Review 策略、workflow 与实际转换工作项，阶段迁移记录原候选 SHA/epoch 和前后阶段；不含密钥或完整敏感正文。",
}
CURRENT_ENUM = {
    "DEVELOPER": "通用 Agent（新流程开发/Review/Test；旧流程为开发执行者）",
    "VALIDATOR": "专职 Test 执行者（协议 VALIDATE）",
    "REVIEWER": "专职代码审查者，独立性依明确策略",
    "VERIFIER": "独立证据来源核验者（不要求每个新流程 Agent 兼任）",
    "REVIEW": "代码审查阶段（依策略独立）",
    "VALIDATE": "Test 验收阶段（协议原名 VALIDATE）",
    "APPROVED": "已符合 Review、Test 等适用门禁，待真实交付授权",
    "REPORTED": "已报告，可信来源未核验",
}
CURRENT_INDEX = {
    "ix_review_gate": "按候选和实际审查主体筛查结论，独立性由策略层校验",
}

def current_meaning(name, field):
    return CURRENT_FIELD.get((name, field), meaning(name, field))

def meaning(name, field):
    if name == "requirement_external_closures":
        details = {
            "id": "独立结案事实 UUID，由服务端生成。",
            "project_id": "所属项目 UUID，参与复合外键和查询授权范围。",
            "requirement_id": "需求稳定 UUID，参与复合外键。",
            "requirement_version": "精确冻结需求内容版本；同一版本最多一条不可更新、不可删除的结案记录。",
            "disposition": "外部处置类型，不对应平台运行 DONE。",
            "reason": "由真实 OWNER 记录的理由；1–4096 UTF8 字节。",
            "evidence_refs_json": "由领域层核验结构的外部证据引用数组，1–20 项且总编码不超过64KiB；引用不等于平台核验结果。",
            "occurred_at_ms": "外部事实实际发生UTC毫秒时间，未知可空；不晚于记录时间。",
            "recorded_at_ms": "可信服务端记录UTC毫秒时间，非客户端自报。",
            "recorded_by": "实际完成结案授权的人类 OWNER 主体 UUID。",
            "cancelled_run_id": "如存在经本次结案安全取消的运行，仅关联同项目、同需求真实 Run；未取消则为空。",
        }
        return details[field]
    if name == "identity_admin_events":
        details = {"key_id":"密钥变更后的公开UUID（撤销或删除时指被操作的密钥）；不含秘密或摘要。", "previous_key_id":"轮换前密钥的公开UUID；非轮换事件为空。", "client_id":"事件所涉及客户端的公开标识符；密钥事件记录已登记客户端，不以密钥ID冒充。", "principal_id":"实际通过认证的管理员或邀请/回执绑定的执行主体UUID；非身份事件可为空。"}
        if field in details: return details[field]
    if name.startswith("mcp_"):
        m={"id":"服务端生成的公开标识符，不是授权凭据。","client_id":"密钥所属的已登记客户端。","digest":"随机秘密的单向摘要；不保存明文。","actor_id":"管理员指定的现有执行者。","grantor_id":"签发邀请的人类管理员。","read_only":"为1时禁止此客户端执行写入工具。","name":"客户端展示名称。","version":"客户端自行声明的版本，不参与鉴权。","invitation_id":"完成登记时消费的唯一邀请。","receipt_digest":"仅限领取首个密钥的短时回执摘要。","receipt_expires_sec":"领取回执失效的UTC秒数。","last_used_sec":"最后一次使用的UTC秒数，精度为一分钟。","label":"用户指定的密钥名称。"}
        if field in m:return m[field]

    if name.startswith("web_jwt_"):
        special = {
            "singleton":"固定1，唯一当前Web签发密钥。",
            "key_id":"Web JWT 签发密钥唯一随机版本；不是密钥本身。",
            "signing_key":"本机独立256位密码学随机签发密钥，私有库保护且不得输出或作为 OAuth 令牌。",
            "created_sec":"真实创建时刻UTC epoch 秒。",
            "expires_sec":"Web JWT 固定七日绝对到期UTC epoch 秒。",
            "jti_digest":"独立随机 jti 的 SHA256 摘要，绑定会话与黑名单。",
            "csrf_digest":"同源写入CSRF随机证明SHA256摘要，非身份凭据。",
            "is_admin":"会话签发时的管理员状态，必须与当前真人状态一致。",
            "revoked_sec":"真实撤销UTC epoch秒；保留至绝对有效期。",
            "revoke_reason":"服务端限定撤销原因；不含凭据。",
            "target_id":"此次审计涉及的真人主体UUID，允许全局轮换为NULL。",
            "session_id":"公开可撤销会话 UUID，非 JWT 或 jti。",
        }
        if field in special: return special[field]

    if name.startswith("historical_"):
        if field=="request_digest": return "规范外部历史请求SHA256，绑定预览、确认与幂等。"
        if name=="historical_tasks" and field=="payload_json": return "不可变外部证据JSON，保留来源、提交、CI与有据时间。"
        if name=="historical_projects" and field=="repository_url": return "历史仓库URL元数据，绝不构成可访问Git目录的信任。"

    specific={"operation_id":"客户端幂等意图ID，不含秘密。","ticket_digest":"高熵一次性授权的SHA256摘要，不存原值。","invited_by":"真实签发邀请的人类管理员主体UUID。","archived_at_ms":"逻辑归档时间，空为活跃；永不抹除历史。","archived_by":"执行归档的真实授权主体UUID。"}
    if field in specific: return specific[field]
    if field in TIME:
        return TIME[field] + "时间，UTC epoch 毫秒（INTEGER）；API 使用 RFC3339 UTC。"
    if name=="resource_registry" and field=="singleton":
        return "固定单例1；约束整库仅有一个当前受信配置代际。"
    if field == "id":
        return TABLE[name].split("：", 1)[0] + " UUID；服务端生成规范小写字符串。"
    return FIELD[field]

def annotate(source):
    current = None
    seen_tables, seen_indexes = set(), set()
    lines = []
    for line in source.splitlines():
        if line.lstrip().startswith("-- 字典："):
            continue
        m = re.match(r"CREATE TABLE (\w+) \(", line)
        if m:
            current = m[1]
            seen_tables.add(current)
            lines.append("-- 字典：" + TABLE[current])
        elif current:
            field = re.match(r"    (\w+) (?:TEXT|INTEGER|BLOB)\b", line)
            if field:
                lines.append("    -- 字典：" + field[1] + " — " + meaning(current, field[1]))
            elif line.startswith(") STRICT;"):
                current = None
        m = re.match(r"CREATE (?:UNIQUE )?INDEX (\w+) ON", line)
        if m:
            seen_indexes.add(m[1])
            lines.append("-- 字典：" + INDEX[m[1]])
        lines.append(line)
    assert seen_tables == {n for n in TABLE if not n.startswith("identity_")}, "table dictionary coverage"
    assert seen_indexes == set(INDEX), "index dictionary coverage"
    return "\n".join(lines).rstrip() + "\n"

def render(source):
    with tempfile.TemporaryDirectory() as tmp:
        conn = sqlite3.connect(Path(tmp) / "dictionary.db")
        conn.executescript(source)
        lines = ["# Co-Partner SQLite 数据字典（中文）", "",
                 "本文件由 DDL 与中文语义字典生成。字段类型、可空性、默认值、主键序号、外键与 CHECK 以 DDL 实际执行结果为准。UTC 时间默认 epoch 毫秒；身份授权模块明确后缀 _sec 的字段为 epoch 秒；布尔为 0/1；默认值空白表示未声明默认值。业务不变量仍由 Domain 保证，不能直接操作数据库绕过 MCP。", "",
                 "本字典表格和枚举体现 AI-native 现行语义；下方原始 SQL 注释保留历史版本，不改旧 DDL 或迁移校验和。详见 [现行流程与迁移契约](../../ai-native-unified-agent/20261228/workflow.zh-CN.md)。", ""]
        for name, desc in ((n,d) for n,d in TABLE.items() if not n.startswith("oauth_")):
            sql = conn.execute("SELECT sql FROM sqlite_master WHERE type='table' AND name=?", (name,)).fetchone()[0]
            lines += [f"## `{name}`", "", CURRENT_TABLE.get(name, desc), "",
                      "| 字段 | SQLite 类型 | 可空 | 默认值 | 主键次序 | 中文业务释义 |",
                      "|---|---|---|---|---|---|"]
            for _, field, typ, required, default, pk in conn.execute(f"PRAGMA table_info({name})"):
                info = current_meaning(name, field)
                if field=="singleton" and name=="identity_configuration": info="固定1，唯一内置 issuer 配置；原生令牌不透明，无签名密钥。"
                if field=="singleton" and name=="identity_login_rate": info="固定1，持久全局登录限速窗口；不含签名密钥。"
                matched = re.search(rf"\b{field}\s+IN\s*\((('[^']+'\s*,?\s*)+)\)", sql)
                if matched:
                    values = re.findall(r"'([^']+)'", matched[1])
                    info += " 取值：" + "；".join(f"`{v}`={CURRENT_ENUM.get(v, ENUM[v])}" for v in values) + "。"
                lines.append(f"| `{field}` | {typ} | {'否' if required or pk else '是'} | {default or '—'} | {pk or '—'} | {info} |")
            lines += ["", "**约束（实际 DDL，主键、外键、唯一性、CHECK）：**", "", "```sql", sql + ";", "```", "", "**索引：**"]
            for index, ddl in conn.execute("SELECT name,sql FROM sqlite_master WHERE type='index' AND tbl_name=? ORDER BY name", (name,)):
                if ddl:
                    lines += [f"- `{index}`：{CURRENT_INDEX.get(index, INDEX[index])}。", f"  `{ddl.replace(chr(10), ' ')}`"]
                else:
                    lines += [f"- `{index}`：SQLite 根据主键/UNIQUE 约束自动创建。"]
            triggers = conn.execute("SELECT name,sql FROM sqlite_master WHERE type='trigger' AND tbl_name=? ORDER BY name",(name,)).fetchall()
            if triggers:
                lines += ["", "**不可变事实触发器（实际 DDL）：**"]
                for trigger, ddl in triggers:
                    lines += [f"- `{trigger}`", "", "```sql", ddl + ";", "```"]
            lines.append("")
        conn.close()
    return "\n".join(lines).rstrip() + "\n"

def schema_fingerprint(source):
    """Hash actual sqlite_schema records including constraints and ordered index predicates."""
    with tempfile.TemporaryDirectory() as tmp:
        conn = sqlite3.connect(Path(tmp) / "fingerprint.db")
        conn.executescript(source)
        digest = hashlib.sha256()
        rows = conn.execute("""SELECT type,name,tbl_name,COALESCE(sql,'') FROM sqlite_schema
            WHERE NOT (type='table' AND name=tbl_name AND name IN ('_sqlx_migrations','sqlite_sequence','sqlite_stat1','sqlite_stat4'))
            AND NOT (type='index' AND name='sqlite_autoindex__sqlx_migrations_1' AND tbl_name='_sqlx_migrations' AND sql IS NULL)
            ORDER BY type COLLATE BINARY,name COLLATE BINARY""")
        for row in rows:
            for value in row:
                encoded = value.encode("utf-8")
                digest.update(len(encoded).to_bytes(8, "big"))
                digest.update(encoded)
        conn.close()
        return digest.hexdigest() + "\n"

def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    source = annotate(SCHEMA.read_text())
    # Do not rewrite previous migrations. Validate the final schema of the entire chain.
    migrations = sorted(MIGRATIONS.glob("[0-9]*_*.sql"))
    assert migrations, "missing SQLite migrations"
    migration_source = "\n".join(path.read_text() for path in migrations)
    output = render(migration_source)
    assert render(source) == output, "design and complete migration chain schema/dictionary differ"
    fingerprint = schema_fingerprint(migration_source)
    if args.check:
        assert SCHEMA.read_text() == source, "DDL 中文注释未同步"
        assert DICT.read_text() == output, "数据字典与实际 schema 不一致"
        assert FINGERPRINT.read_text() == fingerprint, "schema fingerprint is stale"
    else:
        SCHEMA.write_text(source)
        DICT.write_text(output)
        FINGERPRINT.write_text(fingerprint)

if __name__ == "__main__":
    main()
