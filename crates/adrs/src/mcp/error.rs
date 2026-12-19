//! The error type returned by the MCP tool implementations.

use super::state::error_text;
use std::fmt;

/// Why a tool call failed.
///
/// Errors from `adrs-core` keep their type, so the router (and the tests)
/// can tell them apart from requests the tool itself refuses. Both become an
/// MCP tool error with the same text: the core error's message followed by
/// its sources.
#[derive(Debug)]
pub(crate) enum ToolError {
    /// An error from `adrs-core`.
    Core(adrs_core::Error),
    /// A request the tool refuses, with the message to show: bad parameters,
    /// a repository it cannot use, or an operation that would lose data.
    Refused(String),
}

impl fmt::Display for ToolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Core(e) => f.write_str(&error_text(e)),
            Self::Refused(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for ToolError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Core(e) => Some(e),
            Self::Refused(_) => None,
        }
    }
}

impl From<adrs_core::Error> for ToolError {
    fn from(e: adrs_core::Error) -> Self {
        Self::Core(e)
    }
}

impl From<String> for ToolError {
    fn from(message: String) -> Self {
        Self::Refused(message)
    }
}

impl From<&str> for ToolError {
    fn from(message: &str) -> Self {
        Self::Refused(message.to_string())
    }
}

/// The result of a tool implementation.
pub(crate) type ToolResult<T> = Result<T, ToolError>;
