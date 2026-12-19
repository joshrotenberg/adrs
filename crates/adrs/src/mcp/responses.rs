//! MCP tool response types.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// `list_adrs` output: one page of ADRs.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(super) struct AdrList {
    /// ADRs that matched the filters, before paging.
    pub(super) total: usize,
    /// The `offset` that fetches the next page, when there is one.
    pub(super) next_offset: Option<usize>,
    pub(super) adrs: Vec<AdrSummary>,
}

/// `search_adrs` output: one page of matching ADRs.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(super) struct SearchResults {
    /// ADRs that matched, before paging.
    pub(super) total: usize,
    /// The `offset` that fetches the next page, when there is one.
    pub(super) next_offset: Option<usize>,
    pub(super) results: Vec<SearchResult>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(super) struct AdrSummary {
    pub(super) number: u32,
    pub(super) title: String,
    pub(super) status: String,
    pub(super) date: Option<String>,
    pub(super) tags: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(super) struct AdrDetail {
    pub(super) number: u32,
    pub(super) title: String,
    pub(super) status: String,
    pub(super) date: Option<String>,
    pub(super) tags: Vec<String>,
    pub(super) content: String,
    pub(super) links: Vec<LinkInfo>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(super) struct LinkInfo {
    pub(super) kind: String,
    pub(super) target: u32,
    pub(super) description: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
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

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(super) struct SectionStatus {
    pub(super) context: SectionInfo,
    pub(super) decision: SectionInfo,
    pub(super) consequences: SectionInfo,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(super) struct SectionInfo {
    pub(super) present: bool,
    pub(super) empty: bool,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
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

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(super) struct CompareResult {
    pub(super) source: AdrBrief,
    pub(super) target: AdrBrief,
    pub(super) differences: Differences,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(super) struct AdrBrief {
    pub(super) number: u32,
    pub(super) title: String,
    pub(super) status: String,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(super) struct Differences {
    pub(super) title_changed: bool,
    pub(super) status_changed: bool,
    pub(super) context: SectionDiff,
    pub(super) decision: SectionDiff,
    pub(super) consequences: SectionDiff,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(super) struct SectionDiff {
    pub(super) changed: bool,
    pub(super) source_empty: bool,
    pub(super) target_empty: bool,
    pub(super) source_length: usize,
    pub(super) target_length: usize,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(super) struct BulkUpdateResult {
    pub(super) updated: Vec<UpdatedAdr>,
    pub(super) failed: Vec<FailedAdr>,
    pub(super) summary: String,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(super) struct UpdatedAdr {
    pub(super) number: u32,
    pub(super) old_status: String,
    pub(super) new_status: String,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(super) struct FailedAdr {
    pub(super) number: u32,
    pub(super) error: String,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(super) struct SuggestTagsResult {
    pub(super) number: u32,
    pub(super) title: String,
    pub(super) existing_tags: Vec<String>,
    pub(super) suggested_tags: Vec<SuggestedTag>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(super) struct SuggestedTag {
    pub(super) tag: String,
    pub(super) confidence: f32,
    pub(super) reason: String,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(super) struct SearchResult {
    pub(super) number: u32,
    pub(super) title: String,
    pub(super) status: String,
    pub(super) date: Option<String>,
    pub(super) tags: Vec<String>,
    pub(super) matches: Vec<MatchSnippet>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(super) struct MatchSnippet {
    pub(super) section: String,
    pub(super) snippet: String,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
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

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(super) struct DoctorIssue {
    pub(super) severity: String,
    pub(super) rule_id: String,
    pub(super) rule_name: String,
    pub(super) message: String,
    pub(super) path: Option<String>,
    pub(super) line: Option<usize>,
    pub(super) adr_number: Option<u32>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(super) struct CreateResponse {
    pub(super) message: String,
    pub(super) number: u32,
    pub(super) title: String,
    pub(super) status: String,
    pub(super) path: String,
    pub(super) content_populated: bool,
    pub(super) warnings: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(super) struct StatusResponse {
    pub(super) message: String,
    pub(super) number: u32,
    pub(super) new_status: String,
    pub(super) path: String,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(super) struct LinkResponse {
    pub(super) message: String,
    pub(super) source: u32,
    pub(super) target: u32,
    pub(super) source_link_type: String,
    pub(super) target_link_type: String,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(super) struct ContentResponse {
    pub(super) message: String,
    pub(super) number: u32,
    pub(super) path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) renamed_from: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) updated_references: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) warnings: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(super) struct TagsResponse {
    pub(super) message: String,
    pub(super) number: u32,
    pub(super) tags: Vec<String>,
    pub(super) path: String,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(super) struct RepoInfo {
    pub(super) mode: String,
    pub(super) adr_count: usize,
    pub(super) adr_directory: String,
    pub(super) statuses: StatusCounts,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(super) struct StatusCounts {
    pub(super) proposed: usize,
    pub(super) accepted: usize,
    pub(super) deprecated: usize,
    pub(super) superseded: usize,
    pub(super) rejected: usize,
    pub(super) other: usize,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(super) struct RelatedAdr {
    pub(super) number: u32,
    pub(super) title: String,
    pub(super) link_type: String,
    pub(super) direction: String,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(super) struct RelatedResponse {
    pub(super) number: u32,
    pub(super) title: String,
    pub(super) related: Vec<RelatedAdr>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub(super) struct InitResult {
    pub(super) mode: String,
    pub(super) root: String,
    pub(super) config_path: String,
    pub(super) adr_directory: String,
    pub(super) initial_adr_path: Option<String>,
    pub(super) warnings: Vec<String>,
}

/// `list_templates` output.
#[derive(Debug, Serialize, JsonSchema)]
pub(super) struct NamedChoice {
    pub(super) name: &'static str,
    pub(super) description: &'static str,
}

#[derive(Debug, Serialize, JsonSchema)]
pub(super) struct ConfiguredTemplate {
    pub(super) format: Option<String>,
    pub(super) variant: Option<String>,
    pub(super) custom: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub(super) struct ShownTemplate {
    pub(super) format: String,
    pub(super) variant: String,
    pub(super) content: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub(super) struct ListTemplatesResponse {
    pub(super) formats: Vec<NamedChoice>,
    pub(super) variants: Vec<NamedChoice>,
    /// The repository's `[templates]` settings; absent without a repository.
    pub(super) configured: Option<ConfiguredTemplate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) template: Option<ShownTemplate>,
}
