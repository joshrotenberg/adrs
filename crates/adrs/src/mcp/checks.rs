//! Argument checks shared by the MCP tools.

use adrs_core::AdrStatus;
use anyhow::Result;

/// How many results `list_adrs`, `search_adrs` and `run_doctor` return
/// when the caller gives no `limit` (#438).
pub(super) const DEFAULT_LIMIT: u32 = 50;

/// One page of results.
pub(super) struct Page<T> {
    /// The selected items.
    pub(super) items: Vec<T>,
    /// How many items there were before paging.
    pub(super) total: usize,
    /// The `offset` that fetches the next page, when there is one.
    pub(super) next_offset: Option<usize>,
}

/// The page of `items` that `offset` and `limit` select. `limit` defaults to
/// [`DEFAULT_LIMIT`].
pub(super) fn page<T>(
    items: impl IntoIterator<Item = T>,
    offset: Option<u32>,
    limit: Option<u32>,
) -> Page<T> {
    let all: Vec<T> = items.into_iter().collect();
    let total = all.len();
    let offset = offset.unwrap_or(0) as usize;
    let limit = limit.unwrap_or(DEFAULT_LIMIT) as usize;
    let items: Vec<T> = all.into_iter().skip(offset).take(limit).collect();
    let end = offset.saturating_add(items.len());
    Page {
        next_offset: (end < total && !items.is_empty()).then_some(end),
        items,
        total,
    }
}

/// Check a status filter with the rule `adrs list --status` uses: a
/// built-in status, or one an ADR here uses.
pub(super) fn check_status_filter(status: &str, adrs: &[adrs_core::Adr]) -> Result<(), String> {
    if adrs_core::is_known_status_filter(status, adrs) {
        return Ok(());
    }
    Err(format!(
        "Unknown status filter '{status}'. Valid values: proposed, accepted, deprecated, \
         superseded, rejected, or a custom status used in this repository"
    ))
}

/// Parse a status given to a status tool.
///
/// Accepts the built-in statuses. Anything else is
/// refused rather than stored as a custom status, so a misspelled status
/// cannot be written silently.
pub(super) fn parse_tool_status(input: &str) -> Result<AdrStatus, String> {
    match input.parse::<AdrStatus>().unwrap() {
        // Infallible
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
