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
use serde::{de::DeserializeOwned, Serialize};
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
        }
    }
}

#[derive(Clone)]
struct McpHandler {
    service: ControlService,
    identity: LocalIdentity,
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
    let handler = McpHandler { service, identity };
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
            if schedule.reap_expired().await.is_err() {
                eprintln!("Lease reaper deferred; storage or state unavailable.");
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
        let actor = self.identity.request_context();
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
