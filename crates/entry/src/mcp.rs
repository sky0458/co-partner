//! Native MCP SDK transport adapter. No domain rules, persistence handles or external executors.
use chrono::{SecondsFormat, Utc};
use co_partner_contracts::v1::*;
use co_partner_service::ControlService;
use rmcp::{
    handler::server::common::{schema_for_input, schema_for_output},
    model::{
        CallToolRequestMethod, CallToolRequestParams, CallToolResponse, CallToolResult,
        Implementation, ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig,
        Tool, ToolAnnotations,
    },
    service::RequestContext,
    transport::{async_rw::AsyncRwTransport, io::stdio_pipes},
    ErrorData, RoleServer, ServerHandler, ServiceExt,
};
use schemars::JsonSchema;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{Map, Value};
use std::{sync::Arc, time::Duration};
use uuid::Uuid;

const MAX_MESSAGE: usize = 1024 * 1024;

#[derive(Clone)]
pub(crate) struct LocalIdentity {
    pub(crate) principal_id: String,
    pub(crate) global_admin: bool,
}
impl LocalIdentity {
    fn request_context(&self) -> AuthContext {
        AuthContext {
            principal_id: self.principal_id.clone(),
            global_admin: self.global_admin,
            request_id: Uuid::new_v4().to_string(),
            web_session_id: None,
        }
    }
}

#[derive(Clone)]
struct McpHandler {
    service: ControlService,
    identity: Option<LocalIdentity>,
}
/// Serve the trusted local stdio profile. This is actual MCP but not a remote/OIDC deployment.
pub(crate) async fn serve_stdio(
    service: ControlService,
    identity: LocalIdentity,
) -> Result<(), String> {
    service
        .check_local_identity(&identity.request_context())
        .await
        .map_err(|_| "Local authentication failed.")?;
    let schedule = service.clone();
    let handler = McpHandler {
        service,
        identity: Some(identity),
    };
    let (input, output) = stdio_pipes();
    let transport =
        AsyncRwTransport::<RoleServer, _, _>::new(input, output).with_max_line_length(MAX_MESSAGE);
    let running = tokio::time::timeout(Duration::from_secs(30), handler.serve(transport))
        .await
        .map_err(|_| "MCP initialization timeout.")?
        .map_err(|_| "MCP initialization failed.")?;
    let reaper = tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(1));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            match schedule.reap_expired().await {
                Ok((_, n)) if n > 0 => eprintln!(
                    "Lease reaper deferred {n} inconsistent/unavailable rows; resources retained."
                ),
                Err(_) => eprintln!("Lease reaper deferred; storage or state unavailable."),
                _ => {}
            }
        }
    });
    let result = running
        .waiting()
        .await
        .map_err(|_| "MCP service terminated unexpectedly.");
    reaper.abort();
    result?;
    Ok(())
}

fn tool<I: JsonSchema + 'static, O: JsonSchema + 'static>(
    name: &'static str,
    description: &'static str,
    read_only: bool,
    destructive: bool,
) -> Tool {
    let input =
        schema_for_input::<I>().expect("closed tool inputs must have a valid object schema");
    let mut output = schema_for_output::<ApiEnvelope<O>>().as_ref().clone();
    // 2025-11-25 requires a structured response object; the two disjoint branches
    // share an outer object. The const true/false fields enforce mutual exclusion.
    output.insert("type".into(), Value::String("object".into()));
    if let Some(branches) = output.remove("anyOf") {
        output.insert("oneOf".into(), branches);
    }
    Tool::new(name, description, input)
        .with_raw_output_schema(Arc::new(output))
        .with_annotations(
            ToolAnnotations::new()
                .read_only(read_only)
                .destructive(destructive)
                .idempotent(true)
                .open_world(false),
        )
}
fn tools() -> Vec<Tool> {
    vec![
        tool::<ProjectRegister,ProjectResult>("co_partner_project_register","Register a project and its initial policy with a preprovisioned owner. Requires trusted global administrator.",false,false),
        tool::<ProjectGet,ProjectDetails>("co_partner_project_get","Read an authorized project, current policy and persisted status summary.",true,false),
        tool::<ProjectPolicyUpdate,ProjectResult>("co_partner_project_policy_update","追加不可变的项目策略版本；仅所有者。",false,false),
        tool::<ProjectSetEnabled,Project>("co_partner_project_set_enabled","启用或禁用项目的新调度资格；仅所有者。",false,true),
        tool::<ExecutorRegister,PrincipalProfile>("co_partner_executor_register","登记或更新受信预配执行主体，模型标签不是身份。",false,true),
        tool::<ProjectMemberSet,MembershipResult>("co_partner_project_member_set","设置项目成员角色；撤权废止相关租约并等待对账。",false,true),
        tool::<RequirementCreate,RequirementResult>("co_partner_requirement_create","Persist a draft requirement and its immutable first version.",false,false),
        tool::<RequirementUpdate,RequirementResult>("co_partner_requirement_update","Append a new immutable requirement version using expected_revision. Active runs freeze the head.",false,true),
        tool::<RequirementActivate,ActivationResult>("co_partner_requirement_activate","原子冻结当前需求、策略和完整执行计划；基准SHA尚须实际Git核验。",false,false),
        tool::<WorkItemClaim,ClaimResult>("co_partner_work_item_claim","真实领取DEVELOP、VALIDATE和独立REVIEW候选；可信Git及冻结与当前安全要求均须核验。",false,false),
        tool::<ExecutionHeartbeat,Execution>("co_partner_execution_heartbeat","严格身份、fence、序号及当前安全策略核验后续租；过期或撤权不可复活。",false,false),
        tool::<ExecutionReport,ExecutionReportResult>("co_partner_execution_report","开发报告核验候选和路径；验证报告必须满足最新独立可信证据；未知外部副作用保留待对账。",false,true),
        tool::<EvidenceAdd,Evidence>("co_partner_evidence_add","当前有效执行报告证据，始终先标记REPORTED，不自动可信。",false,false),
        tool::<EvidenceVerify,Evidence>("co_partner_evidence_verify","独立VERIFIER及受信证据manager核验精确候选和提供方版本。",false,true),
        tool::<EvidenceAttest,Evidence>("co_partner_evidence_attest","独立VERIFIER无租约核验可信TEST/CI；OWNER人工声明仅记录并不伪装为外部核验证据。",false,true),
        tool::<ReviewSubmit,ReviewResult>("co_partner_review_submit","独立审查提交结构化发现、判定及验收证据；当前候选与可信最新检查须符合门禁。",false,true),
        tool::<DeliveryPrepare,Delivery>("co_partner_delivery_prepare","OWNER精确候选授权，仅MANUAL_ACCEPT，不自动合并/发布。",false,true),
        tool::<DeliveryConfirm,DeliveryResult>("co_partner_delivery_confirm","人工认可精确候选，重核当前证据/审批及目标引用；不宣称合并发布。",false,true),
        tool::<ExecutionList,ListPage<Execution>>("co_partner_execution_list","读取所属项目执行记录，签名分页。",true,false),
        tool::<EvidenceList,ListPage<Evidence>>("co_partner_evidence_list","读取所属项目证据历史及独立核验事实，签名分页。",true,false),
        tool::<DeliveryGet,ListPage<Delivery>>("co_partner_delivery_get","读取所属项目运行的真实交付授权历史，签名分页。",true,false),
        tool::<ProjectList,ListPage<Project>>("co_partner_project_list","仅列出当前认证成员项目，签名分页。",true,false),
        tool::<WorkControl,WorkItem>("co_partner_work_item_cancel","运行/任务生命周期控制，CAS、真实授权、对账和幂等。",false,true),
        tool::<WorkControl,WorkItem>("co_partner_work_item_resume","运行/任务生命周期控制，CAS、真实授权、对账和幂等。",false,true),
        tool::<WorkControl,WorkItem>("co_partner_work_item_pause","运行/任务生命周期控制，CAS、真实授权、对账和幂等。",false,true),
        tool::<RunControl,RunCancelResult>("co_partner_requirement_cancel","运行/任务生命周期控制，CAS、真实授权、对账和幂等。",false,true),
        tool::<RunControl,Run>("co_partner_requirement_resume","运行/任务生命周期控制，CAS、真实授权、对账和幂等。",false,true),
        tool::<RunControl,Run>("co_partner_requirement_pause","运行/任务生命周期控制，CAS、真实授权、对账和幂等。",false,true),
        tool::<ExecutionReconcile,ReconcileResult>("co_partner_execution_reconcile","独立对账，当前人工安全证据仅允许无外部待确认操作的STOPPED/NO_EFFECT；未知保持资源占用。",false,true),
        tool::<DecisionResolve,DecisionResult>("co_partner_decision_resolve","OWNER解析真实人工决策，恢复原阶段，不越过领取门禁。",false,true),
        tool::<DecisionList,ListPage<Decision>>("co_partner_decision_list","当前项目决策分页与结果。",true,false),
        tool::<AuditList,ListPage<AuditEvent>>("co_partner_audit_list","授权项目实际数据读取；列表采用签名keyset分页。",true,false),
        tool::<FindingList,ListPage<Finding>>("co_partner_finding_list","授权项目实际数据读取；列表采用签名keyset分页。",true,false),
        tool::<ReviewList,ListPage<Review>>("co_partner_review_list","授权项目实际数据读取；列表采用签名keyset分页。",true,false),
        tool::<ExecutionGet,ExecutionDetails>("co_partner_execution_get","授权项目实际数据读取；列表采用签名keyset分页。",true,false),
        tool::<WorkItemGet,WorkItemDetails>("co_partner_work_item_get","授权项目实际数据读取；列表采用签名keyset分页。",true,false),
        tool::<WorkItemList,ListPage<WorkItem>>("co_partner_work_item_list","授权项目实际数据读取；列表采用签名keyset分页。",true,false),
        tool::<RequirementHistory,HistoryPage>("co_partner_requirement_history","授权项目实际数据读取；列表采用签名keyset分页。",true,false),
        tool::<RequirementList,ListPage<Requirement>>("co_partner_requirement_list","授权项目实际数据读取；列表采用签名keyset分页。",true,false),
        tool::<ExecutorList,ListPage<PrincipalProfile>>("co_partner_executor_list","授权项目实际数据读取；列表采用签名keyset分页。",true,false),
        tool::<RequirementGet,RequirementResult>("co_partner_requirement_get","Read an authorized requirement and its selected immutable version/run.",true,false),
    ]
}
fn failure(actor: &AuthContext, error: ControlError) -> CallToolResult {
    let value = serde_json::to_value(ApiFailure {
        api_version: "1".into(),
        request_id: actor.request_id.clone(),
        server_time: Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true),
        ok: false,
        error,
    })
    .expect("plain business error is serializable");
    CallToolResult::structured_error(value)
}
fn invalid_input() -> ControlError {
    ControlError {
        code: ErrorCode::InvalidArgument,
        message: "Tool arguments do not match the documented schema.".into(),
        retryable: false,
        details: Default::default(),
    }
}
fn decode<T: DeserializeOwned>(args: Map<String, Value>) -> ControlResult<T> {
    serde_json::from_value(Value::Object(args)).map_err(|_| invalid_input())
}
fn committed<T: Serialize>(
    actor: &AuthContext,
    result: ControlResult<ApiSuccess<T>>,
) -> CallToolResult {
    match result {
        Ok(response) => match serde_json::to_value(response) {
            Ok(value) => CallToolResult::structured(value),
            Err(_) => failure(
                actor,
                ControlError {
                    code: ErrorCode::InternalError,
                    message: "Response encoding failed.".into(),
                    retryable: false,
                    details: Default::default(),
                },
            ),
        },
        Err(error) => failure(actor, error),
    }
}
fn read<T: Serialize>(actor: &AuthContext, result: ControlResult<T>) -> CallToolResult {
    let wrapped = result.map(|result| ApiSuccess {
        api_version: "1".into(),
        request_id: actor.request_id.clone(),
        server_time: Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true),
        ok: true,
        result,
    });
    committed(actor, wrapped)
}
impl ServerHandler for McpHandler {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("co-partner",env!("CARGO_PKG_VERSION")))
            .with_instructions("Co-Partner durable control plane. All listed tools use validated local persistence; external provider-dependent modes require separately configured trusted adapters.")
    }
    fn get_tool(&self, name: &str) -> Option<Tool> {
        tools().into_iter().find(|t| t.name == name)
    }
    async fn list_tools(
        &self,
        request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        if request.and_then(|r| r.cursor).is_some() {
            return Err(ErrorData::invalid_params("No cursor was issued.", None));
        }
        Ok(ListToolsResult::with_all_items(tools()))
    }
    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let actor = if let Some(identity) = self.identity.as_ref() {
            identity.request_context()
        } else {
            let authorization = _context
                .extensions
                .get::<axum::http::request::Parts>()
                .and_then(|parts| parts.extensions.get::<HttpAuthorization>())
                .ok_or_else(|| {
                    ErrorData::invalid_request("Authenticated HTTP request context required.", None)
                })?;
            // Recheck after body parsing: a revoked token cannot wait with a partial request
            // and begin a new business operation after authorization has been withdrawn.
            if !authorization_current(&self.service, authorization).await {
                return Err(ErrorData::invalid_request(
                    "HTTP authorization is no longer current.",
                    None,
                ));
            }
            authorization.actor.clone()
        };
        if request.request_state.is_some() || request.input_responses.is_some() {
            return Err(ErrorData::invalid_params(
                "Co-Partner does not use intermediate MCP input state.",
                None,
            ));
        }
        let args = request.arguments.unwrap_or_default();
        let result = match request.name.as_ref() {
            "co_partner_project_register" => match decode::<ProjectRegister>(args) {
                Ok(input) => committed(&actor, self.service.project_register(&actor, input).await),
                Err(e) => failure(&actor, e),
            },
            "co_partner_project_get" => match decode::<ProjectGet>(args) {
                Ok(input) => read(&actor, self.service.project_get(&actor, input).await),
                Err(e) => failure(&actor, e),
            },
            "co_partner_project_policy_update" => match decode::<ProjectPolicyUpdate>(args) {
                Ok(input) => committed(
                    &actor,
                    self.service.project_policy_update(&actor, input).await,
                ),
                Err(e) => failure(&actor, e),
            },
            "co_partner_project_set_enabled" => match decode::<ProjectSetEnabled>(args) {
                Ok(input) => committed(
                    &actor,
                    self.service.project_set_enabled(&actor, input).await,
                ),
                Err(e) => failure(&actor, e),
            },
            "co_partner_executor_register" => match decode::<ExecutorRegister>(args) {
                Ok(input) => committed(&actor, self.service.executor_register(&actor, input).await),
                Err(e) => failure(&actor, e),
            },
            "co_partner_project_member_set" => match decode::<ProjectMemberSet>(args) {
                Ok(input) => {
                    committed(&actor, self.service.project_member_set(&actor, input).await)
                }
                Err(e) => failure(&actor, e),
            },
            "co_partner_requirement_create" => match decode::<RequirementCreate>(args) {
                Ok(input) => {
                    committed(&actor, self.service.requirement_create(&actor, input).await)
                }
                Err(e) => failure(&actor, e),
            },
            "co_partner_requirement_update" => match decode::<RequirementUpdate>(args) {
                Ok(input) => {
                    committed(&actor, self.service.requirement_update(&actor, input).await)
                }
                Err(e) => failure(&actor, e),
            },
            "co_partner_requirement_activate" => match decode::<RequirementActivate>(args) {
                Ok(input) => committed(
                    &actor,
                    self.service.requirement_activate(&actor, input).await,
                ),
                Err(e) => failure(&actor, e),
            },
            "co_partner_work_item_claim" => match decode::<WorkItemClaim>(args) {
                Ok(input) => committed(&actor, self.service.work_item_claim(&actor, input).await),
                Err(e) => failure(&actor, e),
            },
            "co_partner_execution_heartbeat" => match decode::<ExecutionHeartbeat>(args) {
                Ok(input) => committed(
                    &actor,
                    self.service.execution_heartbeat(&actor, input).await,
                ),
                Err(e) => failure(&actor, e),
            },
            "co_partner_execution_report" => match decode::<ExecutionReport>(args) {
                Ok(input) => committed(&actor, self.service.execution_report(&actor, input).await),
                Err(e) => failure(&actor, e),
            },
            "co_partner_evidence_add" => match decode::<EvidenceAdd>(args) {
                Ok(input) => committed(&actor, self.service.evidence_add(&actor, input).await),
                Err(e) => failure(&actor, e),
            },
            "co_partner_evidence_verify" => match decode::<EvidenceVerify>(args) {
                Ok(input) => committed(&actor, self.service.evidence_verify(&actor, input).await),
                Err(e) => failure(&actor, e),
            },
            "co_partner_evidence_attest" => match decode::<EvidenceAttest>(args) {
                Ok(input) => committed(&actor, self.service.evidence_attest(&actor, input).await),
                Err(e) => failure(&actor, e),
            },
            "co_partner_review_submit" => match decode::<ReviewSubmit>(args) {
                Ok(input) => committed(&actor, self.service.review_submit(&actor, input).await),
                Err(e) => failure(&actor, e),
            },
            "co_partner_delivery_prepare" => match decode::<DeliveryPrepare>(args) {
                Ok(input) => committed(&actor, self.service.delivery_prepare(&actor, input).await),
                Err(e) => failure(&actor, e),
            },
            "co_partner_delivery_confirm" => match decode::<DeliveryConfirm>(args) {
                Ok(input) => committed(&actor, self.service.delivery_confirm(&actor, input).await),
                Err(e) => failure(&actor, e),
            },
            "co_partner_project_list" => match decode::<ProjectList>(args) {
                Ok(input) => read(&actor, self.service.project_list(&actor, input).await),
                Err(e) => failure(&actor, e),
            },
            "co_partner_delivery_get" => match decode::<DeliveryGet>(args) {
                Ok(input) => read(&actor, self.service.delivery_get(&actor, input).await),
                Err(e) => failure(&actor, e),
            },
            "co_partner_evidence_list" => match decode::<EvidenceList>(args) {
                Ok(input) => read(&actor, self.service.evidence_list(&actor, input).await),
                Err(e) => failure(&actor, e),
            },
            "co_partner_execution_list" => match decode::<ExecutionList>(args) {
                Ok(input) => read(&actor, self.service.execution_list(&actor, input).await),
                Err(e) => failure(&actor, e),
            },
            "co_partner_requirement_pause" => match decode::<RunControl>(args) {
                Ok(input) => committed(&actor, self.service.requirement_pause(&actor, input).await),
                Err(e) => failure(&actor, e),
            },
            "co_partner_requirement_resume" => match decode::<RunControl>(args) {
                Ok(input) => {
                    committed(&actor, self.service.requirement_resume(&actor, input).await)
                }
                Err(e) => failure(&actor, e),
            },
            "co_partner_requirement_cancel" => match decode::<RunControl>(args) {
                Ok(input) => {
                    committed(&actor, self.service.requirement_cancel(&actor, input).await)
                }
                Err(e) => failure(&actor, e),
            },
            "co_partner_work_item_pause" => match decode::<WorkControl>(args) {
                Ok(input) => committed(&actor, self.service.work_item_pause(&actor, input).await),
                Err(e) => failure(&actor, e),
            },
            "co_partner_work_item_resume" => match decode::<WorkControl>(args) {
                Ok(input) => committed(&actor, self.service.work_item_resume(&actor, input).await),
                Err(e) => failure(&actor, e),
            },
            "co_partner_work_item_cancel" => match decode::<WorkControl>(args) {
                Ok(input) => committed(&actor, self.service.work_item_cancel(&actor, input).await),
                Err(e) => failure(&actor, e),
            },
            "co_partner_execution_reconcile" => match decode::<ExecutionReconcile>(args) {
                Ok(input) => committed(
                    &actor,
                    self.service.execution_reconcile(&actor, input).await,
                ),
                Err(e) => failure(&actor, e),
            },
            "co_partner_decision_resolve" => match decode::<DecisionResolve>(args) {
                Ok(input) => committed(&actor, self.service.decision_resolve(&actor, input).await),
                Err(e) => failure(&actor, e),
            },
            "co_partner_decision_list" => match decode::<DecisionList>(args) {
                Ok(input) => read(&actor, self.service.decision_list(&actor, input).await),
                Err(e) => failure(&actor, e),
            },
            "co_partner_executor_list" => match decode::<ExecutorList>(args) {
                Ok(input) => read(&actor, self.service.executor_list(&actor, input).await),
                Err(e) => failure(&actor, e),
            },
            "co_partner_requirement_list" => match decode::<RequirementList>(args) {
                Ok(input) => read(&actor, self.service.requirement_list(&actor, input).await),
                Err(e) => failure(&actor, e),
            },
            "co_partner_requirement_history" => match decode::<RequirementHistory>(args) {
                Ok(input) => read(
                    &actor,
                    self.service.requirement_history(&actor, input).await,
                ),
                Err(e) => failure(&actor, e),
            },
            "co_partner_work_item_list" => match decode::<WorkItemList>(args) {
                Ok(input) => read(&actor, self.service.work_item_list(&actor, input).await),
                Err(e) => failure(&actor, e),
            },
            "co_partner_work_item_get" => match decode::<WorkItemGet>(args) {
                Ok(input) => read(&actor, self.service.work_item_get(&actor, input).await),
                Err(e) => failure(&actor, e),
            },
            "co_partner_execution_get" => match decode::<ExecutionGet>(args) {
                Ok(input) => read(&actor, self.service.execution_get(&actor, input).await),
                Err(e) => failure(&actor, e),
            },
            "co_partner_review_list" => match decode::<ReviewList>(args) {
                Ok(input) => read(&actor, self.service.review_list(&actor, input).await),
                Err(e) => failure(&actor, e),
            },
            "co_partner_finding_list" => match decode::<FindingList>(args) {
                Ok(input) => read(&actor, self.service.finding_list(&actor, input).await),
                Err(e) => failure(&actor, e),
            },
            "co_partner_audit_list" => match decode::<AuditList>(args) {
                Ok(input) => read(&actor, self.service.audit_list(&actor, input).await),
                Err(e) => failure(&actor, e),
            },
            "co_partner_requirement_get" => match decode::<RequirementGet>(args) {
                Ok(input) => read(&actor, self.service.requirement_get(&actor, input).await),
                Err(e) => failure(&actor, e),
            },
            _ => return Err(ErrorData::method_not_found::<CallToolRequestMethod>()),
        };
        Ok(result.into())
    }
}

/// Explicit trusted resource-server configuration. The HTTP listener stays loopback
/// only; a deployment-owned TLS reverse proxy is required for external clients.
/// Public issuer keys are supplied by the operator (no caller-provided URLs/JWKs).
pub(crate) struct HttpConfig {
    legacy_enabled: bool,
    bind: std::net::SocketAddr,
    issuer: String,
    resource: String,
    host: String,
    origin: String,
    metadata_uri: String,
    keys: std::collections::BTreeMap<String, jsonwebtoken::DecodingKey>,
    admin_subjects: std::collections::BTreeSet<String>,
}

#[derive(Deserialize)]
struct PublicKeySet {
    keys: Vec<PublicKey>,
}
#[derive(Deserialize)]
struct PublicKey {
    kid: String,
    kty: String,
    alg: Option<String>,
    #[serde(rename = "use")]
    usage: Option<String>,
    key_ops: Option<Vec<String>>,
    n: Option<String>,
    e: Option<String>,
}

impl HttpConfig {
    pub(crate) fn from_env() -> Result<Self, String> {
        use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
        use std::{env, io::Read, path::Path};
        let reject = || "Invalid trusted HTTP OAuth configuration.".to_owned();
        if env::var("CO_PARTNER_HTTP_ENABLED").as_deref() != Ok("1") {
            return Err("Explicit HTTP resource-server profile required.".into());
        }
        let bind: std::net::SocketAddr = env::var("CO_PARTNER_HTTP_BIND")
            .unwrap_or_else(|_| "127.0.0.1:8080".into())
            .parse()
            .map_err(|_| reject())?;
        if !bind.ip().is_loopback() {
            return Err(
                "HTTP listener must bind loopback behind a trusted TLS reverse proxy.".into(),
            );
        }
        // Fresh installations can explicitly choose native-only, without inventing legacy JWKS.
        // Never infer this mode from missing or partial legacy configuration.
        match env::var("CO_PARTNER_NATIVE_ONLY").as_deref() {
            Ok("1") => {
                if [
                    "CO_PARTNER_OAUTH_ISSUER",
                    "CO_PARTNER_OAUTH_RESOURCE",
                    "CO_PARTNER_OAUTH_JWKS_FILE",
                    "CO_PARTNER_OAUTH_ADMIN_SUBJECTS",
                    "CO_PARTNER_FEDERATED_PROFILE",
                ]
                .iter()
                .any(|k| env::var_os(k).is_some())
                {
                    return Err(
                        "Native-only mode rejects legacy or external federation configuration."
                            .into(),
                    );
                }
                let origin = env::var("CO_PARTNER_NATIVE_OAUTH_ORIGIN").map_err(|_| reject())?;
                let url = url::Url::parse(&origin).map_err(|_| reject())?;
                if url.scheme() != "https"
                    || url.host_str().is_none()
                    || url.origin().ascii_serialization() != origin
                {
                    return Err(reject());
                }
                return Ok(Self {
                    legacy_enabled: false,
                    bind,
                    issuer: origin.clone(),
                    resource: format!("{origin}/mcp"),
                    host: url.host_str().ok_or_else(reject)?.into(),
                    origin: origin.clone(),
                    metadata_uri: format!("{origin}/.well-known/oauth-protected-resource/mcp"),
                    keys: Default::default(),
                    admin_subjects: Default::default(),
                });
            }
            Ok("0") | Err(&env::VarError::NotPresent) => {}
            _ => return Err(reject()),
        }
        let issuer = env::var("CO_PARTNER_OAUTH_ISSUER").map_err(|_| reject())?;
        let resource = env::var("CO_PARTNER_OAUTH_RESOURCE").map_err(|_| reject())?;
        let checked = |value: &str| -> Result<url::Url, String> {
            let u = url::Url::parse(value).map_err(|_| reject())?;
            if u.scheme() != "https"
                || u.host_str().is_none()
                || !u.username().is_empty()
                || u.password().is_some()
                || u.query().is_some()
                || u.fragment().is_some()
            {
                return Err(reject());
            }
            Ok(u)
        };
        checked(&issuer)?;
        let resource_url = checked(&resource)?;
        if resource_url.path() != "/mcp" {
            return Err(reject());
        }
        let host = resource_url.host_str().ok_or_else(reject)?.to_owned();
        let port = resource_url.port_or_known_default().ok_or_else(reject)?;
        let origin = format!("https://{host}:{port}");
        let metadata_uri = format!(
            "{}/.well-known/oauth-protected-resource/mcp",
            resource.trim_end_matches("/mcp")
        );
        let path = env::var("CO_PARTNER_OAUTH_JWKS_FILE").map_err(|_| reject())?;
        validate_public_key_path(Path::new(&path))?;
        let mut bytes = Vec::new();
        std::fs::File::open(path)
            .map_err(|_| reject())?
            .take(65_537)
            .read_to_end(&mut bytes)
            .map_err(|_| reject())?;
        if bytes.len() > 65_536 {
            return Err(reject());
        }
        let set: PublicKeySet = serde_json::from_slice(&bytes).map_err(|_| reject())?;
        if set.keys.is_empty() || set.keys.len() > 32 {
            return Err(reject());
        }
        let mut keys = std::collections::BTreeMap::new();
        for key in set.keys {
            if key.kty != "RSA"
                || key.alg.as_deref().is_some_and(|v| v != "RS256")
                || key.usage.as_deref().is_some_and(|v| v != "sig")
                || key
                    .key_ops
                    .as_ref()
                    .is_some_and(|ops| !ops.iter().any(|o| o == "verify"))
            {
                continue;
            }
            let (Some(n), Some(e)) = (key.n, key.e) else {
                return Err(reject());
            };
            let bytes = URL_SAFE_NO_PAD.decode(&n).map_err(|_| reject())?;
            let exponent = URL_SAFE_NO_PAD.decode(&e).map_err(|_| reject())?;
            if key.kid.is_empty()
                || key.kid.len() > 256
                || bytes.len() < 256
                || bytes.len() > 1024
                || bytes[0] == 0
                || (bytes.len() == 256 && bytes[0] < 128)
                || exponent.is_empty()
                || exponent.len() > 8
                || exponent[exponent.len() - 1] % 2 == 0
            {
                return Err(reject());
            }
            let decoding =
                jsonwebtoken::DecodingKey::from_rsa_components(&n, &e).map_err(|_| reject())?;
            if keys.insert(key.kid, decoding).is_some() {
                return Err(reject());
            }
        }
        if keys.is_empty() {
            return Err(reject());
        }
        let admin_subjects = env::var("CO_PARTNER_OAUTH_ADMIN_SUBJECTS")
            .unwrap_or_default()
            .split(',')
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect::<std::collections::BTreeSet<_>>();
        if admin_subjects.len() > 100
            || admin_subjects
                .iter()
                .any(|s| s.len() > 1024 || s.trim() != s)
        {
            return Err(reject());
        }
        Ok(Self {
            legacy_enabled: true,
            bind,
            issuer,
            resource,
            host,
            origin,
            metadata_uri,
            keys,
            admin_subjects,
        })
    }

    fn claims(&self, token: &str) -> Result<AccessClaims, AuthFailure> {
        use jsonwebtoken::{Algorithm, Validation};
        if !self.legacy_enabled
            || token.is_empty()
            || token.len() > 8192
            || token.bytes().any(|b| b.is_ascii_whitespace())
        {
            return Err(AuthFailure::Invalid);
        }
        let header = jsonwebtoken::decode_header(token).map_err(|_| AuthFailure::Invalid)?;
        if header.alg != Algorithm::RS256
            || !matches!(header.typ.as_deref(), Some("at+jwt" | "application/at+jwt"))
            || header.jku.is_some()
            || header.jwk.is_some()
            || header.x5u.is_some()
            || header.x5c.is_some()
            || header.crit.is_some()
            || header.enc.is_some()
            || header.zip.is_some()
        {
            return Err(AuthFailure::Invalid);
        }
        let key = header
            .kid
            .as_ref()
            .and_then(|id| self.keys.get(id))
            .ok_or(AuthFailure::Invalid)?;
        let mut validation = Validation::new(Algorithm::RS256);
        validation.set_required_spec_claims(&["exp", "iss", "aud", "sub"]);
        validation.set_issuer(&[&self.issuer]);
        validation.set_audience(&[&self.resource]);
        validation.leeway = 0;
        validation.validate_nbf = true;
        let claims = jsonwebtoken::decode::<AccessClaims>(token, key, &validation)
            .map_err(|_| AuthFailure::Invalid)?
            .claims;
        let now = Utc::now().timestamp();
        // Access tokens, not ID tokens; pin resource exactly and use bounded lifetimes.
        let audience_ok = claims.aud.as_str() == Some(&self.resource)
            || claims
                .aud
                .as_array()
                .is_some_and(|a| a.len() == 1 && a[0].as_str() == Some(&self.resource));
        if !audience_ok
            || claims.iss != self.issuer
            || claims.sub.is_empty()
            || claims.sub.len() > 1024
            || claims.iat > now
            || claims.exp <= now
            || claims.exp <= claims.iat
            || claims.exp.saturating_sub(claims.iat) > 3600
            || claims.scope.len() > 4096
        {
            return Err(AuthFailure::Invalid);
        }
        if !claims
            .scope
            .split_ascii_whitespace()
            .any(|s| s == "co-partner:mcp")
        {
            return Err(AuthFailure::Scope);
        }
        Ok(claims)
    }
}

#[cfg(target_os = "linux")]
fn validate_public_key_path(path: &std::path::Path) -> Result<(), String> {
    use std::{fs, os::unix::fs::MetadataExt};
    let reject = || "Unsafe trusted OAuth public-key path.".to_owned();
    if !path.is_absolute() || path.canonicalize().map_err(|_| reject())? != path {
        return Err(reject());
    }
    let uid = rustix::process::geteuid().as_raw();
    for ancestor in path.ancestors() {
        let m = fs::symlink_metadata(ancestor).map_err(|_| reject())?;
        if !(m.uid() == uid || m.uid() == 0)
            || m.mode() & 0o022 != 0 && (!m.is_dir() || m.mode() & 0o1000 == 0)
        {
            return Err(reject());
        }
        if ancestor == path {
            if !m.is_file() || m.nlink() != 1 {
                return Err(reject());
            }
        } else if !m.is_dir() {
            return Err(reject());
        }
    }
    Ok(())
}
#[cfg(not(target_os = "linux"))]
fn validate_public_key_path(_: &std::path::Path) -> Result<(), String> {
    Err("HTTP trusted storage currently supports Linux only.".into())
}

#[derive(Deserialize)]
struct AccessClaims {
    iss: String,
    sub: String,
    aud: Value,
    exp: i64,
    iat: i64,
    scope: String,
}
enum AuthFailure {
    Invalid,
    Scope,
}
#[derive(Clone)]
struct HttpAuthorization {
    actor: AuthContext,
    expires_at: i64,
    // Only for re-introspection of live WSS connections. Never serialized, persisted or logged.
    federated_credential: Option<Arc<str>>,
}
#[derive(Clone)]
struct HttpState {
    config: Arc<HttpConfig>,
    service: ControlService,
    in_flight: Arc<tokio::sync::Semaphore>,
    principals: Arc<
        std::sync::Mutex<
            std::collections::BTreeMap<String, std::sync::Weak<tokio::sync::Semaphore>>,
        >,
    >,
}

async fn authorization_current(service: &ControlService, auth: &HttpAuthorization) -> bool {
    if auth.expires_at <= Utc::now().timestamp() {
        return false;
    }
    if let Some(sid) = auth.actor.web_session_id.as_deref() {
        return match &auth.federated_credential {
            Some(token) => service.web_validate(token).await.is_ok_and(|v| {
                v.principal_id == auth.actor.principal_id
                    && v.admin == auth.actor.global_admin
                    && v.session_id == sid
                    && v.expires_at == auth.expires_at
            }),
            None => false,
        };
    }
    if let Some(token) = &auth.federated_credential {
        service.federated_auth(token).await.is_ok_and(|(a, e)| {
            a.principal_id == auth.actor.principal_id
                && a.global_admin == auth.actor.global_admin
                && e == auth.expires_at
        })
    } else {
        true
    }
}
fn external_lane(h: &axum::http::HeaderMap, state: &HttpState) -> Result<bool, ()> {
    use axum::http::header::{HOST, ORIGIN};
    if h.get_all(HOST).iter().count() != 1 {
        return Err(());
    }
    let a = h
        .get(HOST)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<axum::http::uri::Authority>().ok())
        .ok_or(())?;
    if a.as_str().contains('@') {
        return Err(());
    }
    let rendered = url::Url::parse(&format!("https://{}", a.as_str()))
        .map_err(|_| ())?
        .origin()
        .ascii_serialization();
    let external = state
        .service
        .federated_profile()
        .is_some_and(|p| p.origin == rendered);
    if !external && !state.config.legacy_enabled {
        return Err(());
    }
    let legacy = url::Url::parse(&state.config.origin)
        .map_err(|_| ())?
        .origin()
        .ascii_serialization();
    if !external && rendered != legacy && !matches!(a.host(), "localhost" | "127.0.0.1" | "[::1]") {
        return Err(());
    }
    let expected = if external { &rendered } else { &legacy };
    if h.get_all(ORIGIN).iter().count() > 1
        || h.get(ORIGIN)
            .is_some_and(|v| v.to_str().ok() != Some(expected.as_str()))
    {
        return Err(());
    }
    Ok(external)
}

fn challenge(metadata: &str, failure: AuthFailure) -> axum::response::Response {
    use axum::{
        http::{header::WWW_AUTHENTICATE, HeaderValue, StatusCode},
        response::IntoResponse,
    };
    let (status, kind) = match failure {
        AuthFailure::Invalid => (StatusCode::UNAUTHORIZED, "invalid_token"),
        AuthFailure::Scope => (StatusCode::FORBIDDEN, "insufficient_scope"),
    };
    let text = format!(
        "Bearer error=\"{kind}\", resource_metadata=\"{}\", scope=\"co-partner:mcp\"",
        metadata
    );
    let mut r = status.into_response();
    if let Ok(value) = HeaderValue::from_str(&text) {
        r.headers_mut().insert(WWW_AUTHENTICATE, value);
    }
    r
}

async fn authenticate_http(
    axum::extract::State(state): axum::extract::State<HttpState>,
    mut request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::{
        http::{header::AUTHORIZATION, StatusCode},
        response::IntoResponse,
    };
    let Ok(_permit) = state.in_flight.clone().try_acquire_owned() else {
        return StatusCode::TOO_MANY_REQUESTS.into_response();
    };
    let external = match external_lane(request.headers(), &state) {
        Ok(v) => v,
        Err(()) => return StatusCode::FORBIDDEN.into_response(),
    };
    let metadata = if external {
        format!(
            "{}/.well-known/oauth-protected-resource/mcp",
            state
                .service
                .federated_profile()
                .expect("configured lane")
                .origin
        )
    } else {
        state.config.metadata_uri.clone()
    };
    let failure = || challenge(&metadata, AuthFailure::Invalid);
    if request.headers().get_all(AUTHORIZATION).iter().count() != 1 {
        return failure();
    }
    let Some(value) = request
        .headers()
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
    else {
        return failure();
    };
    let Some((scheme, token)) = value.split_once(' ') else {
        return failure();
    };
    if !scheme.eq_ignore_ascii_case("bearer") {
        return failure();
    }
    let (actor, expires_at, credential) = if external {
        match state.service.federated_auth(token).await {
            Ok((actor, exp)) => (actor, exp, Some(Arc::<str>::from(token))),
            Err(_) => return failure(),
        }
    } else {
        let claims = match state.config.claims(token) {
            Ok(c) => c,
            Err(e) => return challenge(&metadata, e),
        };
        let admin = state.config.admin_subjects.contains(&claims.sub)
            && claims
                .scope
                .split_ascii_whitespace()
                .any(|s| s == "co-partner:admin");
        let actor = match state
            .service
            .authenticate_remote_subject(&claims.iss, &claims.sub, admin)
            .await
        {
            Ok(a) => a,
            Err(e) if e.retryable => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
            Err(_) => return failure(),
        };
        (actor, claims.exp, None)
    };
    let actor_slots = {
        let Ok(mut slots) = state.principals.lock() else {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        };
        slots.retain(|_, v| v.strong_count() > 0);
        if let Some(existing) = slots
            .get(&actor.principal_id)
            .and_then(std::sync::Weak::upgrade)
        {
            existing
        } else {
            let slots_for_actor = Arc::new(tokio::sync::Semaphore::new(8));
            slots.insert(actor.principal_id.clone(), Arc::downgrade(&slots_for_actor));
            slots_for_actor
        }
    };
    let Ok(_subject_permit) = actor_slots.try_acquire_owned() else {
        return StatusCode::TOO_MANY_REQUESTS.into_response();
    };
    // Request metadata carries only the server-created authorization context,
    // never the raw bearer credential.
    request.headers_mut().remove(AUTHORIZATION);
    let remaining_ms = expires_at
        .saturating_mul(1000)
        .saturating_sub(Utc::now().timestamp_millis());
    if remaining_ms <= 0 {
        return failure();
    }
    request.extensions_mut().insert(HttpAuthorization {
        actor,
        expires_at,
        federated_credential: credential,
    });
    match tokio::time::timeout(
        Duration::from_millis(remaining_ms.min(60_000) as u64),
        next.run(request),
    )
    .await
    {
        Ok(response) => response,
        Err(_) => StatusCode::REQUEST_TIMEOUT.into_response(),
    }
}

#[path = "native_oauth_http.rs"]
mod native_oauth_http;
#[path = "workbench.rs"]
mod workbench;
pub(crate) async fn serve_http(service: ControlService, config: HttpConfig) -> Result<(), String> {
    use axum::{middleware, routing::get, Json, Router};
    use rmcp::transport::streamable_http_server::{
        session::never::NeverSessionManager, StreamableHttpServerConfig, StreamableHttpService,
    };
    let config = Arc::new(config);
    let state = HttpState {
        config: config.clone(),
        service: service.clone(),
        in_flight: Arc::new(tokio::sync::Semaphore::new(32)),
        principals: Arc::new(std::sync::Mutex::new(std::collections::BTreeMap::new())),
    };
    let handler = McpHandler {
        service: service.clone(),
        identity: None,
    };
    let mut hosts = vec![
        "localhost".into(),
        "127.0.0.1".into(),
        "::1".into(),
        config.host.clone(),
    ];
    let mut origins = vec![
        config.origin.clone(),
        url::Url::parse(&config.origin)
            .map_err(|_| "Invalid origin")?
            .origin()
            .ascii_serialization(),
    ];
    if !config.legacy_enabled && !service.native_oauth_enabled() {
        return Err("Native-only startup requires initialized native OAuth.".into());
    }
    if let Some(p) = service.federated_profile() {
        if config.legacy_enabled
            && (p.issuer == config.issuer
                || p.origin
                    == url::Url::parse(&config.origin)
                        .map_err(|_| "Invalid origin")?
                        .origin()
                        .ascii_serialization())
        {
            return Err("Federated and legacy trust domains must be separate.".into());
        }
        hosts.push(
            url::Url::parse(&p.resource)
                .ok()
                .and_then(|u| u.host_str().map(str::to_owned))
                .ok_or("Invalid external resource")?,
        );
        origins.push(p.origin);
    }
    let mut settings = StreamableHttpServerConfig::default()
        .with_allowed_hosts(hosts)
        .with_allowed_origins(origins)
        .enforce_origin_validation();
    settings.legacy_session_mode = false;
    settings.json_response = true;
    settings.max_request_body_bytes = MAX_MESSAGE;
    let sdk = StreamableHttpService::new(
        move || Ok(handler.clone()),
        Arc::new(NeverSessionManager::default()),
        settings,
    );
    let meta_state = state.clone();
    let meta = move |host: axum::http::HeaderMap| {
        let ms = meta_state.clone();
        async move {
            use axum::response::IntoResponse;
            match external_lane(&host,&ms) {
            Ok(true)=>{let p=ms.service.federated_profile().expect("configured lane"); Json(serde_json::json!({"resource":p.resource,"authorization_servers":[p.issuer],"scopes_supported":["co-partner:mcp","co-partner:admin"],"bearer_methods_supported":["header"]})).into_response()},
            Ok(false)=>Json(serde_json::json!({"resource":ms.config.resource,"authorization_servers":[ms.config.issuer],"scopes_supported":["co-partner:mcp","co-partner:admin"],"bearer_methods_supported":["header"]})).into_response(),
            Err(())=>axum::http::StatusCode::FORBIDDEN.into_response()
        }
        }
    };
    let desk_state = state.clone();
    let oauth = move |host: axum::http::HeaderMap| {
        let ms = desk_state.clone();
        async move {
            use axum::response::IntoResponse;
            if external_lane(&host, &ms) == Ok(true) {
                Json(ms.service.federated_profile()).into_response()
            } else {
                axum::http::StatusCode::NOT_FOUND.into_response()
            }
        }
    };
    let app = Router::new()
        .route_service("/mcp", sdk)
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            authenticate_http,
        ))
        .route("/.well-known/oauth-protected-resource/mcp", get(meta))
        .route("/ui/oauth", get(oauth));
    let app = if service.native_oauth_enabled() {
        app.merge(native_oauth_http::routes(state.clone()))
    } else {
        app
    };
    let app = if let Some(path) = std::env::var_os("CO_PARTNER_WORKBENCH_ASSETS") {
        app.merge(workbench::routes(state, path.into())?)
    } else {
        app
    };
    let listener = tokio::net::TcpListener::bind(config.bind)
        .await
        .map_err(|_| "HTTP loopback bind failed.")?;
    let address = listener
        .local_addr()
        .map_err(|_| "HTTP listener address unavailable.")?;
    eprintln!("Authenticated HTTP MCP listening at {address}; trusted TLS reverse proxy required.");
    let reaper = tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(1));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            interval.tick().await;
            match service.reap_expired().await {
                Ok((_, n)) if n > 0 => eprintln!(
                    "Lease reaper deferred {n} inconsistent/unavailable rows; resources retained."
                ),
                Err(_) => eprintln!("Lease reaper deferred; storage or state unavailable."),
                _ => {}
            }
        }
    });
    use axum::serve::ListenerExt;
    let listener = listener.tap_io(|stream| {
        let _ = stream.set_nodelay(true);
    });
    let result = axum::serve(listener, app)
        .await
        .map_err(|_| "HTTP server terminated unexpectedly.".to_owned());
    reaper.abort();
    result
}
