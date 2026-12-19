//! Analysis tools: `validate_adr`, `suggest_tags`, `run_doctor`.

use crate::mcp::checks::page;
use crate::mcp::params::{RunDoctorParams, SuggestTagsParams, ValidateAdrParams};
use crate::mcp::responses::{
    DoctorIssue, DoctorResult, SectionInfo, SectionStatus, SuggestTagsResult, SuggestedTag,
    ValidationIssue, ValidationResult,
};
use crate::mcp::state::AdrState;
use crate::mcp::state::{error_text, relative_path};
use crate::mcp::text::{keyword_matches, tag_analysis_text};
use adrs_core::{FilteredReport, IssueSeverity, check_all_filtered};
use anyhow::Result;

impl AdrState {
    pub(crate) fn validate_adr_impl(&self, params: ValidateAdrParams) -> Result<String, String> {
        let repo = self.open_repo()?;
        let adr = repo.get(params.number).map_err(error_text)?;
        let all_adrs = repo.list().map_err(error_text)?;

        let mut issues = Vec::new();

        // Check sections
        let context_present = !adr.context.is_empty();
        let context_empty = adr.context.trim().is_empty();
        let decision_present = !adr.decision.is_empty();
        let decision_empty = adr.decision.trim().is_empty();
        let consequences_present = !adr.consequences.is_empty();
        let consequences_empty = adr.consequences.trim().is_empty();

        // Report missing sections
        if !context_present || context_empty {
            issues.push(ValidationIssue {
                severity: "warning".to_string(),
                message: "Context section is missing or empty".to_string(),
                section: Some("context".to_string()),
            });
        }

        if !decision_present || decision_empty {
            issues.push(ValidationIssue {
                severity: "error".to_string(),
                message: "Decision section is missing or empty".to_string(),
                section: Some("decision".to_string()),
            });
        }

        if !consequences_present || consequences_empty {
            issues.push(ValidationIssue {
                severity: "warning".to_string(),
                message: "Consequences section is missing or empty".to_string(),
                section: Some("consequences".to_string()),
            });
        }

        // Check title
        if adr.title.trim().is_empty() {
            issues.push(ValidationIssue {
                severity: "error".to_string(),
                message: "ADR title is empty".to_string(),
                section: None,
            });
        }

        // Validate links reference existing ADRs
        for link in &adr.links {
            if !all_adrs.iter().any(|a| a.number == link.target) {
                issues.push(ValidationIssue {
                    severity: "error".to_string(),
                    message: format!("Link references non-existent ADR #{}", link.target),
                    section: None,
                });
            }
        }

        // The per-file lint rules `run_doctor` uses, with the same `[doctor]`
        // exclusions, so the two tools agree.
        let lint = adrs_core::lint_adr_filtered(&repo, &adr).map_err(error_text)?;
        for issue in lint.issues {
            issues.push(ValidationIssue {
                severity: match issue.severity {
                    adrs_core::IssueSeverity::Error => "error",
                    adrs_core::IssueSeverity::Warning => "warning",
                    adrs_core::IssueSeverity::Info => "info",
                }
                .to_string(),
                message: format!("[{}] {}", issue.rule_id, issue.message),
                section: None,
            });
        }

        let valid = !issues.iter().any(|i| i.severity == "error");

        let result = ValidationResult {
            number: adr.number,
            title: adr.title,
            valid,
            issues,
            sections: SectionStatus {
                context: SectionInfo {
                    present: context_present,
                    empty: context_empty,
                },
                decision: SectionInfo {
                    present: decision_present,
                    empty: decision_empty,
                },
                consequences: SectionInfo {
                    present: consequences_present,
                    empty: consequences_empty,
                },
            },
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
            .map(|issue| DoctorIssue {
                severity: issue.severity.to_string(),
                rule_id: issue.rule_id.clone(),
                rule_name: issue.rule_name.clone(),
                message: issue.message.clone(),
                path: issue.path.as_ref().map(|p| relative_path(repo.root(), p)),
                line: issue.line,
                adr_number: issue.adr_number,
            })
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
