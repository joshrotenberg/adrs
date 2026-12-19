//! Argument checks shared by the MCP tools.

use adrs_core::{AdrStatus, status_matches};
use anyhow::Result;

/// The page of `items` that `offset` and `limit` select; all when both are omitted.
pub(super) fn page<T>(
    items: impl IntoIterator<Item = T>,
    offset: Option<u32>,
    limit: Option<u32>,
) -> Vec<T> {
    items
        .into_iter()
        .skip(offset.unwrap_or(0) as usize)
        .take(limit.map_or(usize::MAX, |l| l as usize))
        .collect()
}

/// Check a status filter: a status tools accept, or one an ADR here uses.
pub(super) fn check_status_filter(status: &str, adrs: &[adrs_core::Adr]) -> Result<(), String> {
    if parse_tool_status(status).is_ok()
        || adrs.iter().any(|adr| status_matches(&adr.status, status))
    {
        return Ok(());
    }
    Err(format!(
        "Unknown status filter '{status}'. Valid values: proposed, accepted, deprecated, \
         superseded, rejected, or a custom status used in this repository"
    ))
}

/// Parse a status given to a status tool.
///
/// Accepts the four built-in statuses plus `rejected`. Anything else is
/// refused rather than stored as a custom status, so a misspelled status
/// cannot be written silently.
pub(super) fn parse_tool_status(input: &str) -> Result<AdrStatus, String> {
    match input.parse::<AdrStatus>().unwrap() {
        // Infallible
        AdrStatus::Custom(s) if s.trim().eq_ignore_ascii_case("rejected") => {
            Ok(AdrStatus::Custom("Rejected".to_string()))
        }
        AdrStatus::Custom(_) => Err(format!(
            "Invalid status '{input}'. Valid values: proposed, accepted, deprecated, superseded, rejected"
        )),
        status => Ok(status),
    }
}

/// `superseded_by` only means something together with the `superseded` status.
pub(super) fn check_superseded_by(
    status: &AdrStatus,
    superseded_by: Option<u32>,
) -> Result<(), String> {
    if superseded_by.is_some() && !matches!(status, AdrStatus::Superseded) {
        return Err(format!(
            "superseded_by can only be used with status 'superseded', not '{status}'"
        ));
    }
    Ok(())
}

/// Refuse a title that is empty or spans more than one line.
pub(super) fn check_title(title: &str) -> Result<(), String> {
    if title.trim().is_empty() {
        return Err("title must not be empty.".to_string());
    }
    if title.contains(['\n', '\r']) {
        return Err("title must be a single line.".to_string());
    }
    Ok(())
}
