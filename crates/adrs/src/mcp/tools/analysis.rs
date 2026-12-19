//! Analysis tools: `validate_adr`, `suggest_tags`, `run_doctor`.

use crate::mcp::checks::page;
use crate::mcp::params::{RunDoctorParams, SuggestTagsParams, ValidateAdrParams};
use crate::mcp::responses::{
    DoctorIssue, DoctorResult, SectionInfo, SectionStatus, SuggestTagsResult, SuggestedTag,
    ValidationResult,
};
use crate::mcp::state::AdrState;
use crate::mcp::state::{error_text, relative_path};
use crate::mcp::text::{keyword_matches, tag_analysis_text};
use adrs_core::{FilteredReport, IssueSeverity, check_all_filtered, validate_adr};
use anyhow::Result;

impl AdrState {
    pub(crate) fn validate_adr_impl(&self, params: ValidateAdrParams) -> Result<String, String> {
        let repo = self.open_repo()?;
        let adr = repo.get(params.number).map_err(error_text)?;
        let report = validate_adr(&repo, &adr).map_err(error_text)?;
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

        serde_json::to_string(&result).map_err(error_text)
    }

    pub(crate) fn suggest_tags_impl(&self, params: SuggestTagsParams) -> Result<String, String> {
        let repo = self.open_repo()?;
        let adr = repo.get(params.number).map_err(error_text)?;
        let max_tags = params.max_tags.unwrap_or(5);

        let text = tag_analysis_text(&format!(
            "{}\n{}\n{}\n{}",
            adr.title, adr.context, adr.decision, adr.consequences
        ));

        let categories: Vec<(&str, Vec<&str>)> = vec![
            (
                "security",
                vec![
                    "security",
                    "auth",
                    "authentication",
                    "authorization",
                    "encrypt",
                    "password",
                    "token",
                    "oauth",
                    "jwt",
                    "permission",
                    "access control",
                ],
            ),
            (
                "database",
                vec![
                    "database",
                    "sql",
                    "postgres",
                    "mysql",
                    "mongodb",
                    "redis",
                    "schema",
                    "migration",
                    "query",
                    "orm",
                    "persistence",
                    "storage",
                ],
            ),
            (
                "api",
                vec![
                    "api",
                    "rest",
                    "graphql",
                    "endpoint",
                    "http",
                    "grpc",
                    "websocket",
                    "request",
                    "response",
                    "route",
                ],
            ),
            (
                "testing",
                vec![
                    "test",
                    "testing",
                    "unit test",
                    "integration",
                    "e2e",
                    "mock",
                    "fixture",
                    "coverage",
                    "tdd",
                    "bdd",
                ],
            ),
            (
                "infrastructure",
                vec![
                    "infrastructure",
                    "deploy",
                    "docker",
                    "kubernetes",
                    "k8s",
                    "ci/cd",
                    "pipeline",
                    "cloud",
                    "aws",
                    "gcp",
                    "azure",
                    "terraform",
                ],
            ),
            (
                "performance",
                vec![
                    "performance",
                    "cache",
                    "caching",
                    "optimization",
                    "latency",
                    "throughput",
                    "scalability",
                    "load",
                    "benchmark",
                ],
            ),
            (
                "architecture",
                vec![
                    "architecture",
                    "pattern",
                    "microservice",
                    "monolith",
                    "modular",
                    "layer",
                    "component",
                    "design",
                    "structure",
                ],
            ),
            (
                "frontend",
                vec![
                    "frontend",
                    "ui",
                    "ux",
                    "react",
                    "vue",
                    "angular",
                    "css",
                    "html",
                    "component",
                    "browser",
                ],
            ),
            (
                "documentation",
                vec![
                    "documentation",
                    "docs",
                    "readme",
                    "wiki",
                    "guide",
                    "tutorial",
                    "reference",
                    "markdown",
                ],
            ),
            (
                "tooling",
                vec![
                    "tooling",
                    "cli",
                    "tool",
                    "linter",
                    "formatter",
                    "build",
                    "compile",
                    "bundle",
                ],
            ),
        ];

        let mut suggestions: Vec<SuggestedTag> = categories
            .iter()
            .filter_map(|(tag, keywords)| {
                let matches: Vec<&str> = keywords
                    .iter()
                    .filter(|kw| keyword_matches(&text, kw))
                    .copied()
                    .collect();

                if matches.is_empty() {
                    None
                } else {
                    let confidence = (matches.len() as f32 / keywords.len() as f32).min(1.0);
                    let reason = format!("Found keywords: {}", matches.join(", "));
                    Some(SuggestedTag {
                        tag: tag.to_string(),
                        confidence,
                        reason,
                    })
                }
            })
            .collect();

        suggestions.sort_by(|a, b| b.confidence.partial_cmp(&a.confidence).unwrap());
        suggestions.retain(|s| !adr.tags.iter().any(|t| t.eq_ignore_ascii_case(&s.tag)));
        suggestions.truncate(max_tags);

        let result = SuggestTagsResult {
            number: adr.number,
            title: adr.title,
            existing_tags: adr.tags,
            suggested_tags: suggestions,
        };

        serde_json::to_string(&result).map_err(error_text)
    }

    pub(crate) fn run_doctor_impl(&self, params: RunDoctorParams) -> Result<String, String> {
        let RunDoctorParams(params) = params;
        let min_severity = match params.severity.as_deref().map(str::to_lowercase).as_deref() {
            None => IssueSeverity::Info,
            Some("info") => IssueSeverity::Info,
            Some("warning") => IssueSeverity::Warning,
            Some("error") => IssueSeverity::Error,
            Some(other) => {
                return Err(format!(
                    "Invalid severity '{other}'. Valid values: error, warning, info"
                ));
            }
        };
        let repo = self.open_repo()?;
        let FilteredReport {
            report,
            warnings: config_warnings,
            ..
        } = check_all_filtered(&repo, &[]).map_err(error_text)?;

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

        serde_json::to_string(&result).map_err(error_text)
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
