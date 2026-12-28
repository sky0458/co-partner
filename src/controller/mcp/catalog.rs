use super::*;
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
pub(super) fn tools() -> Vec<Tool> {
    vec![
        tool::<ProjectRegister,ProjectResult>("co_partner_project_register","Register a project and its initial policy with a preprovisioned owner. Requires trusted global administrator.",false,false),
        tool::<ProjectGet,ProjectDetails>("co_partner_project_get","Read an authorized project, current policy and persisted status summary.",true,false),
        tool::<ProjectPolicyUpdate,ProjectResult>("co_partner_project_policy_update","追加不可变项目策略；仅OWNER，可显式双CAS迁移符合条件的旧冻结运行。",false,false),
        tool::<ProjectSetEnabled,Project>("co_partner_project_set_enabled","启用或禁用项目的新调度资格；仅所有者。",false,true),
        tool::<ExecutorRegister,PrincipalProfile>("co_partner_executor_register","登记或更新受信预配执行主体，模型标签不是身份。",false,true),
        tool::<ProjectMemberSet,MembershipResult>("co_partner_project_member_set","设置项目成员角色；撤权废止相关租约并等待对账。",false,true),
        tool::<RequirementCreate,RequirementResult>("co_partner_requirement_create","Persist a draft requirement and its immutable first version.",false,false),
        tool::<RequirementUpdate,RequirementResult>("co_partner_requirement_update","Append a new immutable requirement version using expected_revision. Active runs freeze the head.",false,true),
        tool::<RequirementCloseExternal,RequirementResult>("co_partner_requirement_close_external","仅实际人类OWNER确认当前DRAFT/完全未执行READY版本的外部完成或被替代；CAS、证据指针、保留历史，不伪造平台DONE或任何执行。",false,true),
        tool::<RequirementActivate,ActivationResult>("co_partner_requirement_activate","原子冻结当前需求、策略和完整执行计划；基准SHA尚须实际Git核验。",false,false),
        tool::<WorkItemClaim,ClaimResult>("co_partner_work_item_claim","领取当前实际DEVELOP、REVIEW、VALIDATE（Test）阶段；新流程通用Agent默认可逐阶段领取，独立性按策略，校验可信Git及当前授权。",false,false),
        tool::<ExecutionHeartbeat,Execution>("co_partner_execution_heartbeat","严格身份、fence、序号及当前安全策略核验后续租；过期或撤权不可复活。",false,false),
        tool::<ExecutionReport,ExecutionReportResult>("co_partner_execution_report","开发报告核验候选和路径；验证报告必须满足最新独立可信证据；未知外部副作用保留待对账。",false,true),
        tool::<EvidenceAdd,Evidence>("co_partner_evidence_add","当前有效执行报告证据，始终先标记REPORTED，不自动可信。",false,false),
        tool::<EvidenceVerify,Evidence>("co_partner_evidence_verify","VERIFIER或新流程合格Agent请求受信provider核验精确候选和提供方版本；不得自证。",false,true),
        tool::<EvidenceAttest,Evidence>("co_partner_evidence_attest","VERIFIER或新流程合格Agent请求受信provider无租约核验；OWNER人工声明不得伪装为外部核验证据。",false,true),
        tool::<ReviewSubmit,ReviewResult>("co_partner_review_submit","Review提交结构化发现、判定及验收证据；同一Agent默认允许，独立性按冻结及现行策略，候选与可信最新检查须符合门禁。",false,true),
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
