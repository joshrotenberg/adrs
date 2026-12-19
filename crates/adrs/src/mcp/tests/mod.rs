//! Tests for the MCP server, driven through an in-process client.

mod analysis;
mod create;
mod edit;
mod init;
mod metadata;
mod output_schema;
mod read;
mod read_only;
mod resources;

use crate::mcp::responses::{
    AdrDetail, AdrList, AdrSections, AdrSummary, BulkUpdateResult, CompareResult,
    SuggestTagsResult, ValidationResult,
};
use crate::mcp::router::{build_router, build_router_with_access};
use crate::mcp::state::AdrState;
use adrs_core::{AdrStatus, LinkKind, Repository};
use serde_json::json;
use std::path::PathBuf;
use tower_mcp::client::{ChannelTransport, McpClient};

async fn setup_client(ng: bool) -> (McpClient, tempfile::TempDir) {
    let temp = tempfile::tempdir().unwrap();
    adrs_core::Repository::init(temp.path(), None, ng).unwrap();
    let router = build_router(temp.path().to_path_buf());
    let transport = ChannelTransport::new(router);
    let client = McpClient::connect(transport).await.unwrap();
    client.initialize("test-client", "1.0.0").await.unwrap();
    (client, temp)
}

fn madr_file(tmp: &tempfile::TempDir, number: u32) -> String {
    let dir = tmp.path().join("doc/adr");
    let entry = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| {
            p.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with(&format!("{number:04}-"))
        })
        .unwrap();
    std::fs::read_to_string(entry).unwrap()
}
