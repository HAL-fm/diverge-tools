//! The MCP server: three tools, and nothing else.

use std::sync::Arc;

use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
    ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler};
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::tools;

/// The server one MCP session is served by. It holds no state at all: every tool is a pure
/// function of its arguments, which is why this image needs no database, no mounts and no
/// configuration.
#[derive(Clone, Default)]
pub struct Server;

const INSTRUCTIONS: &str = "The workspace's pure transforms. `canonicalize` gives the bytes a \
signature covers and their SHA-256; `redact_text` removes sensitive values from a text and names the \
categories it removed; `classify_identifier` judges one identifier against a registry you supply. \
Every refusal is a code you can key on, and no tool reads a clock, a file or the network.";

fn tool<P: JsonSchema>(name: &'static str, description: &'static str) -> Tool {
    let schema = serde_json::to_value(schemars::schema_for!(P))
        .ok()
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default();
    Tool::new(name, description, Arc::new(schema))
}

/// The three tools.
pub fn all() -> Vec<Tool> {
    vec![
        tool::<tools::Canonicalize>(tools::CANONICALIZE, tools::CANONICALIZE_DESCRIPTION),
        tool::<tools::RedactText>(tools::REDACT, tools::REDACT_DESCRIPTION),
        tool::<tools::ClassifyIdentifier>(tools::CLASSIFY, tools::CLASSIFY_DESCRIPTION),
    ]
}

fn parameters<P: DeserializeOwned>(request: CallToolRequestParams) -> Result<P, String> {
    serde_json::from_value(Value::Object(request.arguments.unwrap_or_default()))
        .map_err(|error| format!("the arguments do not match the tool's schema: {error}"))
}

/// The call, by the tool's name, to its answer.
fn call(request: CallToolRequestParams) -> Result<Value, String> {
    let name = request.name.to_string();
    match name.as_str() {
        tools::CANONICALIZE => Ok(tools::canonicalize(&parameters::<tools::Canonicalize>(
            request,
        )?)),
        tools::REDACT => Ok(tools::redact_text(&parameters::<tools::RedactText>(
            request,
        )?)),
        tools::CLASSIFY => Ok(tools::classify_identifier(&parameters::<
            tools::ClassifyIdentifier,
        >(request)?)),
        other => Err(format!("this tool serves no tool named {other}")),
    }
}

impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(
                "diverge-tools",
                env!("CARGO_PKG_VERSION"),
            ))
            .with_instructions(INSTRUCTIONS)
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(all()))
    }

    /// One of the three tools, by name. A refusal a crate produced is the call's own error result,
    /// so the caller reads the code rather than an internal fault.
    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        if !all().iter().any(|tool| tool.name == request.name) {
            return Err(ErrorData::invalid_params(
                format!("this tool serves no tool named {}", request.name),
                None,
            ));
        }
        let outcome = tokio::task::spawn_blocking(move || call(request))
            .await
            .map_err(|error| ErrorData::internal_error(error.to_string(), None))?;
        Ok(CallToolResponse::from(match outcome {
            Ok(value) => CallToolResult::structured(value),
            Err(message) => CallToolResult::error(vec![ContentBlock::text(message)]),
        }))
    }
}
