//! MCP resources: each ADR as `adr://{number}`, plus `adr://index` (#440).
//!
//! Resources let a client attach an ADR to the conversation (for example by
//! @-mentioning it) without the agent calling a tool. They are read-only, so
//! they are served in `--read-only` mode too.

use super::error::{ToolError, ToolResult};
use super::state::{AdrState, get_unique};
use std::collections::HashMap;
use std::sync::Arc;
use tower_mcp::protocol::{
    CompleteParams, CompleteResult, CompletionReference, ReadResourceResult,
};
use tower_mcp::resource::{Resource, ResourceBuilder, ResourceTemplate, ResourceTemplateBuilder};
use tower_mcp::{JsonRpcError, McpRouter};

/// URI of the index resource.
pub(super) const INDEX_URI: &str = "adr://index";
/// URI template of a single ADR.
pub(super) const ADR_URI_TEMPLATE: &str = "adr://{number}";

/// The URI of ADR `number`.
fn adr_uri(number: u32) -> String {
    format!("adr://{number}")
}

impl AdrState {
    /// The index: one line per ADR with its URI, title and status.
    pub(super) fn adr_index_markdown(&self) -> ToolResult<String> {
        let repo = self.open_repo()?;
        let adrs = repo.list()?;
        let mut out = String::from("# Architecture Decision Records\n\n");
        if adrs.is_empty() {
            out.push_str("No ADRs yet.\n");
        }
        for adr in adrs {
            out.push_str(&format!(
                "- [{}. {}]({}) ({})\n",
                adr.number,
                adr.title,
                adr_uri(adr.number),
                adr.status.to_string().to_lowercase()
            ));
        }
        Ok(out)
    }

    /// The markdown file of ADR `number`, as written on disk.
    pub(super) fn adr_markdown(&self, number: u32) -> ToolResult<String> {
        let repo = self.open_repo()?;
        let adr = get_unique(&repo, number)?;
        Ok(repo.read_content(&adr)?)
    }

    /// ADR numbers that start with `prefix`, for URI completion.
    fn adr_numbers_starting_with(&self, prefix: &str) -> Vec<String> {
        let Ok(repo) = self.open_repo() else {
            return Vec::new();
        };
        let Ok(adrs) = repo.list() else {
            return Vec::new();
        };
        let mut numbers: Vec<String> = adrs
            .iter()
            .map(|adr| adr.number.to_string())
            .filter(|n| n.starts_with(prefix))
            .collect();
        numbers.dedup();
        numbers
    }
}

fn markdown(uri: impl Into<String>, text: String) -> ReadResourceResult {
    ReadResourceResult::text_with_mime(uri, text, "text/markdown")
}

/// The `adr://index` resource.
fn index_resource(state: Arc<AdrState>) -> Resource {
    ResourceBuilder::new(INDEX_URI)
        .name("index")
        .title("ADR index")
        .description("Every ADR in the repository with its number, title, status and adr:// URI.")
        .mime_type("text/markdown")
        .handler(move || {
            let state = state.clone();
            async move {
                state
                    .adr_index_markdown()
                    .map(|text| markdown(INDEX_URI, text))
                    .map_err(|e| JsonRpcError::internal_error(e.to_string()).into())
            }
        })
        .build()
}

/// The `adr://{number}` resource template.
fn adr_template(state: Arc<AdrState>) -> ResourceTemplate {
    ResourceTemplateBuilder::new(ADR_URI_TEMPLATE)
        .name("adr")
        .title("ADR")
        .description(
            "One ADR's markdown file, by number (adr://3). See adr://index for the numbers.",
        )
        .mime_type("text/markdown")
        .handler(move |uri: String, vars: HashMap<String, String>| {
            let state = state.clone();
            async move {
                let number = vars
                    .get("number")
                    .and_then(|n| n.parse::<u32>().ok())
                    .ok_or_else(|| JsonRpcError::resource_not_found(&uri))?;
                match state.adr_markdown(number) {
                    Ok(text) => Ok(markdown(uri, text)),
                    Err(ToolError::Core(adrs_core::Error::AdrNotFound(_))) => {
                        Err(JsonRpcError::resource_not_found(&uri).into())
                    }
                    Err(e) => Err(JsonRpcError::internal_error(e.to_string()).into()),
                }
            }
        })
}

/// Register the ADR resources and number completion on `router`.
pub(super) fn register(router: McpRouter, state: Arc<AdrState>) -> McpRouter {
    let completion_state = state.clone();
    router
        .resource(index_resource(state.clone()))
        .resource_template(adr_template(state))
        .completion_handler(move |params: CompleteParams| {
            let state = completion_state.clone();
            async move {
                let values = match &params.reference {
                    CompletionReference::Resource { uri }
                        if uri == ADR_URI_TEMPLATE && params.argument.name == "number" =>
                    {
                        state.adr_numbers_starting_with(&params.argument.value)
                    }
                    _ => Vec::new(),
                };
                Ok(CompleteResult::new(values))
            }
        })
}
