//! MCP tool response types.

use serde::{Deserialize, Serialize};

/// `list_adrs` output: one page of ADRs.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct AdrList {
    /// ADRs that matched the filters, before paging.
    pub(super) total: usize,
    /// The `offset` that fetches the next page, when there is one.
    pub(super) next_offset: Option<usize>,
    pub(super) adrs: Vec<AdrSummary>,
}

/// `search_adrs` output: one page of matching ADRs.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct SearchResults {
    /// ADRs that matched, before paging.
    pub(super) total: usize,
    /// The `offset` that fetches the next page, when there is one.
    pub(super) next_offset: Option<usize>,
    pub(super) results: Vec<SearchResult>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct AdrSummary {
    pub(super) number: u32,
    pub(super) title: String,
    pub(super) status: String,
    pub(super) date: Option<String>,
    pub(super) tags: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct AdrDetail {
    pub(super) number: u32,
    pub(super) title: String,
    pub(super) status: String,
    pub(super) date: Option<String>,
    pub(super) tags: Vec<String>,
    pub(super) content: String,
    pub(super) links: Vec<LinkInfo>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct LinkInfo {
    pub(super) kind: String,
    pub(super) target: u32,
    pub(super) description: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct ValidationResult {
    pub(super) number: u32,
    pub(super) title: String,
    /// No error-severity issues.
    pub(super) valid: bool,
    pub(super) error_count: usize,
    pub(super) warning_count: usize,
    pub(super) info_count: usize,
    /// The issues `run_doctor` reports for this ADR.
    pub(super) issues: Vec<DoctorIssue>,
    pub(super) sections: SectionStatus,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct SectionStatus {
    pub(super) context: SectionInfo,
    pub(super) decision: SectionInfo,
    pub(super) consequences: SectionInfo,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct SectionInfo {
    pub(super) present: bool,
    pub(super) empty: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct AdrSections {
    pub(super) number: u32,
    pub(super) title: String,
    pub(super) status: String,
    pub(super) date: Option<String>,
    pub(super) tags: Vec<String>,
    pub(super) context: String,
    pub(super) decision: String,
    pub(super) consequences: String,
    pub(super) links: Vec<LinkInfo>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct CompareResult {
    pub(super) source: AdrBrief,
    pub(super) target: AdrBrief,
    pub(super) differences: Differences,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct AdrBrief {
    pub(super) number: u32,
    pub(super) title: String,
    pub(super) status: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Differences {
    pub(super) title_changed: bool,
    pub(super) status_changed: bool,
    pub(super) context: SectionDiff,
    pub(super) decision: SectionDiff,
    pub(super) consequences: SectionDiff,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct SectionDiff {
    pub(super) changed: bool,
    pub(super) source_empty: bool,
    pub(super) target_empty: bool,
    pub(super) source_length: usize,
    pub(super) target_length: usize,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct BulkUpdateResult {
    pub(super) updated: Vec<UpdatedAdr>,
    pub(super) failed: Vec<FailedAdr>,
    pub(super) summary: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct UpdatedAdr {
    pub(super) number: u32,
    pub(super) old_status: String,
    pub(super) new_status: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct FailedAdr {
    pub(super) number: u32,
    pub(super) error: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct SuggestTagsResult {
    pub(super) number: u32,
    pub(super) title: String,
    pub(super) existing_tags: Vec<String>,
    pub(super) suggested_tags: Vec<SuggestedTag>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct SuggestedTag {
    pub(super) tag: String,
    pub(super) confidence: f32,
    pub(super) reason: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct SearchResult {
    pub(super) number: u32,
    pub(super) title: String,
    pub(super) status: String,
    pub(super) date: Option<String>,
    pub(super) tags: Vec<String>,
    pub(super) matches: Vec<MatchSnippet>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct MatchSnippet {
    pub(super) section: String,
    pub(super) snippet: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct DoctorResult {
    pub(super) healthy: bool,
    pub(super) error_count: usize,
    pub(super) warning_count: usize,
    pub(super) info_count: usize,
    /// Issues at or above the requested severity, before paging.
    pub(super) total: usize,
    /// The `offset` that fetches the next page of issues, when there is one.
    pub(super) next_offset: Option<usize>,
    pub(super) issues: Vec<DoctorIssue>,
    /// Non-fatal config diagnostics (same strings CLI `adrs doctor` prints as
    /// `warning:` on stderr), e.g. dual `adrs.toml` / `.adrs.toml`.
    pub(super) config_warnings: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct DoctorIssue {
    pub(super) severity: String,
    pub(super) rule_id: String,
    pub(super) rule_name: String,
    pub(super) message: String,
    pub(super) path: Option<String>,
    pub(super) line: Option<usize>,
    pub(super) adr_number: Option<u32>,
}
