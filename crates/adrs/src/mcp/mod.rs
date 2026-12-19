//! MCP (Model Context Protocol) server for ADR integration.
//!
//! This module provides an MCP server that allows AI agents to interact with ADRs.
//! Enable with the `mcp` feature flag.

mod checks;
mod error;
mod params;
mod prompts;
mod resources;
mod responses;
mod router;
mod state;
mod text;
mod tools;

#[cfg(test)]
mod tests;

use anyhow::Result;
use router::build_router_with_access;
use std::path::PathBuf;

/// Run the MCP server on stdio.
pub async fn serve_stdio(root: PathBuf, read_only: bool) -> Result<()> {
    use tower_mcp::StdioTransport;

    let router = build_router_with_access(root, read_only);
    let mut transport = StdioTransport::new(router);
    transport.run().await?;
    Ok(())
}

/// Run the MCP server over HTTP.
#[cfg(feature = "mcp-http")]
pub async fn serve_http(root: PathBuf, addr: std::net::SocketAddr, read_only: bool) -> Result<()> {
    use tower_mcp::HttpTransport;

    let router = build_router_with_access(root, read_only);

    eprintln!("MCP server listening on http://{}/mcp", addr);

    let transport = HttpTransport::new(router);
    transport.serve(&addr.to_string()).await?;

    Ok(())
}
