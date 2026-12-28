//! MCP tool catalog, dispatch and test-only stdio adapter.
use super::{authorization_current, HttpAuthorization};
use crate::contracts::v1::*;
use crate::service::Services;
use chrono::{SecondsFormat, Utc};
use rmcp::{
    handler::server::common::{schema_for_input, schema_for_output},
    model::{
        CallToolRequestMethod, CallToolRequestParams, CallToolResponse, CallToolResult,
        Implementation, ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig,
        Tool, ToolAnnotations,
    },
    service::RequestContext,
    ErrorData, RoleServer, ServerHandler,
};
use schemars::JsonSchema;
use serde::{de::DeserializeOwned, Serialize};
use serde_json::{Map, Value};
use std::sync::Arc;
#[cfg(feature = "qualification-fixtures")]
use std::time::Duration;
#[cfg(feature = "qualification-fixtures")]
use uuid::Uuid;

#[cfg(feature = "qualification-fixtures")]
use rmcp::{
    transport::{async_rw::AsyncRwTransport, io::stdio_pipes},
    ServiceExt,
};
pub(super) const MAX_MESSAGE: usize = 1024 * 1024;

#[cfg(feature = "qualification-fixtures")]
#[derive(Clone)]
pub(crate) struct LocalIdentity {
    pub(crate) principal_id: String,
    pub(crate) global_admin: bool,
}
#[cfg(feature = "qualification-fixtures")]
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
pub(super) struct McpHandler {
    pub(super) service: Services,
    #[cfg(feature = "qualification-fixtures")]
    pub(super) identity: Option<LocalIdentity>,
}
/// Serve the trusted local stdio profile. This is actual MCP but not a remote/OIDC deployment.
#[cfg(feature = "qualification-fixtures")]
pub(crate) async fn serve_stdio(service: Services, identity: LocalIdentity) -> Result<(), String> {
    service
        .identity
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
    let reaper = super::schedule::spawn(schedule);
    let result = running
        .waiting()
        .await
        .map_err(|_| "MCP service terminated unexpectedly.");
    reaper.abort();
    result?;
    Ok(())
}

mod catalog;
use catalog::tools;
mod handler;
