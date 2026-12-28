use super::*;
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
        static TABLE: std::sync::OnceLock<std::collections::HashMap<String, Tool>> =
            std::sync::OnceLock::new();
        TABLE
            .get_or_init(|| {
                tools()
                    .into_iter()
                    .map(|t| (t.name.to_string(), t))
                    .collect()
            })
            .get(name)
            .cloned()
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
        #[cfg(feature = "qualification-fixtures")]
        let fixture = self.identity.as_ref().map(|id| id.request_context());
        #[cfg(not(feature = "qualification-fixtures"))]
        let fixture: Option<AuthContext> = None;
        let actor = if let Some(actor) = fixture {
            actor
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
            if authorization.read_only
                && !self
                    .get_tool(request.name.as_ref())
                    .and_then(|t| t.annotations)
                    .and_then(|a| a.read_only_hint)
                    .unwrap_or(false)
            {
                return Ok(failure(
                    &authorization.actor,
                    ControlError {
                        code: ErrorCode::Forbidden,
                        message: "This client has read-only access.".into(),
                        retryable: false,
                        details: Default::default(),
                    },
                )
                .into());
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
                Ok(input) => committed(
                    &actor,
                    self.service.project.project_register(&actor, input).await,
                ),
                Err(e) => failure(&actor, e),
            },
            "co_partner_project_get" => match decode::<ProjectGet>(args) {
                Ok(input) => read(
                    &actor,
                    self.service.project.project_get(&actor, input).await,
                ),
                Err(e) => failure(&actor, e),
            },
            "co_partner_project_policy_update" => match decode::<ProjectPolicyUpdate>(args) {
                Ok(input) => committed(
                    &actor,
                    self.service
                        .project
                        .project_policy_update(&actor, input)
                        .await,
                ),
                Err(e) => failure(&actor, e),
            },
            "co_partner_project_set_enabled" => match decode::<ProjectSetEnabled>(args) {
                Ok(input) => committed(
                    &actor,
                    self.service
                        .project
                        .project_set_enabled(&actor, input)
                        .await,
                ),
                Err(e) => failure(&actor, e),
            },
            "co_partner_executor_register" => match decode::<ExecutorRegister>(args) {
                Ok(input) => committed(
                    &actor,
                    self.service.project.executor_register(&actor, input).await,
                ),
                Err(e) => failure(&actor, e),
            },
            "co_partner_project_member_set" => match decode::<ProjectMemberSet>(args) {
                Ok(input) => committed(
                    &actor,
                    self.service.project.project_member_set(&actor, input).await,
                ),
                Err(e) => failure(&actor, e),
            },
            "co_partner_requirement_create" => match decode::<RequirementCreate>(args) {
                Ok(input) => committed(
                    &actor,
                    self.service
                        .requirement
                        .requirement_create(&actor, input)
                        .await,
                ),
                Err(e) => failure(&actor, e),
            },
            "co_partner_requirement_update" => match decode::<RequirementUpdate>(args) {
                Ok(input) => committed(
                    &actor,
                    self.service
                        .requirement
                        .requirement_update(&actor, input)
                        .await,
                ),
                Err(e) => failure(&actor, e),
            },
            "co_partner_requirement_close_external" => {
                match decode::<RequirementCloseExternal>(args) {
                    Ok(input) => committed(
                        &actor,
                        self.service
                            .requirement
                            .requirement_close_external(&actor, input)
                            .await,
                    ),
                    Err(e) => failure(&actor, e),
                }
            }
            "co_partner_requirement_activate" => match decode::<RequirementActivate>(args) {
                Ok(input) => committed(
                    &actor,
                    self.service
                        .requirement
                        .requirement_activate(&actor, input)
                        .await,
                ),
                Err(e) => failure(&actor, e),
            },
            "co_partner_work_item_claim" => match decode::<WorkItemClaim>(args) {
                Ok(input) => committed(
                    &actor,
                    self.service.dispatch.work_item_claim(&actor, input).await,
                ),
                Err(e) => failure(&actor, e),
            },
            "co_partner_execution_heartbeat" => match decode::<ExecutionHeartbeat>(args) {
                Ok(input) => committed(
                    &actor,
                    self.service
                        .execution
                        .execution_heartbeat(&actor, input)
                        .await,
                ),
                Err(e) => failure(&actor, e),
            },
            "co_partner_execution_report" => match decode::<ExecutionReport>(args) {
                Ok(input) => committed(
                    &actor,
                    self.service.execution.execution_report(&actor, input).await,
                ),
                Err(e) => failure(&actor, e),
            },
            "co_partner_evidence_add" => match decode::<EvidenceAdd>(args) {
                Ok(input) => committed(
                    &actor,
                    self.service.evidence.evidence_add(&actor, input).await,
                ),
                Err(e) => failure(&actor, e),
            },
            "co_partner_evidence_verify" => match decode::<EvidenceVerify>(args) {
                Ok(input) => committed(
                    &actor,
                    self.service.evidence.evidence_verify(&actor, input).await,
                ),
                Err(e) => failure(&actor, e),
            },
            "co_partner_evidence_attest" => match decode::<EvidenceAttest>(args) {
                Ok(input) => committed(
                    &actor,
                    self.service.evidence.evidence_attest(&actor, input).await,
                ),
                Err(e) => failure(&actor, e),
            },
            "co_partner_review_submit" => match decode::<ReviewSubmit>(args) {
                Ok(input) => committed(
                    &actor,
                    self.service.review.review_submit(&actor, input).await,
                ),
                Err(e) => failure(&actor, e),
            },
            "co_partner_delivery_prepare" => match decode::<DeliveryPrepare>(args) {
                Ok(input) => committed(
                    &actor,
                    self.service.delivery.delivery_prepare(&actor, input).await,
                ),
                Err(e) => failure(&actor, e),
            },
            "co_partner_delivery_confirm" => match decode::<DeliveryConfirm>(args) {
                Ok(input) => committed(
                    &actor,
                    self.service.delivery.delivery_confirm(&actor, input).await,
                ),
                Err(e) => failure(&actor, e),
            },
            "co_partner_project_list" => match decode::<ProjectList>(args) {
                Ok(input) => read(
                    &actor,
                    self.service.project.project_list(&actor, input).await,
                ),
                Err(e) => failure(&actor, e),
            },
            "co_partner_delivery_get" => match decode::<DeliveryGet>(args) {
                Ok(input) => read(
                    &actor,
                    self.service.delivery.delivery_get(&actor, input).await,
                ),
                Err(e) => failure(&actor, e),
            },
            "co_partner_evidence_list" => match decode::<EvidenceList>(args) {
                Ok(input) => read(
                    &actor,
                    self.service.evidence.evidence_list(&actor, input).await,
                ),
                Err(e) => failure(&actor, e),
            },
            "co_partner_execution_list" => match decode::<ExecutionList>(args) {
                Ok(input) => read(
                    &actor,
                    self.service.execution.execution_list(&actor, input).await,
                ),
                Err(e) => failure(&actor, e),
            },
            "co_partner_requirement_pause" => match decode::<RunControl>(args) {
                Ok(input) => committed(
                    &actor,
                    self.service.run.requirement_pause(&actor, input).await,
                ),
                Err(e) => failure(&actor, e),
            },
            "co_partner_requirement_resume" => match decode::<RunControl>(args) {
                Ok(input) => committed(
                    &actor,
                    self.service.run.requirement_resume(&actor, input).await,
                ),
                Err(e) => failure(&actor, e),
            },
            "co_partner_requirement_cancel" => match decode::<RunControl>(args) {
                Ok(input) => committed(
                    &actor,
                    self.service.run.requirement_cancel(&actor, input).await,
                ),
                Err(e) => failure(&actor, e),
            },
            "co_partner_work_item_pause" => match decode::<WorkControl>(args) {
                Ok(input) => committed(
                    &actor,
                    self.service.work.work_item_pause(&actor, input).await,
                ),
                Err(e) => failure(&actor, e),
            },
            "co_partner_work_item_resume" => match decode::<WorkControl>(args) {
                Ok(input) => committed(
                    &actor,
                    self.service.work.work_item_resume(&actor, input).await,
                ),
                Err(e) => failure(&actor, e),
            },
            "co_partner_work_item_cancel" => match decode::<WorkControl>(args) {
                Ok(input) => committed(
                    &actor,
                    self.service.work.work_item_cancel(&actor, input).await,
                ),
                Err(e) => failure(&actor, e),
            },
            "co_partner_execution_reconcile" => match decode::<ExecutionReconcile>(args) {
                Ok(input) => committed(
                    &actor,
                    self.service
                        .execution
                        .execution_reconcile(&actor, input)
                        .await,
                ),
                Err(e) => failure(&actor, e),
            },
            "co_partner_decision_resolve" => match decode::<DecisionResolve>(args) {
                Ok(input) => committed(
                    &actor,
                    self.service.decision.decision_resolve(&actor, input).await,
                ),
                Err(e) => failure(&actor, e),
            },
            "co_partner_decision_list" => match decode::<DecisionList>(args) {
                Ok(input) => read(
                    &actor,
                    self.service.decision.decision_list(&actor, input).await,
                ),
                Err(e) => failure(&actor, e),
            },
            "co_partner_executor_list" => match decode::<ExecutorList>(args) {
                Ok(input) => read(
                    &actor,
                    self.service.project.executor_list(&actor, input).await,
                ),
                Err(e) => failure(&actor, e),
            },
            "co_partner_requirement_list" => match decode::<RequirementList>(args) {
                Ok(input) => read(
                    &actor,
                    self.service
                        .requirement
                        .requirement_list(&actor, input)
                        .await,
                ),
                Err(e) => failure(&actor, e),
            },
            "co_partner_requirement_history" => match decode::<RequirementHistory>(args) {
                Ok(input) => read(
                    &actor,
                    self.service
                        .requirement
                        .requirement_history(&actor, input)
                        .await,
                ),
                Err(e) => failure(&actor, e),
            },
            "co_partner_work_item_list" => match decode::<WorkItemList>(args) {
                Ok(input) => read(
                    &actor,
                    self.service.work.work_item_list(&actor, input).await,
                ),
                Err(e) => failure(&actor, e),
            },
            "co_partner_work_item_get" => match decode::<WorkItemGet>(args) {
                Ok(input) => read(&actor, self.service.work.work_item_get(&actor, input).await),
                Err(e) => failure(&actor, e),
            },
            "co_partner_execution_get" => match decode::<ExecutionGet>(args) {
                Ok(input) => read(
                    &actor,
                    self.service.execution.execution_get(&actor, input).await,
                ),
                Err(e) => failure(&actor, e),
            },
            "co_partner_review_list" => match decode::<ReviewList>(args) {
                Ok(input) => read(&actor, self.service.review.review_list(&actor, input).await),
                Err(e) => failure(&actor, e),
            },
            "co_partner_finding_list" => match decode::<FindingList>(args) {
                Ok(input) => read(
                    &actor,
                    self.service.review.finding_list(&actor, input).await,
                ),
                Err(e) => failure(&actor, e),
            },
            "co_partner_audit_list" => match decode::<AuditList>(args) {
                Ok(input) => read(&actor, self.service.audit.audit_list(&actor, input).await),
                Err(e) => failure(&actor, e),
            },
            "co_partner_requirement_get" => match decode::<RequirementGet>(args) {
                Ok(input) => read(
                    &actor,
                    self.service
                        .requirement
                        .requirement_get(&actor, input)
                        .await,
                ),
                Err(e) => failure(&actor, e),
            },
            _ => return Err(ErrorData::method_not_found::<CallToolRequestMethod>()),
        };
        Ok(result.into())
    }
}
