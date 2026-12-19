//! Read tools: list, get, search, related, sections, compare, export.

use crate::mcp::checks::{check_status_filter, page};
use crate::mcp::params::{
    CompareAdrsParams, ExportAdrsParams, GetAdrParams, GetAdrSectionsParams, GetRelatedParams,
    ListAdrsParams, SearchAdrsParams,
};
use crate::mcp::responses::{
    AdrBrief, AdrDetail, AdrList, AdrSections, AdrSummary, CompareResult, Differences, LinkInfo,
    MatchSnippet, SearchResult, SearchResults, SectionDiff,
};
use crate::mcp::state::AdrState;
use crate::mcp::state::error_text;
use crate::snippet::extract_snippet;
use adrs_core::{AdrFilter, SearchOptions, SearchSection, export_repository};
use anyhow::Result;
use serde::Serialize;
use time::Date;

impl AdrState {
    pub(crate) fn list_adrs_impl(&self, params: ListAdrsParams) -> Result<String, String> {
        let repo = self.open_repo()?;
        let adrs = repo.list().map_err(error_text)?;

        // Parse date filters
        let since_date: Option<Date> = match &params.since {
            Some(s) => Some(
                Date::parse(s, &time::format_description::well_known::Iso8601::DATE)
                    .map_err(|_| format!("Invalid date format: '{}'. Use YYYY-MM-DD.", s))?,
            ),
            None => None,
        };

        let until_date: Option<Date> = match &params.until {
            Some(s) => Some(
                Date::parse(s, &time::format_description::well_known::Iso8601::DATE)
                    .map_err(|_| format!("Invalid date format: '{}'. Use YYYY-MM-DD.", s))?,
            ),
            None => None,
        };

        if let Some(ref status) = params.status {
            check_status_filter(status, &adrs)?;
        }

        let mut filter = AdrFilter::new();
        filter.status = params.status.clone();
        filter.tag = params.tag.clone();
        filter.since = since_date;
        filter.until = until_date;
        filter.decider = params.decider.clone();

        let matching = adrs.iter().filter(|adr| filter.matches(adr));
        let page = page(matching, params.offset, params.limit);
        let summaries: Vec<AdrSummary> = page
            .items
            .into_iter()
            .map(|adr| AdrSummary {
                number: adr.number,
                title: adr.title.clone(),
                status: adr.status.as_str().to_string(),
                date: Some(adr.date.to_string()),
                tags: adr.tags.clone(),
            })
            .collect();

        let list = AdrList {
            total: page.total,
            next_offset: page.next_offset,
            adrs: summaries,
        };
        serde_json::to_string(&list).map_err(error_text)
    }

    pub(crate) fn get_adr_impl(&self, params: GetAdrParams) -> Result<String, String> {
        let repo = self.open_repo()?;
        let adr = repo.get(params.number).map_err(error_text)?;

        let content = repo.read_content(&adr).map_err(error_text)?;

        let detail = AdrDetail {
            number: adr.number,
            title: adr.title.clone(),
            status: adr.status.as_str().to_string(),
            date: Some(adr.date.to_string()),
            tags: adr.tags.clone(),
            content,
            links: adr
                .links
                .iter()
                .map(|l| LinkInfo {
                    kind: l.kind.as_str().to_string(),
                    target: l.target,
                    description: l.description.clone(),
                })
                .collect(),
        };

        serde_json::to_string(&detail).map_err(error_text)
    }

    pub(crate) fn search_adrs_impl(&self, params: SearchAdrsParams) -> Result<String, String> {
        let repo = self.open_repo()?;
        let adrs = repo.list().map_err(error_text)?;

        let case_sensitive = params.case_sensitive.unwrap_or(false);
        let options = SearchOptions::new()
            .title_only(params.title_only.unwrap_or(false))
            .case_sensitive(case_sensitive);

        if let Some(ref status) = params.status {
            check_status_filter(status, &adrs)?;
        }
        let mut filter = AdrFilter::new();
        filter.status = params.status.clone();

        let mut results: Vec<SearchResult> = Vec::new();

        for adr in adrs.iter().filter(|adr| filter.matches(adr)) {
            let body = repo.read_content(adr).map_err(error_text)?;
            let snippets: Vec<MatchSnippet> = adr
                .search_with_body(&params.query, &options, &body)
                .into_iter()
                .map(|m| MatchSnippet {
                    section: m.section.to_string(),
                    snippet: if m.section == SearchSection::Title {
                        m.text.to_string()
                    } else {
                        let word = if case_sensitive {
                            m.word.to_string()
                        } else {
                            m.word.to_lowercase()
                        };
                        extract_snippet(&m.text, &word, case_sensitive)
                    },
                })
                .collect();

            if !snippets.is_empty() {
                results.push(SearchResult {
                    number: adr.number,
                    title: adr.title.clone(),
                    status: adr.status.as_str().to_string(),
                    date: Some(adr.date.to_string()),
                    tags: adr.tags.clone(),
                    matches: snippets,
                });
            }
        }

        let page = page(results, params.offset, params.limit);
        let results = SearchResults {
            total: page.total,
            next_offset: page.next_offset,
            results: page.items,
        };
        serde_json::to_string(&results).map_err(error_text)
    }

    pub(crate) fn get_repository_info_impl(&self) -> Result<String, String> {
        let repo = self.open_repo()?;
        let adrs = repo.list().map_err(error_text)?;
        let config = repo.config();

        #[derive(Serialize)]
        struct RepoInfo {
            mode: String,
            adr_count: usize,
            adr_directory: String,
            statuses: StatusCounts,
        }

        #[derive(Serialize)]
        struct StatusCounts {
            proposed: usize,
            accepted: usize,
            deprecated: usize,
            superseded: usize,
            rejected: usize,
            other: usize,
        }

        let mut counts = StatusCounts {
            proposed: 0,
            accepted: 0,
            deprecated: 0,
            superseded: 0,
            rejected: 0,
            other: 0,
        };

        for adr in &adrs {
            match adr.status.to_string().to_lowercase().as_str() {
                "proposed" => counts.proposed += 1,
                "accepted" => counts.accepted += 1,
                "deprecated" => counts.deprecated += 1,
                "superseded" => counts.superseded += 1,
                "rejected" => counts.rejected += 1,
                _ => counts.other += 1,
            }
        }

        let info = RepoInfo {
            mode: if config.is_next_gen() {
                "nextgen".to_string()
            } else {
                "compatible".to_string()
            },
            adr_count: adrs.len(),
            adr_directory: config.adr_dir.display().to_string(),
            statuses: counts,
        };

        serde_json::to_string(&info).map_err(error_text)
    }

    pub(crate) fn get_related_adrs_impl(&self, params: GetRelatedParams) -> Result<String, String> {
        let repo = self.open_repo()?;
        let adr = repo.get(params.number).map_err(error_text)?;
        let all_adrs = repo.list().map_err(error_text)?;

        #[derive(Serialize)]
        struct RelatedAdr {
            number: u32,
            title: String,
            link_type: String,
            direction: String,
        }

        #[derive(Serialize)]
        struct RelatedResponse {
            number: u32,
            title: String,
            related: Vec<RelatedAdr>,
        }

        let mut related = Vec::new();

        // Outgoing links from this ADR
        for link in &adr.links {
            if let Some(target) = all_adrs.iter().find(|a| a.number == link.target) {
                related.push(RelatedAdr {
                    number: target.number,
                    title: target.title.clone(),
                    link_type: link.kind.as_str().to_string(),
                    direction: "outgoing".to_string(),
                });
            }
        }

        // Incoming links to this ADR. A link recorded on both files (ADR 4
        // `Supersedes` 3, ADR 3 `Superseded by` 4) is one relationship, so an
        // incoming link whose reverse is already listed as outgoing is skipped.
        for other in &all_adrs {
            if other.number == params.number {
                continue;
            }
            for link in &other.links {
                let reverse = link.kind.reverse();
                let already_listed = adr
                    .links
                    .iter()
                    .any(|own| own.target == other.number && own.kind == reverse);
                if link.target == params.number && !already_listed {
                    related.push(RelatedAdr {
                        number: other.number,
                        title: other.title.clone(),
                        link_type: link.kind.as_str().to_string(),
                        direction: "incoming".to_string(),
                    });
                }
            }
        }

        let response = RelatedResponse {
            number: adr.number,
            title: adr.title,
            related,
        };

        serde_json::to_string(&response).map_err(error_text)
    }

    pub(crate) fn get_adr_sections_impl(
        &self,
        params: GetAdrSectionsParams,
    ) -> Result<String, String> {
        let repo = self.open_repo()?;
        let adr = repo.get(params.number).map_err(error_text)?;

        let sections = AdrSections {
            number: adr.number,
            title: adr.title.clone(),
            status: adr.status.as_str().to_string(),
            date: Some(adr.date.to_string()),
            tags: adr.tags.clone(),
            context: adr.context.clone(),
            decision: adr.decision.clone(),
            consequences: adr.consequences.clone(),
            links: adr
                .links
                .iter()
                .map(|l| LinkInfo {
                    kind: l.kind.as_str().to_string(),
                    target: l.target,
                    description: l.description.clone(),
                })
                .collect(),
        };

        serde_json::to_string(&sections).map_err(error_text)
    }

    pub(crate) fn compare_adrs_impl(&self, params: CompareAdrsParams) -> Result<String, String> {
        let repo = self.open_repo()?;
        let source_adr = repo.get(params.source).map_err(error_text)?;
        let target_adr = repo.get(params.target).map_err(error_text)?;

        let result = CompareResult {
            source: AdrBrief {
                number: source_adr.number,
                title: source_adr.title.clone(),
                status: source_adr.status.as_str().to_string(),
            },
            target: AdrBrief {
                number: target_adr.number,
                title: target_adr.title.clone(),
                status: target_adr.status.as_str().to_string(),
            },
            differences: Differences {
                title_changed: source_adr.title != target_adr.title,
                status_changed: source_adr.status.to_string() != target_adr.status.to_string(),
                context: SectionDiff {
                    changed: source_adr.context != target_adr.context,
                    source_empty: source_adr.context.trim().is_empty(),
                    target_empty: target_adr.context.trim().is_empty(),
                    source_length: source_adr.context.len(),
                    target_length: target_adr.context.len(),
                },
                decision: SectionDiff {
                    changed: source_adr.decision != target_adr.decision,
                    source_empty: source_adr.decision.trim().is_empty(),
                    target_empty: target_adr.decision.trim().is_empty(),
                    source_length: source_adr.decision.len(),
                    target_length: target_adr.decision.len(),
                },
                consequences: SectionDiff {
                    changed: source_adr.consequences != target_adr.consequences,
                    source_empty: source_adr.consequences.trim().is_empty(),
                    target_empty: target_adr.consequences.trim().is_empty(),
                    source_length: source_adr.consequences.len(),
                    target_length: target_adr.consequences.len(),
                },
            },
        };

        serde_json::to_string(&result).map_err(error_text)
    }

    pub(crate) fn export_adrs_impl(&self, params: ExportAdrsParams) -> Result<String, String> {
        let repo = self.open_repo()?;
        let mut export = export_repository(&repo).map_err(error_text)?;

        // Filter by numbers if provided
        if let Some(ref numbers) = params.numbers {
            export.adrs.retain(|adr| numbers.contains(&adr.number));
        }

        // Strip content fields if metadata_only
        if params.metadata_only.unwrap_or(false) {
            for adr in &mut export.adrs {
                adr.context = None;
                adr.decision = None;
                adr.consequences = None;
                adr.confirmation = None;
                adr.decision_drivers.clear();
                adr.considered_options.clear();
                adr.custom_sections.clear();
            }
        }

        serde_json::to_string(&export).map_err(error_text)
    }
}
