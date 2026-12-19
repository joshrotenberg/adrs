//! Analysis tools: `validate_adr`, `suggest_tags`, `run_doctor`.

use crate::mcp::checks::page;
use crate::mcp::error::ToolResult;
use crate::mcp::params::{RunDoctorParams, SuggestTagsParams, ValidateAdrParams};
use crate::mcp::responses::{
    DoctorIssue, DoctorResult, SectionInfo, SectionStatus, SuggestTagsResult, SuggestedTag,
    ValidationResult,
};
use crate::mcp::state::AdrState;
use crate::mcp::state::relative_path;
use adrs_core::{FilteredReport, IssueSeverity, check_all_filtered, suggest_tags, validate_adr};

impl AdrState {
    pub(crate) fn validate_adr_impl(
        &self,
        params: ValidateAdrParams,
    ) -> ToolResult<ValidationResult> {
        let repo = self.open_repo()?;
        let adr = repo.get(params.number)?;
        let report = validate_adr(&repo, &adr)?;
        let error_count = report.count_by_severity(IssueSeverity::Error);
        let warning_count = report.count_by_severity(IssueSeverity::Warning);
        let info_count = report.count_by_severity(IssueSeverity::Info);
        let issues: Vec<DoctorIssue> = report
            .issues
            .iter()
            .map(|issue| doctor_issue(repo.root(), issue))
            .collect();

        let section = |text: &str| SectionInfo {
            present: !text.is_empty(),
            empty: text.trim().is_empty(),
        };

        let result = ValidationResult {
            number: adr.number,
            valid: error_count == 0,
            error_count,
            warning_count,
            info_count,
            issues,
            sections: SectionStatus {
                context: section(&adr.context),
                decision: section(&adr.decision),
                consequences: section(&adr.consequences),
            },
            title: adr.title,
        };

        Ok(result)
    }

    pub(crate) fn suggest_tags_impl(
        &self,
        params: SuggestTagsParams,
    ) -> ToolResult<SuggestTagsResult> {
        let repo = self.open_repo()?;
        let adr = repo.get(params.number)?;
        let max_tags = params.max_tags.unwrap_or(5);

        let suggestions = suggest_tags(&adr, max_tags)
            .into_iter()
            .map(|s| SuggestedTag {
                reason: format!("Found keywords: {}", s.keywords.join(", ")),
                tag: s.tag,
                confidence: s.confidence,
            })
            .collect();

        let result = SuggestTagsResult {
            number: adr.number,
            title: adr.title,
            existing_tags: adr.tags,
            suggested_tags: suggestions,
        };

        Ok(result)
    }

    pub(crate) fn run_doctor_impl(&self, params: RunDoctorParams) -> ToolResult<DoctorResult> {
        let RunDoctorParams(params) = params;
        let min_severity = match params.severity.as_deref().map(str::to_lowercase).as_deref() {
            None => IssueSeverity::Info,
            Some("info") => IssueSeverity::Info,
            Some("warning") => IssueSeverity::Warning,
            Some("error") => IssueSeverity::Error,
            Some(other) => {
                return Err(format!(
                    "Invalid severity '{other}'. Valid values: error, warning, info"
                )
                .into());
            }
        };
        let repo = self.open_repo()?;
        let FilteredReport {
            report,
            warnings: config_warnings,
            ..
        } = check_all_filtered(&repo, &[])?;

        let error_count = report.count_by_severity(IssueSeverity::Error);
        let warning_count = report.count_by_severity(IssueSeverity::Warning);
        let info_count = report.count_by_severity(IssueSeverity::Info);

        let selected = report
            .issues
            .iter()
            .filter(|issue| issue.severity >= min_severity);
        let page = page(selected, params.offset, params.limit);
        let issues: Vec<DoctorIssue> = page
            .items
            .into_iter()
            .map(|issue| doctor_issue(repo.root(), issue))
            .collect();

        let result = DoctorResult {
            healthy: error_count == 0,
            error_count,
            warning_count,
            info_count,
            total: page.total,
            next_offset: page.next_offset,
            issues,
            config_warnings,
        };

        Ok(result)
    }
}

/// One lint issue as `run_doctor` and `validate_adr` report it.
fn doctor_issue(root: &std::path::Path, issue: &adrs_core::Issue) -> DoctorIssue {
    DoctorIssue {
        severity: issue.severity.to_string(),
        rule_id: issue.rule_id.clone(),
        rule_name: issue.rule_name.clone(),
        message: issue.message.clone(),
        path: issue.path.as_ref().map(|p| relative_path(root, p)),
        line: issue.line,
        adr_number: issue.adr_number,
    }
}
