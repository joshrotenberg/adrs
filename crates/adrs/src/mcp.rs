//! MCP (Model Context Protocol) server for ADR integration.
//!
//! This module provides an MCP server that allows AI agents to interact with ADRs.
//! Enable with the `mcp` feature flag.

use crate::snippet::extract_snippet;
use adrs_core::{
    Adr, AdrLink, AdrStatus, Config, IssueSeverity, LinkKind, Repository, Template, TemplateFormat,
    TemplateVariant, check_all_filtered, export_repository,
};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use time::Date;
use tower_mcp::{CallToolResult, McpRouter, ToolAnnotations, ToolBuilder};

/// Shared state for ADR MCP tools.
#[derive(Debug, Clone)]
struct AdrState {
    root: PathBuf,
    /// Whether write tools, `init_repository` among them, are left out.
    read_only: bool,
}

impl AdrState {
    fn new(root: PathBuf, read_only: bool) -> Self {
        Self { root, read_only }
    }

    fn open_repo(&self) -> Result<Repository, String> {
        match Repository::open(&self.root) {
            Ok(repo) if !repo.adr_path().is_dir() => {
                let dir = repo.adr_path();
                Err(if dir.exists() {
                    format!(
                        "The configured ADR directory {} is not a directory. Fix the \
                         configuration that names it.",
                        dir.display()
                    )
                } else {
                    format!(
                        "The configured ADR directory {} does not exist. Create it, or fix \
                         the configuration that names it.",
                        dir.display()
                    )
                })
            }
            Ok(repo) => Ok(repo),
            Err(adrs_core::Error::AdrDirNotFound) => {
                // A config above the root is the repository this directory
                // belongs to, and init_repository would create a nested one.
                match adrs_core::discover(&self.root) {
                    Err(e) if !matches!(e, adrs_core::Error::AdrDirNotFound) => {
                        return Err(format!(
                            "The ADR configuration could not be loaded: {e}. Fix it rather \
                             than calling init_repository, which would create a separate \
                             repository."
                        ));
                    }
                    Ok(found) if found.root != self.root => {
                        return Err(format!(
                            "{} belongs to the ADR repository at {}, but this server is bound \
                             to {}. Restart the server at the repository root (adrs mcp serve \
                             -C <root>) rather than calling init_repository, which would \
                             create a separate repository.",
                            self.root.display(),
                            found.root.display(),
                            self.root.display()
                        ));
                    }
                    _ => {}
                }
                if self.read_only {
                    return Err(format!(
                        "No ADR repository in {}. This server is read-only, so it cannot \
                         create one.",
                        self.root.display()
                    ));
                }
                if self.root.exists() && !self.root.is_dir() {
                    return Err(format!(
                        "{} is not a directory. Start the server in the directory that \
                         holds, or should hold, the ADR repository.",
                        self.root.display()
                    ));
                }
                if !self.root.exists() {
                    return Err(format!(
                        "No ADR repository in {}: the directory does not exist. Ask the \
                         user whether to start recording decisions here; if they agree, \
                         create the directory and call init_repository.",
                        self.root.display()
                    ));
                }
                Err(format!(
                    "No ADR repository in {}. Ask the user whether to start recording \
                     decisions here; if they agree, call init_repository.",
                    self.root.display()
                ))
            }
            Err(e) => Err(e.to_string()),
        }
    }
}

/// Whether an ADR's decision is a settled record that should be superseded
/// rather than rewritten: accepted, superseded, deprecated or rejected.
/// Proposed ADRs and unknown custom statuses are still drafts.
fn decision_is_settled(status: &AdrStatus) -> bool {
    match status {
        AdrStatus::Accepted | AdrStatus::Superseded | AdrStatus::Deprecated => true,
        AdrStatus::Custom(s) => s.eq_ignore_ascii_case("rejected"),
        AdrStatus::Proposed => false,
    }
}

/// Refuse a status change that would edit an ADR whose number is shared.
///
/// Leaving `Superseded` removes the reverse link from each ADR this one is
/// superseded by, so each of those that exists must be unique too.
fn check_status_targets(
    repo: &Repository,
    adr: &adrs_core::Adr,
    status: &AdrStatus,
) -> Result<(), String> {
    if matches!(status, AdrStatus::Superseded) {
        return Ok(());
    }
    for link in &adr.links {
        // A missing target is fine: set_status skips it.
        if matches!(link.kind, LinkKind::SupersededBy) && number_is_shared(repo, link.target)? {
            get_unique(repo, link.target)?;
        }
    }
    Ok(())
}

/// The ADR with `number`, refusing a number that more than one file uses.
///
/// Edits by number would otherwise change whichever file is listed first.
fn get_unique(repo: &Repository, number: u32) -> Result<adrs_core::Adr, String> {
    let (mut matches, unparsed) = number_holders(repo, number)?;
    if matches.len() + unparsed.len() > 1 {
        let paths: Vec<String> = matches
            .iter()
            .filter_map(|adr| adr.path.as_ref())
            .chain(&unparsed)
            .map(|path| path.display().to_string())
            .collect();
        return Err(format!(
            "ADR number {number} is used by more than one file: {}. \
             Renumber or fix one of them (adrs renumber) before editing it.",
            paths.join(", ")
        ));
    }
    matches
        .pop()
        .ok_or_else(|| adrs_core::Error::AdrNotFound(number.to_string()).to_string())
}

/// The parsed ADRs numbered `number`, and the files named for it that do not
/// parse. A file that fails to parse is still a claim on the number.
fn number_holders(
    repo: &Repository,
    number: u32,
) -> Result<(Vec<adrs_core::Adr>, Vec<std::path::PathBuf>), String> {
    let (adrs, errors) = repo.list_with_errors().map_err(|e| e.to_string())?;
    let prefix = format!("{number:04}-");
    let matches = adrs
        .into_iter()
        .filter(|adr| adr.number == number)
        .collect();
    let unparsed = errors
        .into_iter()
        .map(|(path, _)| path)
        .filter(|path| {
            path.file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with(&prefix))
        })
        .collect();
    Ok((matches, unparsed))
}

/// Whether more than one file claims `number`.
fn number_is_shared(repo: &Repository, number: u32) -> Result<bool, String> {
    let (matches, unparsed) = number_holders(repo, number)?;
    Ok(matches.len() + unparsed.len() > 1)
}

/// The status a filter names, spelled as ADRs report it: `superceded` and
/// `Superseded` both become `superseded`. Other text is lowercased as given.
fn normalize_status_filter(status: &str) -> String {
    match parse_tool_status(status) {
        Ok(parsed) => parsed.to_string().to_lowercase(),
        Err(_) => status.to_lowercase(),
    }
}

/// Whether an ADR's status matches a status filter.
fn status_matches(adr: &adrs_core::Adr, filter: &str) -> bool {
    adr.status.to_string().to_lowercase() == normalize_status_filter(filter)
}

/// Check a status filter: a status tools accept, or one an ADR here uses.
fn check_status_filter(status: &str, adrs: &[adrs_core::Adr]) -> Result<(), String> {
    if parse_tool_status(status).is_ok() || adrs.iter().any(|adr| status_matches(adr, status)) {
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
fn parse_tool_status(input: &str) -> Result<AdrStatus, String> {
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
fn check_superseded_by(status: &AdrStatus, superseded_by: Option<u32>) -> Result<(), String> {
    if superseded_by.is_some() && !matches!(status, AdrStatus::Superseded) {
        return Err(format!(
            "superseded_by can only be used with status 'superseded', not '{status}'"
        ));
    }
    Ok(())
}

/// Refuse a title that is empty or spans more than one line.
fn check_title(title: &str) -> Result<(), String> {
    if title.trim().is_empty() {
        return Err("title must not be empty.".to_string());
    }
    if title.contains(['\n', '\r']) {
        return Err("title must be a single line.".to_string());
    }
    Ok(())
}

/// Headings of the sections that still hold `{...}` template placeholders.
///
/// Frontmatter, fenced code and HTML comments are skipped, and so is any
/// `{...}` that appears in `supplied`, the text the caller provided.
fn placeholder_sections(content: &str, supplied: &[&str]) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut heading: Option<String> = None;
    let mut in_frontmatter = content.starts_with("---");
    // The open fence's character and length, per CommonMark.
    let mut fence: Option<(char, usize)> = None;
    let mut in_comment = false;
    for (i, line) in content.lines().enumerate() {
        if in_frontmatter {
            if i > 0 && line.trim_end() == "---" {
                in_frontmatter = false;
            }
            continue;
        }
        if let Some((ch, len)) = fence {
            let trimmed = line.trim();
            if trimmed.len() >= len && trimmed.chars().all(|c| c == ch) {
                fence = None;
            }
            continue;
        }
        let text = strip_comments(line, &mut in_comment);
        let text = text.trim_start();
        if let Some(ch) = text.chars().next().filter(|c| *c == '`' || *c == '~') {
            let len = text.chars().take_while(|c| *c == ch).count();
            if len >= 3 {
                fence = Some((ch, len));
                continue;
            }
        }
        if let Some(title) = text
            .strip_prefix("## ")
            .or_else(|| text.strip_prefix("### "))
        {
            heading = Some(title.trim().to_string());
            if !title.contains('{') {
                continue;
            }
        }
        let text = strip_inline_code(text);
        let has_placeholder =
            placeholders_in(&text).any(|token| !supplied.iter().any(|value| value.contains(token)));
        if has_placeholder
            && let Some(name) = &heading
            && !found.contains(name)
        {
            found.push(name.clone());
        }
    }
    found
}

/// The text of `line` outside HTML comments; `in_comment` carries an open
/// comment from one line to the next.
fn strip_comments(line: &str, in_comment: &mut bool) -> String {
    let mut out = String::new();
    let mut rest = line;
    loop {
        if *in_comment {
            match rest.find("-->") {
                Some(end) => {
                    rest = &rest[end + 3..];
                    *in_comment = false;
                }
                None => return out,
            }
        } else {
            match rest.find("<!--") {
                Some(start) => {
                    out.push_str(&rest[..start]);
                    rest = &rest[start + 4..];
                    *in_comment = true;
                }
                None => {
                    out.push_str(rest);
                    return out;
                }
            }
        }
    }
}

/// `text` without its inline code spans, whose braces are literal.
fn strip_inline_code(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(open) = rest.find('`') {
        let ticks = rest[open..].chars().take_while(|c| *c == '`').count();
        let fence = &rest[open..open + ticks];
        out.push_str(&rest[..open]);
        let after = &rest[open + ticks..];
        match after.find(fence) {
            Some(close) => rest = &after[close + ticks..],
            None => {
                out.push_str(&rest[open..]);
                return out;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Each `{...}` span in `text`, braces included.
fn placeholders_in(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = text;
    std::iter::from_fn(move || {
        let open = rest.find('{')?;
        let close = rest[open..].find('}')? + open;
        let token = &rest[open..=close];
        rest = &rest[close + 1..];
        Some(token)
    })
}

/// The lowercased text `suggest_tags` reads: HTML comments and unfilled
/// `{...}` template placeholders are dropped, so boilerplate such as MADR's
/// Confirmation prompt doesn't suggest tags of its own.
fn tag_analysis_text(text: &str) -> String {
    let mut in_comment = false;
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let line = strip_comments(line, &mut in_comment);
        let mut rest = line.as_str();
        while let Some(open) = rest.find('{') {
            match rest[open..].find('}') {
                Some(close) => {
                    out.push_str(&rest[..open]);
                    out.push(' ');
                    rest = &rest[open + close + 1..];
                }
                None => break,
            }
        }
        out.push_str(rest);
        out.push('\n');
    }
    out.to_lowercase()
}

/// Whether `keyword` occurs in `text` as a whole word, or followed only by a
/// common inflection (`tests`, `deployment`, `cached`). `sql` does not match
/// inside `postgresql`, nor `rest` inside `restore`.
fn keyword_matches(text: &str, keyword: &str) -> bool {
    const SUFFIXES: &[&str] = &[
        "", "s", "es", "d", "ed", "ing", "er", "ers", "ion", "ions", "ment", "ments", "ful",
    ];
    text.match_indices(keyword).any(|(at, _)| {
        let starts_word = !text[..at]
            .chars()
            .next_back()
            .is_some_and(char::is_alphanumeric);
        let after = &text[at + keyword.len()..];
        let tail_len = after
            .find(|c: char| !c.is_alphanumeric())
            .unwrap_or(after.len());
        starts_word && SUFFIXES.contains(&&after[..tail_len])
    })
}

// Tool parameter types

/// The arguments of a tool that takes none: refuses any it is given.
///
/// Missing or `null` arguments are accepted as well as `{}`.
#[derive(Debug, schemars::JsonSchema)]
pub struct NoParams {}

impl<'de> Deserialize<'de> for NoParams {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let args = Option::<serde_json::Map<String, serde_json::Value>>::deserialize(deserializer)?;
        match args.as_ref().and_then(|map| map.keys().next()) {
            Some(key) => Err(serde::de::Error::custom(format!(
                "unknown field `{key}`, this tool takes no arguments"
            ))),
            None => Ok(NoParams {}),
        }
    }
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListAdrsParams {
    /// Filter by status (e.g., "proposed", "accepted", "deprecated", "superseded")
    #[schemars(description = "Filter ADRs by status (optional)")]
    pub status: Option<String>,

    /// Filter by tag (requires NextGen mode)
    #[schemars(description = "Filter ADRs by tag (optional)")]
    pub tag: Option<String>,

    /// Filter ADRs created on or after this date (YYYY-MM-DD, inclusive)
    #[schemars(
        description = "Filter ADRs created on or after this date in YYYY-MM-DD format (optional)"
    )]
    pub since: Option<String>,

    /// Filter ADRs created on or before this date (YYYY-MM-DD, inclusive)
    #[schemars(
        description = "Filter ADRs created on or before this date in YYYY-MM-DD format (optional)"
    )]
    pub until: Option<String>,

    /// Filter by decider name (case-insensitive substring match against decision_makers)
    #[schemars(
        description = "Filter ADRs by decider name -- case-insensitive substring match (optional)"
    )]
    pub decider: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GetAdrParams {
    /// ADR number to retrieve
    #[schemars(description = "The ADR number (e.g., 1, 2, 3)")]
    pub number: u32,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SearchAdrsParams {
    /// Search query
    #[schemars(description = "Text to search for in ADR titles and content")]
    pub query: String,

    /// Search titles only
    #[schemars(description = "If true, only search in ADR titles (optional)")]
    pub title_only: Option<bool>,

    /// Filter results by ADR status (optional)
    #[schemars(description = "Filter search results by status (optional)")]
    pub status: Option<String>,

    /// If true, perform a case-sensitive search (default: false)
    #[schemars(description = "If true, perform a case-sensitive search (default: false)")]
    pub case_sensitive: Option<bool>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportAdrsParams {
    /// If provided, only export ADRs with these numbers
    #[schemars(description = "List of ADR numbers to export (optional, exports all if omitted)")]
    pub numbers: Option<Vec<u32>>,

    /// If true, omit content fields (context, decision, consequences) from output
    #[schemars(description = "If true, export metadata only without content sections (optional)")]
    pub metadata_only: Option<bool>,
}

// Write operation parameter types

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateAdrParams {
    /// Title of the ADR
    #[schemars(description = "Title describing the architectural decision")]
    pub title: String,

    /// Context/background for the decision
    #[schemars(
        description = "Context explaining why this decision is needed (optional, can be filled in later)"
    )]
    pub context: Option<String>,

    /// The decision that was made
    #[schemars(description = "The actual decision statement (optional, can be filled in later)")]
    pub decision: Option<String>,

    /// Consequences of the decision
    #[schemars(
        description = "Expected consequences of this decision (optional, can be filled in later)"
    )]
    pub consequences: Option<String>,

    /// ADR number this supersedes (if any)
    #[schemars(description = "If this ADR supersedes another, provide its number (optional)")]
    pub supersedes: Option<u32>,

    /// Template format, falling back to config, then "nygard"
    #[schemars(
        description = "Template format: 'nygard' or 'madr' for MADR 4.0.0. Defaults to config, then 'nygard'. Overrides the configured custom template.",
        extend("enum" = ["nygard", "madr", null])
    )]
    pub format: Option<String>,

    /// Template variant, falling back to config, then "full"
    #[schemars(
        description = "Template variant: 'full', 'minimal', 'bare', or 'bare-minimal'. Defaults to config, then 'full'. Overrides the configured custom template.",
        extend("enum" = ["full", "minimal", "bare", "bare-minimal", null])
    )]
    pub variant: Option<String>,

    /// Custom template file within the repository, overriding format, variant, and config
    #[schemars(
        description = "Path to a custom Jinja2 template file within the repository root (absolute or relative, including symlink resolution). Overrides format, variant, and config. If omitted, uses templates.custom from config unless format or variant is explicitly set."
    )]
    pub template: Option<PathBuf>,

    /// Decision makers for MADR format
    #[schemars(
        description = "People who made the decision (optional, most useful with MADR format)"
    )]
    pub decision_makers: Option<Vec<String>>,

    /// Consulted people for MADR format
    #[schemars(
        description = "People consulted for input (optional, most useful with MADR format)"
    )]
    pub consulted: Option<Vec<String>>,

    /// Informed people for MADR format
    #[schemars(description = "People kept informed (optional, most useful with MADR format)")]
    pub informed: Option<Vec<String>>,

    /// Tags for categorization (applied in NextGen mode; warns in compatible mode)
    #[schemars(
        description = "Tags for categorization. Applied at creation in NextGen mode. In compatible mode, a warning is returned instead of an error."
    )]
    pub tags: Option<Vec<String>>,

    /// MADR decision drivers
    #[schemars(
        description = "MADR only: decision drivers (forces, concerns), one per entry. Fills '## Decision Drivers'."
    )]
    pub decision_drivers: Option<Vec<String>>,

    /// MADR considered options
    #[schemars(
        description = "MADR only: the options considered, in order. Fills '## Considered Options' with the titles, and '## Pros and Cons of the Options' with each option that has a description, pros, neutral or cons."
    )]
    pub considered_options: Option<Vec<ConsideredOptionParam>>,

    /// MADR confirmation
    #[schemars(
        description = "MADR only: how compliance with the decision will be confirmed. Fills '### Confirmation' under Decision Outcome."
    )]
    pub confirmation: Option<String>,

    /// MADR more information
    #[schemars(
        description = "MADR only: additional evidence, team agreement, or when to revisit. Fills '## More Information'."
    )]
    pub more_information: Option<String>,
}

/// One option in a MADR ADR's Considered Options.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConsideredOptionParam {
    /// Option title
    #[schemars(description = "Short title of the option")]
    pub title: String,

    /// Option description
    #[schemars(description = "Example, description, or pointer to more information (optional)")]
    pub description: Option<String>,

    /// Arguments for
    #[schemars(description = "Arguments for the option, each written as 'Good, because ...'")]
    pub pros: Option<Vec<String>>,

    /// Neutral arguments
    #[schemars(
        description = "Arguments that weigh neither way, each written as 'Neutral, because ...'"
    )]
    pub neutral: Option<Vec<String>>,

    /// Arguments against
    #[schemars(description = "Arguments against the option, each written as 'Bad, because ...'")]
    pub cons: Option<Vec<String>>,
}

/// MADR-only section text supplied to `create_adr` or `update_content`.
struct MadrSectionArgs {
    decision_drivers: Option<Vec<String>>,
    considered_options: Option<Vec<ConsideredOptionParam>>,
    confirmation: Option<String>,
    more_information: Option<String>,
}

impl MadrSectionArgs {
    fn is_empty(&self) -> bool {
        self.decision_drivers.is_none()
            && self.considered_options.is_none()
            && self.confirmation.is_none()
            && self.more_information.is_none()
    }

    /// Whether any section other than Considered Options' title list is set,
    /// which the minimal MADR variants have no heading for.
    fn needs_full_variant(&self) -> bool {
        self.decision_drivers.is_some()
            || self.confirmation.is_some()
            || self.more_information.is_some()
            || self
                .considered_options
                .iter()
                .flatten()
                .any(ConsideredOptionParam::has_details)
    }

    /// Render the sections into `patch`.
    fn apply(&self, patch: &mut adrs_core::BodySectionPatch) -> Result<(), String> {
        if let Some(drivers) = &self.decision_drivers {
            if drivers.is_empty() {
                return Err("decision_drivers must not be empty".to_string());
            }
            patch.decision_drivers = Some(bullets(drivers.iter().map(String::as_str)));
        }
        if let Some(options) = &self.considered_options {
            if options.is_empty() {
                return Err("considered_options must not be empty".to_string());
            }
            if let Some(option) = options.iter().find(|o| o.title.trim().is_empty()) {
                return Err(format!(
                    "considered_options entries need a title (got {:?})",
                    option.title
                ));
            }
            patch.considered_options = Some(bullets(options.iter().map(|o| o.title.trim())));
            let details: Vec<String> = options
                .iter()
                .filter(|o| o.has_details())
                .map(ConsideredOptionParam::render)
                .collect();
            if !details.is_empty() {
                patch.pros_and_cons = Some(details.join("\n\n"));
            }
        }
        if let Some(text) = &self.confirmation {
            patch.confirmation = Some(text.clone());
        }
        if let Some(text) = &self.more_information {
            patch.more_information = Some(text.clone());
        }
        Ok(())
    }

    /// The supplied text, for telling supplied braces from placeholders.
    fn supplied_text(&self) -> String {
        let mut text: Vec<&str> = Vec::new();
        text.extend(self.decision_drivers.iter().flatten().map(String::as_str));
        for option in self.considered_options.iter().flatten() {
            text.push(&option.title);
            text.extend(option.description.as_deref());
            for list in [&option.pros, &option.neutral, &option.cons] {
                text.extend(list.iter().flatten().map(String::as_str));
            }
        }
        text.extend(self.confirmation.as_deref());
        text.extend(self.more_information.as_deref());
        text.join("\n")
    }
}

impl ConsideredOptionParam {
    fn has_details(&self) -> bool {
        self.description.is_some()
            || [&self.pros, &self.neutral, &self.cons]
                .iter()
                .any(|list| list.as_ref().is_some_and(|l| !l.is_empty()))
    }

    /// The option's `### title` subsection of Pros and Cons of the Options.
    fn render(&self) -> String {
        let mut out = format!("### {}", self.title.trim());
        if let Some(description) = &self.description {
            out.push_str("\n\n");
            out.push_str(description.trim());
        }
        let mut arguments: Vec<String> = Vec::new();
        for (label, list) in [
            ("Good", &self.pros),
            ("Neutral", &self.neutral),
            ("Bad", &self.cons),
        ] {
            for argument in list.iter().flatten() {
                let argument = argument.trim();
                // Accept text that already starts with "Good, because".
                let prefix = format!("{label}, because ");
                if argument.to_lowercase().starts_with(&prefix.to_lowercase()) {
                    arguments.push(format!("* {argument}"));
                } else {
                    arguments.push(format!("* {prefix}{argument}"));
                }
            }
        }
        if !arguments.is_empty() {
            out.push_str("\n\n");
            out.push_str(&arguments.join("\n"));
        }
        out
    }
}

/// A Markdown bullet list, one item per entry.
fn bullets<'a>(items: impl Iterator<Item = &'a str>) -> String {
    items
        .map(|item| format!("* {}", item.trim()))
        .collect::<Vec<_>>()
        .join("\n")
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateStatusParams {
    /// ADR number to update
    #[schemars(description = "The ADR number to update")]
    pub number: u32,

    /// New status
    #[schemars(
        description = "New status: proposed, accepted, deprecated, superseded, or rejected",
        extend("enum" = ["proposed", "accepted", "deprecated", "superseded", "rejected"])
    )]
    pub status: String,

    /// For superseded status, the ADR that supersedes this one
    #[schemars(description = "If status is 'superseded', the ADR number that supersedes this one")]
    pub superseded_by: Option<u32>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LinkAdrsParams {
    /// Source ADR number
    #[schemars(description = "The ADR number that is the source of the link")]
    pub source: u32,

    /// Target ADR number
    #[schemars(description = "The ADR number that is the target of the link")]
    pub target: u32,

    /// Link type
    #[schemars(
        description = "Link type: supersedes, superseded-by, amends, amended-by, or relates-to",
        extend("enum" = ["supersedes", "superseded-by", "amends", "amended-by", "relates-to"])
    )]
    pub link_type: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateContentParams {
    /// ADR number to update
    #[schemars(description = "The ADR number to update")]
    pub number: u32,

    /// Context/background for the decision
    #[schemars(
        description = "New context section content (optional if decision or consequences is set; omit to keep existing)"
    )]
    pub context: Option<String>,

    /// The decision that was made
    #[schemars(
        description = "New decision section content (optional if context or consequences is set; omit to keep existing)"
    )]
    pub decision: Option<String>,

    /// Consequences of the decision
    #[schemars(
        description = "New consequences section content (optional if context or decision is set; omit to keep existing)"
    )]
    pub consequences: Option<String>,

    /// MADR decision drivers
    #[schemars(
        description = "MADR only: decision drivers (forces, concerns), one per entry. Fills '## Decision Drivers'."
    )]
    pub decision_drivers: Option<Vec<String>>,

    /// MADR considered options
    #[schemars(
        description = "MADR only: the options considered, in order. Fills '## Considered Options' with the titles, and '## Pros and Cons of the Options' with each option that has a description, pros, neutral or cons."
    )]
    pub considered_options: Option<Vec<ConsideredOptionParam>>,

    /// MADR confirmation
    #[schemars(
        description = "MADR only: how compliance with the decision will be confirmed. Fills '### Confirmation' under Decision Outcome."
    )]
    pub confirmation: Option<String>,

    /// MADR more information
    #[schemars(
        description = "MADR only: additional evidence, team agreement, or when to revisit. Fills '## More Information'."
    )]
    pub more_information: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateTagsParams {
    /// ADR number to update
    #[schemars(description = "The ADR number to update")]
    pub number: u32,

    /// Tags to add
    #[schemars(description = "Tags to add to the ADR (requires NextGen mode)")]
    pub tags: Vec<String>,

    /// Replace existing tags instead of appending
    #[schemars(description = "If true, replace all existing tags; if false, append to existing")]
    pub replace: Option<bool>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GetRelatedParams {
    /// ADR number
    #[schemars(description = "The ADR number to get related ADRs for")]
    pub number: u32,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ValidateAdrParams {
    /// ADR number to validate
    #[schemars(description = "The ADR number to validate")]
    pub number: u32,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GetAdrSectionsParams {
    /// ADR number to retrieve
    #[schemars(description = "The ADR number (e.g., 1, 2, 3)")]
    pub number: u32,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CompareAdrsParams {
    /// First ADR number (source)
    #[schemars(description = "The first ADR number to compare (source)")]
    pub source: u32,

    /// Second ADR number (target)
    #[schemars(description = "The second ADR number to compare (target)")]
    pub target: u32,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BulkUpdateStatusParams {
    /// ADR numbers to update
    #[schemars(description = "Array of ADR numbers to update")]
    pub numbers: Vec<u32>,

    /// New status for all ADRs
    #[schemars(
        description = "New status: proposed, accepted, deprecated, superseded, or rejected",
        extend("enum" = ["proposed", "accepted", "deprecated", "superseded", "rejected"])
    )]
    pub status: String,

    /// For superseded status, the ADR that supersedes these
    #[schemars(description = "If status is 'superseded', the ADR number that supersedes these")]
    pub superseded_by: Option<u32>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SuggestTagsParams {
    /// ADR number to analyze
    #[schemars(description = "The ADR number to analyze for tag suggestions")]
    pub number: u32,

    /// Maximum number of tags to suggest
    #[schemars(description = "Maximum number of tags to suggest (default: 5)")]
    pub max_tags: Option<usize>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InitRepositoryParams {
    /// Initialize in NextGen mode (adrs.toml config, YAML frontmatter) instead
    /// of compatible mode (.adr-dir config). Equivalent to `adrs --ng init`.
    #[serde(default)]
    #[schemars(
        description = "Initialize in NextGen mode (adrs.toml, YAML frontmatter) instead of compatible mode (.adr-dir). Defaults to false."
    )]
    pub nextgen: bool,

    /// ADR directory relative to the repository root. Defaults to "doc/adr".
    #[schemars(
        description = "ADR directory relative to the repository root (default: doc/adr). Must be a relative path that stays within the root."
    )]
    pub adr_dir: Option<String>,
}

// Response types

#[derive(Debug, Serialize, Deserialize)]
struct AdrSummary {
    number: u32,
    title: String,
    status: String,
    date: Option<String>,
    tags: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct AdrDetail {
    number: u32,
    title: String,
    status: String,
    date: Option<String>,
    tags: Vec<String>,
    content: String,
    links: Vec<LinkInfo>,
}

#[derive(Debug, Serialize, Deserialize)]
struct LinkInfo {
    kind: String,
    target: u32,
    description: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct ValidationResult {
    number: u32,
    title: String,
    valid: bool,
    issues: Vec<ValidationIssue>,
    sections: SectionStatus,
}

#[derive(Debug, Serialize, Deserialize)]
struct ValidationIssue {
    severity: String,
    message: String,
    section: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct SectionStatus {
    context: SectionInfo,
    decision: SectionInfo,
    consequences: SectionInfo,
}

#[derive(Debug, Serialize, Deserialize)]
struct SectionInfo {
    present: bool,
    empty: bool,
}

#[derive(Debug, Serialize, Deserialize)]
struct AdrSections {
    number: u32,
    title: String,
    status: String,
    date: Option<String>,
    tags: Vec<String>,
    context: String,
    decision: String,
    consequences: String,
    links: Vec<LinkInfo>,
}

#[derive(Debug, Serialize, Deserialize)]
struct CompareResult {
    source: AdrBrief,
    target: AdrBrief,
    differences: Differences,
}

#[derive(Debug, Serialize, Deserialize)]
struct AdrBrief {
    number: u32,
    title: String,
    status: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct Differences {
    title_changed: bool,
    status_changed: bool,
    context: SectionDiff,
    decision: SectionDiff,
    consequences: SectionDiff,
}

#[derive(Debug, Serialize, Deserialize)]
struct SectionDiff {
    changed: bool,
    source_empty: bool,
    target_empty: bool,
    source_length: usize,
    target_length: usize,
}

#[derive(Debug, Serialize, Deserialize)]
struct BulkUpdateResult {
    updated: Vec<UpdatedAdr>,
    failed: Vec<FailedAdr>,
    summary: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct UpdatedAdr {
    number: u32,
    old_status: String,
    new_status: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct FailedAdr {
    number: u32,
    error: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct SuggestTagsResult {
    number: u32,
    title: String,
    existing_tags: Vec<String>,
    suggested_tags: Vec<SuggestedTag>,
}

#[derive(Debug, Serialize, Deserialize)]
struct SuggestedTag {
    tag: String,
    confidence: f32,
    reason: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct SearchResult {
    number: u32,
    title: String,
    status: String,
    date: Option<String>,
    tags: Vec<String>,
    matches: Vec<MatchSnippet>,
}

#[derive(Debug, Serialize, Deserialize)]
struct MatchSnippet {
    section: String,
    snippet: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct DoctorResult {
    healthy: bool,
    error_count: usize,
    warning_count: usize,
    info_count: usize,
    issues: Vec<DoctorIssue>,
    /// Non-fatal config diagnostics (same strings CLI `adrs doctor` prints as
    /// `warning:` on stderr), e.g. dual `adrs.toml` / `.adrs.toml`.
    config_warnings: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct DoctorIssue {
    severity: String,
    rule_id: String,
    rule_name: String,
    message: String,
    path: Option<String>,
    line: Option<usize>,
    adr_number: Option<u32>,
}

/// Workflow guidance returned in the initialize result.
///
/// Clients already list every tool with its description, so this says how
/// the tools fit together rather than repeating them (#440).
const INSTRUCTIONS: &str = "\
adrs manages Architecture Decision Records (ADRs): short, numbered documents in the repository that each record one significant decision, its context and its consequences.

Workflow:
1. Call get_repository_info first. If it reports no repository, ask the user before calling init_repository; do not initialize one on your own.
2. Before proposing or making an architectural change, look for an existing decision: search_adrs with two or three keywords, or list_adrs with status 'accepted', then read matches with get_adr. Follow superseded-by links to the current decision.
3. If a change contradicts an accepted ADR, tell the user which ADR rather than working around it.
4. Record a decision only after agreeing it with the user. create_adr follows the repository's configured format and default status; leave acceptance to a human unless the user says otherwise.
5. Accepted ADRs are not rewritten. To change a decision, create a new ADR with supersedes set to the old number. Use update_content only for typos and missing facts.
6. Use link_adrs for amends and relates-to relationships; the reverse link is written for you.
7. Tags (update_tags, suggest_tags) need NextGen mode. run_doctor checks the whole repository; validate_adr checks one ADR.
";

/// Appended to [`INSTRUCTIONS`] when the server runs with `--read-only`.
const READ_ONLY_NOTE: &str = "This server is read-only: the write tools are not registered. Suggest the change to the user, or the adrs CLI command for it, instead.";

/// Behaviour hints for a write tool, published as MCP tool annotations.
struct WriteHints {
    /// May overwrite or remove existing content (status, sections, tags).
    destructive: bool,
    /// Repeating the call with the same arguments changes nothing further.
    idempotent: bool,
}

/// MCP annotations for a tool: read-only when `hints` is `None`.
///
/// Every tool works only on the local repository, so none is open-world.
fn tool_annotations(title: &str, hints: Option<WriteHints>) -> ToolAnnotations {
    let (read_only, destructive, idempotent) = match hints {
        None => (true, false, true),
        Some(h) => (false, h.destructive, h.idempotent),
    };
    ToolAnnotations {
        title: Some(title.to_string()),
        read_only_hint: Some(read_only),
        destructive_hint: Some(destructive),
        idempotent_hint: Some(idempotent),
        open_world_hint: Some(false),
    }
}

// Macro to reduce boilerplate for tool registration.
macro_rules! adr_tool {
    // Read-only tool with params.
    (ro, $read_only:expr, $state:expr, $name:expr, $title:expr, $desc:expr, $param:ty, $method:ident) => {{
        let _ = $read_only;
        Some(
            ToolBuilder::new($name)
                .title($title)
                .description($desc)
                .annotations(tool_annotations($title, None))
                .handler({
                    let state = $state.clone();
                    move |params: $param| {
                        let state = state.clone();
                        async move {
                            match state.$method(params) {
                                Ok(json) => Ok(CallToolResult::text(json)),
                                Err(e) => Ok(CallToolResult::error(format!("Error: {e}"))),
                            }
                        }
                    }
                })
                .build(),
        )
    }};
    // Write tool with params.
    (rw, $read_only:expr, $state:expr, $name:expr, $title:expr, $hints:expr, $desc:expr, $param:ty, $method:ident) => {{
        if $read_only {
            None
        } else {
            Some(
                ToolBuilder::new($name)
                    .title($title)
                    .description($desc)
                    .annotations(tool_annotations($title, Some($hints)))
                    .handler({
                        let state = $state.clone();
                        move |params: $param| {
                            let state = state.clone();
                            async move {
                                match state.$method(params) {
                                    Ok(json) => Ok(CallToolResult::text(json)),
                                    Err(e) => Ok(CallToolResult::error(format!("Error: {e}"))),
                                }
                            }
                        }
                    })
                    .build(),
            )
        }
    }};
    // Read-only tool without params.
    (ro, $read_only:expr, $state:expr, $name:expr, $title:expr, $desc:expr, $method:ident) => {{
        let _ = $read_only;
        Some(
            ToolBuilder::new($name)
                .title($title)
                .description($desc)
                .annotations(tool_annotations($title, None))
                .handler({
                    let state = $state.clone();
                    move |_: NoParams| {
                        let state = state.clone();
                        async move {
                            match state.$method() {
                                Ok(json) => Ok(CallToolResult::text(json)),
                                Err(e) => Ok(CallToolResult::error(format!("Error: {e}"))),
                            }
                        }
                    }
                })
                .build(),
        )
    }};
}

/// Build the MCP router with all ADR tools registered.
///
/// Only the tests construct a router directly; the servers go through
/// [`build_router_with_access`] so they can honor `--read-only`.
#[cfg(test)]
fn build_router(root: PathBuf) -> McpRouter {
    build_router_with_access(root, false)
}

/// Build the MCP router, omitting every write tool when `read_only` is set.
///
/// The `ro`/`rw` token that builds each tool is also what decides whether it
/// is registered, so the classification cannot drift from a second list: a
/// write tool simply yields `None` here and never reaches the router. An
/// omitted tool does not exist for the session, so calling it returns the
/// usual "method not found" rather than a refusal from a registered tool.
fn build_router_with_access(root: PathBuf, read_only: bool) -> McpRouter {
    let state = Arc::new(AdrState::new(root, read_only));

    // Read-only tools
    let list_adrs = adr_tool!(
        ro,
        read_only,
        state,
        "list_adrs",
        "List ADRs",
        "List all Architecture Decision Records. Returns summary information for each ADR including number, title, status, and date. Optionally filter by status or tag.",
        ListAdrsParams,
        list_adrs_impl
    );

    let get_adr = adr_tool!(
        ro,
        read_only,
        state,
        "get_adr",
        "Get ADR",
        "Get the full content of an Architecture Decision Record by its number. Returns the complete ADR including title, status, content, and links.",
        GetAdrParams,
        get_adr_impl
    );

    let search_adrs = adr_tool!(
        ro,
        read_only,
        state,
        "search_adrs",
        "Search ADRs",
        "Search Architecture Decision Records for matching text. Searches both titles and content by default. Use title_only=true to search only titles.",
        SearchAdrsParams,
        search_adrs_impl
    );

    let get_repository_info = adr_tool!(
        ro,
        read_only,
        state,
        "get_repository_info",
        "Get repository info",
        "Get information about the ADR repository: mode (compatible/nextgen), ADR count, ADR directory, and ADR counts by status. Fails with an error if there is no ADR repository.",
        get_repository_info_impl
    );

    let get_related_adrs = adr_tool!(
        ro,
        read_only,
        state,
        "get_related_adrs",
        "Get related ADRs",
        "Get all ADRs that are linked to or from a specific ADR. Returns both incoming and outgoing links with their types. A relationship recorded on both ADRs (such as supersedes / superseded-by) is listed once, as this ADR's outgoing link.",
        GetRelatedParams,
        get_related_adrs_impl
    );

    let validate_adr = adr_tool!(
        ro,
        read_only,
        state,
        "validate_adr",
        "Validate ADR",
        "Validate a single ADR's structure and content. Checks for required sections (Context, Decision, Consequences), validates status, and reports any issues. Returns validation results with severity levels (error/warning).",
        ValidateAdrParams,
        validate_adr_impl
    );

    let get_adr_sections = adr_tool!(
        ro,
        read_only,
        state,
        "get_adr_sections",
        "Get ADR sections",
        "Get an ADR with its content parsed into separate sections (context, decision, consequences). Returns structured data instead of raw markdown, making it easier to analyze specific sections independently.",
        GetAdrSectionsParams,
        get_adr_sections_impl
    );

    let compare_adrs = adr_tool!(
        ro,
        read_only,
        state,
        "compare_adrs",
        "Compare ADRs",
        "Compare two ADRs and show the differences between them. Useful for understanding how decisions evolved, especially when one ADR supersedes another. Returns structural comparison of title, status, and content sections.",
        CompareAdrsParams,
        compare_adrs_impl
    );

    let suggest_tags = adr_tool!(
        ro,
        read_only,
        state,
        "suggest_tags",
        "Suggest tags",
        "Analyze an ADR's content and suggest relevant tags based on keywords and common architectural categories. Returns suggested tags with confidence scores and reasons. Requires NextGen mode for tags to be applied.",
        SuggestTagsParams,
        suggest_tags_impl
    );

    let run_doctor = adr_tool!(
        ro,
        read_only,
        state,
        "run_doctor",
        "Run repository health checks",
        "Run health checks on the ADR repository. Returns broken links, parse errors, duplicate numbers, and other issues, plus config warnings (the same non-fatal diagnostics CLI doctor prints on stderr, such as both adrs.toml and .adrs.toml being present). Read-only; does not modify any files.",
        run_doctor_impl
    );

    let export_adrs = adr_tool!(
        ro,
        read_only,
        state,
        "export_adrs",
        "Export ADRs as JSON-ADR",
        "Export ADRs to JSON-ADR format (machine-readable interchange format). Optionally filter to specific ADR numbers and/or export metadata only without content sections.",
        ExportAdrsParams,
        export_adrs_impl
    );

    // Write tools
    let init_repository = adr_tool!(
        rw,
        read_only,
        state,
        "init_repository",
        "Initialize ADR repository",
        WriteHints {
            destructive: false,
            idempotent: true
        },
        "Initialize an ADR repository at the directory the server is bound to (its current working directory or -C path). Use this when repository tools report the repository is not initialized and the user has agreed to start recording decisions here; do not initialize a repository on your own. Set nextgen=true for NextGen mode (adrs.toml, YAML frontmatter); omit or false for compatible mode (.adr-dir). Optionally set adr_dir (relative to the root, default doc/adr). Operates only on the bound root, does not create parent directories, and is idempotent like CLI `adrs init`: an existing matching config (adrs.toml, .adrs.toml, or .adr-dir) is left in place. On an already initialized repository, a different adr_dir is refused and a different mode is ignored with a warning. Returns the mode, config path, ADR directory, initial ADR path, and warnings.",
        InitRepositoryParams,
        init_repository_impl
    );

    let create_adr = adr_tool!(
        rw,
        read_only,
        state,
        "create_adr",
        "Create ADR",
        WriteHints {
            destructive: false,
            idempotent: false
        },
        "Create a new Architecture Decision Record. The ADR will use the repository's configured default status (proposed if not configured) and requires human review before acceptance. Returns the created ADR details including its number and file path. With format 'madr', decision_drivers, considered_options (with pros and cons), confirmation and more_information fill the MADR sections, so the ADR can be created with no template placeholder text left.",
        CreateAdrParams,
        create_adr_impl
    );

    let update_status = adr_tool!(
        rw,
        read_only,
        state,
        "update_status",
        "Update ADR status",
        WriteHints {
            destructive: true,
            idempotent: true
        },
        "Update the status of an existing ADR. Valid statuses: proposed, accepted, deprecated, superseded, rejected. For 'superseded', provide the superseded_by number; both ADRs are linked. superseded_by is refused with any other status. Moving an ADR out of 'superseded' removes its superseded-by link. Note: Status changes should be reviewed by humans.",
        UpdateStatusParams,
        update_status_impl
    );

    let link_adrs = adr_tool!(
        rw,
        read_only,
        state,
        "link_adrs",
        "Link ADRs",
        WriteHints {
            destructive: false,
            idempotent: true
        },
        "Create a bidirectional link between two ADRs. Link types: supersedes, superseded-by, amends, amended-by, relates-to. The reverse link is automatically created on the target ADR. Repeating a link that already exists changes nothing; an ADR cannot be linked to itself.",
        LinkAdrsParams,
        link_adrs_impl
    );

    let update_content = adr_tool!(
        rw,
        read_only,
        state,
        "update_content",
        "Update ADR content",
        WriteHints {
            destructive: true,
            idempotent: true
        },
        "Update the content sections of an existing ADR: context, decision and consequences, and for MADR ADRs decision_drivers, considered_options, confirmation and more_information. At least one must be provided; omitted sections are preserved. Changes should be reviewed by humans. Use it to fix typos or add missing facts; to change the decision of an accepted ADR, create a new ADR that supersedes it instead. Returns warnings when decision is set on an ADR that is no longer proposed.",
        UpdateContentParams,
        update_content_impl
    );

    let update_tags = adr_tool!(
        rw,
        read_only,
        state,
        "update_tags",
        "Update ADR tags",
        WriteHints {
            destructive: true,
            idempotent: true
        },
        "Add or replace tags on an ADR. Requires NextGen mode (YAML frontmatter). Use replace=true to replace all tags, or false/omit to append. Tags that differ only by case are merged, keeping the first spelling.",
        UpdateTagsParams,
        update_tags_impl
    );

    let bulk_update_status = adr_tool!(
        rw,
        read_only,
        state,
        "bulk_update_status",
        "Update status of several ADRs",
        WriteHints {
            destructive: true,
            idempotent: true
        },
        "Update the status of multiple ADRs in a single operation. Useful for batch accepting related ADRs or deprecating multiple outdated decisions. Returns detailed results for each ADR including any failures.",
        BulkUpdateStatusParams,
        bulk_update_status_impl
    );

    let mut router = McpRouter::new()
        .server_info("adrs", env!("CARGO_PKG_VERSION"))
        .instructions(if read_only {
            format!("{INSTRUCTIONS}\n{READ_ONLY_NOTE}")
        } else {
            INSTRUCTIONS.to_string()
        });

    for tool in [
        // Read tools
        list_adrs,
        get_adr,
        search_adrs,
        get_repository_info,
        get_related_adrs,
        validate_adr,
        get_adr_sections,
        compare_adrs,
        suggest_tags,
        run_doctor,
        export_adrs,
        // Write tools, absent in read-only mode
        init_repository,
        create_adr,
        update_status,
        link_adrs,
        update_content,
        update_tags,
        bulk_update_status,
    ]
    .into_iter()
    .flatten()
    {
        router = router.tool(tool);
    }

    router
}

/// Check if a section's text contains the (already-normalized) query.
fn search_section_matches(text: &str, query_normalized: &str, case_sensitive: bool) -> bool {
    if case_sensitive {
        text.contains(query_normalized)
    } else {
        text.to_lowercase().contains(query_normalized)
    }
}

// Business logic implementations.

impl AdrState {
    fn list_adrs_impl(&self, params: ListAdrsParams) -> Result<String, String> {
        let repo = self.open_repo()?;
        let adrs = repo.list().map_err(|e| e.to_string())?;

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

        let summaries: Vec<AdrSummary> = adrs
            .iter()
            .filter(|adr| {
                // Status filter (case-insensitive)
                if let Some(ref status) = params.status
                    && !status_matches(adr, status)
                {
                    return false;
                }

                // Tag filter (case-insensitive)
                if let Some(ref tag) = params.tag {
                    let tag_lower = tag.to_lowercase();
                    if !adr.tags.iter().any(|t| t.to_lowercase() == tag_lower) {
                        return false;
                    }
                }

                // Since date filter (inclusive)
                if let Some(since) = since_date
                    && adr.date < since
                {
                    return false;
                }

                // Until date filter (inclusive)
                if let Some(until) = until_date
                    && adr.date > until
                {
                    return false;
                }

                // Decider filter (case-insensitive substring match)
                if let Some(ref decider) = params.decider {
                    let decider_lower = decider.to_lowercase();
                    if !adr
                        .decision_makers
                        .iter()
                        .any(|dm| dm.to_lowercase().contains(&decider_lower))
                    {
                        return false;
                    }
                }

                true
            })
            .map(|adr| AdrSummary {
                number: adr.number,
                title: adr.title.clone(),
                status: adr.status.to_string(),
                date: Some(adr.date.to_string()),
                tags: adr.tags.clone(),
            })
            .collect();

        serde_json::to_string_pretty(&summaries).map_err(|e| e.to_string())
    }

    fn get_adr_impl(&self, params: GetAdrParams) -> Result<String, String> {
        let repo = self.open_repo()?;
        let adr = repo.get(params.number).map_err(|e| e.to_string())?;

        let content = repo.read_content(&adr).map_err(|e| e.to_string())?;

        let detail = AdrDetail {
            number: adr.number,
            title: adr.title.clone(),
            status: adr.status.to_string(),
            date: Some(adr.date.to_string()),
            tags: adr.tags.clone(),
            content,
            links: adr
                .links
                .iter()
                .map(|l| LinkInfo {
                    kind: l.kind.to_string(),
                    target: l.target,
                    description: l.description.clone(),
                })
                .collect(),
        };

        serde_json::to_string_pretty(&detail).map_err(|e| e.to_string())
    }

    fn search_adrs_impl(&self, params: SearchAdrsParams) -> Result<String, String> {
        let repo = self.open_repo()?;
        let adrs = repo.list().map_err(|e| e.to_string())?;

        let case_sensitive = params.case_sensitive.unwrap_or(false);
        let title_only = params.title_only.unwrap_or(false);

        // Normalize the query based on case sensitivity
        let query_normalized = if case_sensitive {
            params.query.clone()
        } else {
            params.query.to_lowercase()
        };

        if let Some(ref status) = params.status {
            check_status_filter(status, &adrs)?;
        }

        let mut results: Vec<SearchResult> = Vec::new();

        for adr in &adrs {
            // Apply status filter (case-insensitive)
            if let Some(ref status) = params.status
                && !status_matches(adr, status)
            {
                continue;
            }

            let mut snippets: Vec<MatchSnippet> = Vec::new();

            // Check title
            let title_text = if case_sensitive {
                adr.title.clone()
            } else {
                adr.title.to_lowercase()
            };
            if title_text.contains(&query_normalized) {
                snippets.push(MatchSnippet {
                    section: "Title".to_string(),
                    snippet: adr.title.clone(),
                });
            }

            if !title_only {
                // Check context
                if search_section_matches(&adr.context, &query_normalized, case_sensitive) {
                    snippets.push(MatchSnippet {
                        section: "Context".to_string(),
                        snippet: extract_snippet(&adr.context, &query_normalized, case_sensitive),
                    });
                }

                // Check decision
                if search_section_matches(&adr.decision, &query_normalized, case_sensitive) {
                    snippets.push(MatchSnippet {
                        section: "Decision".to_string(),
                        snippet: extract_snippet(&adr.decision, &query_normalized, case_sensitive),
                    });
                }

                // Check consequences
                if search_section_matches(&adr.consequences, &query_normalized, case_sensitive) {
                    snippets.push(MatchSnippet {
                        section: "Consequences".to_string(),
                        snippet: extract_snippet(
                            &adr.consequences,
                            &query_normalized,
                            case_sensitive,
                        ),
                    });
                }
            }

            if !snippets.is_empty() {
                results.push(SearchResult {
                    number: adr.number,
                    title: adr.title.clone(),
                    status: adr.status.to_string(),
                    date: Some(adr.date.to_string()),
                    tags: adr.tags.clone(),
                    matches: snippets,
                });
            }
        }

        serde_json::to_string_pretty(&results).map_err(|e| e.to_string())
    }

    fn init_repository_impl(&self, params: InitRepositoryParams) -> Result<String, String> {
        let root = self.root.as_path();

        // Never create arbitrary parent directories: the bound root must already
        // exist as a directory.
        if !root.exists() {
            return Err(format!(
                "Repository root does not exist: {}. Create the directory before initializing.",
                root.display()
            ));
        }
        if !root.is_dir() {
            return Err(format!(
                "Repository root is not a directory: {}",
                root.display()
            ));
        }

        // Validate the ADR directory: it must stay within the bound root.
        let adr_dir = match params.adr_dir.as_deref() {
            Some(dir) if dir.trim().is_empty() => {
                return Err("adr_dir must not be empty.".to_string());
            }
            Some(dir) => {
                let path = PathBuf::from(dir);
                // Reject absolute paths on any platform. `Path::is_absolute` is
                // platform-specific (on Windows a POSIX-style "/etc" is not
                // absolute without a drive prefix), so also reject a leading
                // path separator regardless of the host OS.
                let starts_with_separator = dir.starts_with('/') || dir.starts_with('\\');
                if path.is_absolute() || starts_with_separator {
                    return Err(format!(
                        "adr_dir must be a relative path within the repository root, got absolute path: {dir}"
                    ));
                }
                if path
                    .components()
                    .any(|c| matches!(c, std::path::Component::ParentDir))
                {
                    return Err(format!(
                        "adr_dir must not escape the repository root: {dir}"
                    ));
                }
                Some(path)
            }
            // Resolve an omitted `adr_dir` from the config already at the root,
            // the way the CLI's `resolve_init_target` does. Without this the
            // value falls through as `None`, `Repository::init` substitutes the
            // `doc/adr` default, that fails its reuse check against a repository
            // configured elsewhere, and init takes the branch that deletes the
            // existing config and writes a fresh one pointing at `doc/adr` --
            // orphaning the ADRs and discarding every setting the file carried.
            //
            // `Config::load` reads only the bound root (no upward walk), so a
            // config in a parent directory cannot pull initialization outside it.
            // An unreadable or absent config still yields `None`, which is the
            // correct "fresh repository" behavior.
            None => Config::load(root).ok().map(|config| config.adr_dir),
        };

        // Refuse to re-point a repository that is already initialized. Passing
        // a different `adr_dir` would otherwise replace the config, leaving
        // the existing ADRs behind in a directory nothing refers to.
        let existing = Config::load(root).ok();
        if let (Some(existing), Some(requested)) = (&existing, &adr_dir) {
            let normalize = |path: &Path| -> PathBuf {
                path.components()
                    .filter(|c| !matches!(c, std::path::Component::CurDir))
                    .collect()
            };
            if normalize(&existing.adr_dir) != normalize(requested) {
                return Err(format!(
                    "Repository is already initialized with ADR directory '{}'; refusing to \
                     re-point it to '{}'. Omit adr_dir to keep the existing directory.",
                    existing.adr_dir.display(),
                    requested.display()
                ));
            }
        }

        let repo = Repository::init(root, adr_dir, params.nextgen).map_err(|e| e.to_string())?;
        let config = repo.config();

        let mut warnings = Vec::new();
        // `nextgen` defaults to false, so only an explicit request for NextGen
        // can be told apart from "not specified".
        if existing.is_some() && params.nextgen && !config.is_next_gen() {
            warnings.push(
                "Repository is already initialized in compatible mode; the existing \
                 configuration was kept and nextgen=true was ignored."
                    .to_string(),
            );
        }

        // Report the file that is actually present after init (reuse may leave
        // `.adrs.toml` or `.adr-dir` even when `nextgen` was set).
        let config_path = [
            adrs_core::CONFIG_FILE,
            adrs_core::HIDDEN_CONFIG_FILE,
            adrs_core::LEGACY_CONFIG_FILE,
        ]
        .into_iter()
        .map(|name| root.join(name))
        .find(|path| path.is_file())
        .unwrap_or_else(|| root.join(adrs_core::LEGACY_CONFIG_FILE));

        // The initial ADR (lowest number) present after initialization, if any.
        let adr_path = repo.adr_path();
        let initial_adr_path = repo
            .list()
            .ok()
            .and_then(|adrs| adrs.into_iter().min_by_key(|a| a.number))
            .map(|adr| adr_path.join(adr.filename()).display().to_string());

        #[derive(Serialize)]
        struct InitResult {
            mode: String,
            root: String,
            config_path: String,
            adr_directory: String,
            adr_directory_path: String,
            initial_adr_path: Option<String>,
            warnings: Vec<String>,
        }

        let result = InitResult {
            mode: if config.is_next_gen() {
                "nextgen".to_string()
            } else {
                "compatible".to_string()
            },
            root: root.display().to_string(),
            config_path: config_path.display().to_string(),
            adr_directory: config.adr_dir.display().to_string(),
            adr_directory_path: adr_path.display().to_string(),
            initial_adr_path,
            warnings,
        };

        serde_json::to_string_pretty(&result).map_err(|e| e.to_string())
    }

    fn create_adr_impl(&self, params: CreateAdrParams) -> Result<String, String> {
        check_title(&params.title)?;
        let mut sections = adrs_core::BodySectionPatch::default();
        sections.context = params.context.clone();
        sections.decision = params.decision.clone();
        sections.consequences = params.consequences.clone();
        let madr = MadrSectionArgs {
            decision_drivers: params.decision_drivers,
            considered_options: params.considered_options,
            confirmation: params.confirmation,
            more_information: params.more_information,
        };
        madr.apply(&mut sections)?;
        sections.validate()?;

        let repo = self.open_repo()?;
        if let Some(supersedes) = params.supersedes {
            get_unique(&repo, supersedes)?;
        }
        let templates = &repo.config().templates;

        // Resolve format/variant from tool parameters, then config, then defaults.
        let template_format = match params.format.as_ref().or(templates.format.as_ref()) {
            Some(f) => f.parse::<TemplateFormat>().map_err(|_| {
                format!(
                    "Invalid format '{}'{}. Use 'nygard' or 'madr'.",
                    f,
                    if params.format.is_none() {
                        " in config"
                    } else {
                        ""
                    }
                )
            })?,
            None => TemplateFormat::default(),
        };

        let template_variant = match params.variant.as_ref().or(templates.variant.as_ref()) {
            Some(v) => v.parse::<TemplateVariant>().map_err(|_| {
                format!(
                    "Invalid variant '{}'{}. Use 'full', 'minimal', 'bare', or 'bare-minimal'.",
                    v,
                    if params.variant.is_none() {
                        " in config"
                    } else {
                        ""
                    }
                )
            })?,
            None => TemplateVariant::default(),
        };

        if !madr.is_empty() {
            let custom = params.template.is_some()
                || (params.format.is_none()
                    && params.variant.is_none()
                    && repo.config().templates.custom.is_some());
            if custom || template_format != TemplateFormat::Madr {
                return Err(
                    "decision_drivers, considered_options, confirmation and more_information \
                     apply only to the built-in MADR template; set format: \"madr\" (and no \
                     custom template)."
                        .to_string(),
                );
            }
            if madr.needs_full_variant()
                && matches!(
                    template_variant,
                    TemplateVariant::Minimal | TemplateVariant::BareMinimal
                )
            {
                return Err(format!(
                    "The '{template_variant}' MADR variant has only Context, Considered \
                     Options, Decision Outcome and Consequences. Use variant 'full' or \
                     'bare' for decision_drivers, confirmation, more_information, or option \
                     descriptions, pros and cons."
                ));
            }
        }

        let mut repo = repo
            .with_template_format(template_format)
            .with_template_variant(template_variant);

        // Match CLI precedence: explicit template, then config custom unless
        // format/variant was explicitly selected, then the built-in template.
        let custom_path = params.template.as_ref().or_else(|| {
            if params.format.is_none() && params.variant.is_none() {
                repo.config().templates.custom.as_ref()
            } else {
                None
            }
        });
        let custom_template = custom_path.is_some();
        let mut custom_template_source: Option<Template> = None;
        if let Some(custom_path) = custom_path {
            let mut full_path = repo.root().join(custom_path);
            if params.template.is_some() {
                full_path = full_path.canonicalize().map_err(|e| {
                    format!(
                        "Failed to resolve custom template {}: {}",
                        full_path.display(),
                        e
                    )
                })?;
                let root = repo.root().canonicalize().map_err(|e| e.to_string())?;
                if !full_path.starts_with(&root) {
                    return Err("Custom template must be within the repository root".to_string());
                }
            }
            let template = Template::from_file(&full_path).map_err(|e| {
                format!(
                    "Failed to load custom template from {}: {}",
                    full_path.display(),
                    e
                )
            })?;
            custom_template_source = Some(template.clone());
            repo = repo.with_custom_template(template);
        }

        let mut warnings: Vec<String> = Vec::new();

        // Custom templates receive a prepared ADR so localized headings never need
        // an English section patch. Validate the superseded ADR before writing.
        let mut superseded_adr = if custom_template {
            params
                .supersedes
                .map(|n| repo.get(n))
                .transpose()
                .map_err(|e| e.to_string())?
        } else {
            None
        };
        let (mut adr, path) = if custom_template {
            let mut adr = Adr::new(
                repo.next_number().map_err(|e| e.to_string())?,
                &params.title,
            );
            if let Some(status) = repo.config().default_status.as_deref() {
                adr.status = status.parse::<AdrStatus>().unwrap();
            }
            if let Some(supersedes) = params.supersedes {
                adr.add_link(AdrLink::new(supersedes, LinkKind::Supersedes));
            }
            (adr, None)
        } else {
            let (adr, path) = if let Some(supersedes) = params.supersedes {
                repo.supersede(&params.title, supersedes)
            } else {
                repo.new_adr(&params.title)
            }
            .map_err(|e| e.to_string())?;
            (adr, Some(path))
        };

        // Update content sections if provided.
        let mut content_updated = false;
        let mut body = adrs_core::BodySectionPatch::default();
        if let Some(context) = params.context {
            adr.context = context.clone();
            body.context = Some(context);
            content_updated = true;
        }
        if let Some(decision) = params.decision {
            adr.decision = decision.clone();
            body.decision = Some(decision);
            content_updated = true;
        }
        if let Some(consequences) = params.consequences {
            adr.consequences = consequences.clone();
            body.consequences = Some(consequences);
            content_updated = true;
        }
        if sections.has_madr_sections() {
            content_updated = true;
        }
        body.decision_drivers = sections.decision_drivers.take();
        body.considered_options = sections.considered_options.take();
        body.confirmation = sections.confirmation.take();
        body.pros_and_cons = sections.pros_and_cons.take();
        body.more_information = sections.more_information.take();

        // Set MADR metadata fields if provided.
        let metadata_fields_updated = params
            .decision_makers
            .as_ref()
            .is_some_and(|m| !m.is_empty())
            || params.consulted.as_ref().is_some_and(|c| !c.is_empty())
            || params.informed.as_ref().is_some_and(|i| !i.is_empty());

        if let Some(makers) = params.decision_makers
            && !makers.is_empty()
        {
            adr.set_decision_makers(makers);
            content_updated = true;
        }
        if let Some(consulted) = params.consulted
            && !consulted.is_empty()
        {
            adr.set_consulted(consulted);
            content_updated = true;
        }
        if let Some(informed) = params.informed
            && !informed.is_empty()
        {
            adr.set_informed(informed);
            content_updated = true;
        }

        // Handle tags.
        let tags_updated = params
            .tags
            .as_ref()
            .is_some_and(|tag_list| !tag_list.is_empty() && repo.config().is_next_gen());
        if let Some(tag_list) = params.tags
            && !tag_list.is_empty()
        {
            if repo.config().is_next_gen() {
                adr.set_tags(tag_list);
                content_updated = true;
            } else {
                warnings.push(
                    "Tags ignored: repository is not in NextGen mode. \
                     This repository uses compatible mode, which has no tags."
                        .to_string(),
                );
            }
        }

        // Apply metadata and body updates separately so body patches never rewrite metadata.
        let metadata_updated = metadata_fields_updated || tags_updated;
        let body_updated = !body.is_empty();

        let mut final_path = if custom_template {
            let path = repo.create(&adr).map_err(|e| e.to_string())?;
            if let Some(old_adr) = superseded_adr.as_mut() {
                old_adr.status = AdrStatus::Superseded;
                old_adr.add_link(AdrLink::new(adr.number, LinkKind::SupersededBy));
                repo.update_metadata(old_adr).map_err(|e| e.to_string())?;
            }
            path
        } else {
            path.expect("built-in template already created the ADR")
        };
        if !custom_template && metadata_updated {
            final_path = repo.update_metadata(&adr).map_err(|e| e.to_string())?;
        }
        if !custom_template && body_updated {
            final_path = repo.update(&adr, body).map_err(|e| e.to_string())?;
        }

        // Check the written file: supplied text the template had no slot for
        // is lost, and template placeholders left in it need filling in.
        if let Ok(written) = std::fs::read_to_string(&final_path) {
            // A custom template may have no slot for a field. Render it once
            // with a marker in place of each supplied field (others stay as
            // given, so conditionals behave as in the real render): a marker
            // missing from the output means that field's text was dropped.
            // Markers are letters only, so filters such as `upper` keep them
            // recognizable.
            if let Some(template) = &custom_template_source {
                let fields = [
                    ("context", adr.context.clone(), "adrsmarkercontext"),
                    ("decision", adr.decision.clone(), "adrsmarkerdecision"),
                    (
                        "consequences",
                        adr.consequences.clone(),
                        "adrsmarkerconsequences",
                    ),
                ];
                let mut probe = adr.clone();
                for (field, value, marker) in &fields {
                    if value.trim().is_empty() {
                        continue;
                    }
                    let slot = match *field {
                        "context" => &mut probe.context,
                        "decision" => &mut probe.decision,
                        _ => &mut probe.consequences,
                    };
                    *slot = (*marker).to_string();
                }
                if let Ok(rendered) =
                    template.render(&probe, repo.config(), &std::collections::HashMap::new())
                {
                    let rendered = rendered.to_lowercase();
                    for (field, value, marker) in &fields {
                        if !value.trim().is_empty() && !rendered.contains(marker) {
                            warnings.push(format!(
                                "'{field}' was not written: the template has no place for it."
                            ));
                        }
                    }
                }
            }
            let madr_text = madr.supplied_text();
            let supplied = [
                adr.title.as_str(),
                adr.context.as_str(),
                adr.decision.as_str(),
                adr.consequences.as_str(),
                madr_text.as_str(),
            ];
            let placeholders = placeholder_sections(&written, &supplied);
            if !placeholders.is_empty() {
                warnings.push(format!(
                    "These sections still hold template placeholder text: {}. \
                     Fill them in with update_content (decision_drivers, \
                     considered_options, confirmation and more_information cover the \
                     MADR sections) or by editing the file.",
                    placeholders.join(", ")
                ));
            }
        }

        #[derive(Serialize)]
        struct CreateResponse {
            message: String,
            number: u32,
            title: String,
            status: String,
            path: String,
            content_populated: bool,
            warnings: Vec<String>,
        }

        let response = CreateResponse {
            message: "ADR created successfully. Please review and edit as needed.".to_string(),
            number: adr.number,
            title: adr.title,
            status: adr.status.to_string(),
            path: final_path.display().to_string(),
            content_populated: content_updated,
            warnings,
        };

        serde_json::to_string_pretty(&response).map_err(|e| e.to_string())
    }

    fn update_status_impl(&self, params: UpdateStatusParams) -> Result<String, String> {
        let repo = self.open_repo()?;

        let status = parse_tool_status(&params.status)?;
        check_superseded_by(&status, params.superseded_by)?;
        let adr = get_unique(&repo, params.number)?;
        if let Some(by) = params.superseded_by {
            get_unique(&repo, by)?;
        }
        check_status_targets(&repo, &adr, &status)?;

        let path = repo
            .set_status(params.number, status.clone(), params.superseded_by)
            .map_err(|e| e.to_string())?;

        #[derive(Serialize)]
        struct StatusResponse {
            message: String,
            number: u32,
            new_status: String,
            path: String,
        }

        let response = StatusResponse {
            message: format!("Status updated to '{}'. Please verify the change.", status),
            number: params.number,
            new_status: status.to_string(),
            path: path.display().to_string(),
        };

        serde_json::to_string_pretty(&response).map_err(|e| e.to_string())
    }

    fn link_adrs_impl(&self, params: LinkAdrsParams) -> Result<String, String> {
        let repo = self.open_repo()?;

        let source_kind: LinkKind = params.link_type.parse().unwrap(); // Infallible
        if matches!(source_kind, LinkKind::Custom(_)) {
            return Err(format!(
                "Invalid link_type '{}'. Valid values: supersedes, superseded-by, amends, amended-by, relates-to",
                params.link_type
            ));
        }
        let target_kind = source_kind.reverse();
        get_unique(&repo, params.source)?;
        get_unique(&repo, params.target)?;

        repo.link(
            params.source,
            params.target,
            source_kind.clone(),
            target_kind.clone(),
        )
        .map_err(|e| e.to_string())?;

        #[derive(Serialize)]
        struct LinkResponse {
            message: String,
            source: u32,
            target: u32,
            source_link_type: String,
            target_link_type: String,
        }

        let response = LinkResponse {
            message: format!(
                "ADRs {} and {} linked successfully.",
                params.source, params.target
            ),
            source: params.source,
            target: params.target,
            source_link_type: source_kind.to_string(),
            target_link_type: target_kind.to_string(),
        };

        serde_json::to_string_pretty(&response).map_err(|e| e.to_string())
    }

    fn update_content_impl(&self, params: UpdateContentParams) -> Result<String, String> {
        let repo = self.open_repo()?;
        let mut adr = get_unique(&repo, params.number)?;

        let mut body = adrs_core::BodySectionPatch::default();
        if let Some(context) = params.context {
            adr.context = context.clone();
            body.context = Some(context);
        }
        if let Some(decision) = params.decision {
            adr.decision = decision.clone();
            body.decision = Some(decision);
        }
        if let Some(consequences) = params.consequences {
            adr.consequences = consequences.clone();
            body.consequences = Some(consequences);
        }
        MadrSectionArgs {
            decision_drivers: params.decision_drivers,
            considered_options: params.considered_options,
            confirmation: params.confirmation,
            more_information: params.more_information,
        }
        .apply(&mut body)?;

        if body.is_empty() {
            return Err(
                "At least one of context, decision, consequences, decision_drivers, \
                 considered_options, confirmation or more_information must be provided"
                    .to_string(),
            );
        }

        let mut warnings = Vec::new();
        if body.decision.is_some() && decision_is_settled(&adr.status) {
            warnings.push(format!(
                "ADR {} is {}, and its Decision section was changed. If this was more than a \
                 typo fix or a missing fact, restore the previous text and record the new \
                 decision as a new ADR with supersedes: {}.",
                adr.number,
                adr.status.to_string().to_lowercase(),
                adr.number
            ));
        }

        let path = repo.update(&adr, body).map_err(|e| {
            let message = e.to_string();
            if message.contains("heading found") {
                format!(
                    "{message}. The MADR fields need a MADR ADR whose file still has that \
                     section; add the heading by hand to fill it here."
                )
            } else {
                message
            }
        })?;

        #[derive(Serialize)]
        struct ContentResponse {
            message: String,
            number: u32,
            path: String,
            #[serde(skip_serializing_if = "Vec::is_empty")]
            warnings: Vec<String>,
        }

        let response = ContentResponse {
            message: "ADR content updated. Please review the changes.".to_string(),
            number: params.number,
            path: path.display().to_string(),
            warnings,
        };

        serde_json::to_string_pretty(&response).map_err(|e| e.to_string())
    }

    fn update_tags_impl(&self, params: UpdateTagsParams) -> Result<String, String> {
        let repo = self.open_repo()?;

        if !repo.config().is_next_gen() {
            return Err(
                "Tags require NextGen mode; this repository uses compatible mode.".to_string(),
            );
        }

        let mut adr = get_unique(&repo, params.number)?;

        // Tags that differ only by case are one tag; the first spelling wins.
        if params.replace.unwrap_or(false) {
            adr.set_tags(Vec::new());
        }
        for tag in &params.tags {
            if !adr.tags.iter().any(|t| t.eq_ignore_ascii_case(tag)) {
                adr.add_tag(tag.clone());
            }
        }

        let path = repo.update_metadata(&adr).map_err(|e| e.to_string())?;

        #[derive(Serialize)]
        struct TagsResponse {
            message: String,
            number: u32,
            tags: Vec<String>,
            path: String,
        }

        let response = TagsResponse {
            message: "ADR tags updated.".to_string(),
            number: params.number,
            tags: adr.tags,
            path: path.display().to_string(),
        };

        serde_json::to_string_pretty(&response).map_err(|e| e.to_string())
    }

    fn get_repository_info_impl(&self) -> Result<String, String> {
        let repo = self.open_repo()?;
        let adrs = repo.list().map_err(|e| e.to_string())?;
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

        serde_json::to_string_pretty(&info).map_err(|e| e.to_string())
    }

    fn get_related_adrs_impl(&self, params: GetRelatedParams) -> Result<String, String> {
        let repo = self.open_repo()?;
        let adr = repo.get(params.number).map_err(|e| e.to_string())?;
        let all_adrs = repo.list().map_err(|e| e.to_string())?;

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
                    link_type: link.kind.to_string(),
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
                        link_type: link.kind.to_string(),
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

        serde_json::to_string_pretty(&response).map_err(|e| e.to_string())
    }

    fn validate_adr_impl(&self, params: ValidateAdrParams) -> Result<String, String> {
        let repo = self.open_repo()?;
        let adr = repo.get(params.number).map_err(|e| e.to_string())?;
        let all_adrs = repo.list().map_err(|e| e.to_string())?;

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
        let lint = adrs_core::lint_adr_filtered(&repo, &adr).map_err(|e| e.to_string())?;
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

        serde_json::to_string_pretty(&result).map_err(|e| e.to_string())
    }

    fn get_adr_sections_impl(&self, params: GetAdrSectionsParams) -> Result<String, String> {
        let repo = self.open_repo()?;
        let adr = repo.get(params.number).map_err(|e| e.to_string())?;

        let sections = AdrSections {
            number: adr.number,
            title: adr.title.clone(),
            status: adr.status.to_string(),
            date: Some(adr.date.to_string()),
            tags: adr.tags.clone(),
            context: adr.context.clone(),
            decision: adr.decision.clone(),
            consequences: adr.consequences.clone(),
            links: adr
                .links
                .iter()
                .map(|l| LinkInfo {
                    kind: l.kind.to_string(),
                    target: l.target,
                    description: l.description.clone(),
                })
                .collect(),
        };

        serde_json::to_string_pretty(&sections).map_err(|e| e.to_string())
    }

    fn compare_adrs_impl(&self, params: CompareAdrsParams) -> Result<String, String> {
        let repo = self.open_repo()?;
        let source_adr = repo.get(params.source).map_err(|e| e.to_string())?;
        let target_adr = repo.get(params.target).map_err(|e| e.to_string())?;

        let result = CompareResult {
            source: AdrBrief {
                number: source_adr.number,
                title: source_adr.title.clone(),
                status: source_adr.status.to_string(),
            },
            target: AdrBrief {
                number: target_adr.number,
                title: target_adr.title.clone(),
                status: target_adr.status.to_string(),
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

        serde_json::to_string_pretty(&result).map_err(|e| e.to_string())
    }

    fn bulk_update_status_impl(&self, params: BulkUpdateStatusParams) -> Result<String, String> {
        let repo = self.open_repo()?;
        let status = parse_tool_status(&params.status)?;
        check_superseded_by(&status, params.superseded_by)?;
        // A missing superseded_by target fails each ADR in the results; a
        // duplicated one would change an arbitrary file, so refuse it here.
        if let Some(by) = params.superseded_by
            && number_is_shared(&repo, by)?
        {
            get_unique(&repo, by)?;
        }

        let mut updated = Vec::new();
        let mut failed = Vec::new();

        for number in params.numbers {
            match get_unique(&repo, number)
                .and_then(|adr| check_status_targets(&repo, &adr, &status).map(|()| adr))
            {
                Ok(adr) => {
                    let old_status = adr.status.to_string();
                    match repo.set_status(number, status.clone(), params.superseded_by) {
                        Ok(_) => {
                            updated.push(UpdatedAdr {
                                number,
                                old_status,
                                new_status: status.to_string(),
                            });
                        }
                        Err(e) => {
                            failed.push(FailedAdr {
                                number,
                                error: e.to_string(),
                            });
                        }
                    }
                }
                Err(e) => {
                    failed.push(FailedAdr {
                        number,
                        error: e.to_string(),
                    });
                }
            }
        }

        let summary = if failed.is_empty() {
            format!(
                "Successfully updated {} ADR(s) to '{}'",
                updated.len(),
                status
            )
        } else {
            format!("Updated {} ADR(s), {} failed", updated.len(), failed.len())
        };

        let result = BulkUpdateResult {
            updated,
            failed,
            summary,
        };

        serde_json::to_string_pretty(&result).map_err(|e| e.to_string())
    }

    fn suggest_tags_impl(&self, params: SuggestTagsParams) -> Result<String, String> {
        let repo = self.open_repo()?;
        let adr = repo.get(params.number).map_err(|e| e.to_string())?;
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

        serde_json::to_string_pretty(&result).map_err(|e| e.to_string())
    }

    fn run_doctor_impl(&self) -> Result<String, String> {
        let repo = self.open_repo()?;
        let (report, _suppressed, config_warnings) =
            check_all_filtered(&repo, &[]).map_err(|e| e.to_string())?;

        let error_count = report.count_by_severity(IssueSeverity::Error);
        let warning_count = report.count_by_severity(IssueSeverity::Warning);
        let info_count = report.count_by_severity(IssueSeverity::Info);

        let issues: Vec<DoctorIssue> = report
            .issues
            .iter()
            .map(|issue| DoctorIssue {
                severity: issue.severity.to_string(),
                rule_id: issue.rule_id.clone(),
                rule_name: issue.rule_name.clone(),
                message: issue.message.clone(),
                path: issue.path.as_ref().map(|p| p.display().to_string()),
                line: issue.line,
                adr_number: issue.adr_number,
            })
            .collect();

        let result = DoctorResult {
            healthy: error_count == 0,
            error_count,
            warning_count,
            info_count,
            issues,
            config_warnings,
        };

        serde_json::to_string_pretty(&result).map_err(|e| e.to_string())
    }

    fn export_adrs_impl(&self, params: ExportAdrsParams) -> Result<String, String> {
        let repo = self.open_repo()?;
        let mut export = export_repository(&repo).map_err(|e| e.to_string())?;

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

        serde_json::to_string_pretty(&export).map_err(|e| e.to_string())
    }
}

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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tower_mcp::client::{ChannelTransport, McpClient};

    /// Helper: create an initialized MCP client connected to a temp ADR repo.
    /// Like [`setup_client`], but the repository is configured with a
    /// non-default, nested ADR directory.
    ///
    /// Every other fixture in this file runs against `doc/adr`. That
    /// monoculture is why `init_repository` could delete a repository's config
    /// and re-point it at the default without a single test noticing.
    async fn setup_client_with_adr_dir(adr_dir: &str, ng: bool) -> (McpClient, tempfile::TempDir) {
        let temp = tempfile::tempdir().unwrap();
        adrs_core::Repository::init(temp.path(), Some(adr_dir.into()), ng).unwrap();
        let router = build_router(temp.path().to_path_buf());
        let transport = ChannelTransport::new(router);
        let client = McpClient::connect(transport).await.unwrap();
        client.initialize("test-client", "1.0.0").await.unwrap();
        (client, temp)
    }

    async fn setup_client(ng: bool) -> (McpClient, tempfile::TempDir) {
        let temp = tempfile::tempdir().unwrap();
        adrs_core::Repository::init(temp.path(), None, ng).unwrap();
        let router = build_router(temp.path().to_path_buf());
        let transport = ChannelTransport::new(router);
        let client = McpClient::connect(transport).await.unwrap();
        client.initialize("test-client", "1.0.0").await.unwrap();
        (client, temp)
    }

    #[tokio::test]
    async fn test_initialize_returns_server_info() {
        let (client, _tmp) = setup_client(false).await;
        let info = client.server_info().await.unwrap();
        assert_eq!(info.server_info.name, "adrs");
        assert!(info.capabilities.tools.is_some());
    }

    #[tokio::test]
    async fn test_list_tools_returns_all_18() {
        let (client, _tmp) = setup_client(false).await;
        let tools = client.list_all_tools().await.unwrap();
        assert_eq!(tools.len(), 18, "expected 18 tools, got {}", tools.len());

        let names: Vec<_> = tools.iter().map(|t| t.name.as_str()).collect();
        assert!(names.contains(&"init_repository"));
        assert!(names.contains(&"list_adrs"));
        assert!(names.contains(&"get_adr"));
        assert!(names.contains(&"search_adrs"));
        assert!(names.contains(&"create_adr"));
        assert!(names.contains(&"update_status"));
        assert!(names.contains(&"link_adrs"));
        assert!(names.contains(&"update_content"));
        assert!(names.contains(&"update_tags"));
        assert!(names.contains(&"get_repository_info"));
        assert!(names.contains(&"get_related_adrs"));
        assert!(names.contains(&"validate_adr"));
        assert!(names.contains(&"get_adr_sections"));
        assert!(names.contains(&"compare_adrs"));
        assert!(names.contains(&"bulk_update_status"));
        assert!(names.contains(&"suggest_tags"));
        assert!(names.contains(&"run_doctor"));
        assert!(names.contains(&"export_adrs"));
    }

    #[tokio::test]
    async fn test_read_only_tools_have_annotation() {
        let (client, _tmp) = setup_client(false).await;
        let tools = client.list_all_tools().await.unwrap();

        let read_only_names = [
            "list_adrs",
            "get_adr",
            "search_adrs",
            "get_repository_info",
            "get_related_adrs",
            "validate_adr",
            "get_adr_sections",
            "compare_adrs",
            "suggest_tags",
            "run_doctor",
            "export_adrs",
        ];

        for name in read_only_names {
            let tool = tools
                .iter()
                .find(|t| t.name == name)
                .unwrap_or_else(|| panic!("tool {name} not found"));
            let annotations = tool
                .annotations
                .as_ref()
                .unwrap_or_else(|| panic!("tool {name} has no annotations"));
            assert!(
                annotations.is_read_only(),
                "tool {name} should be read-only"
            );
        }
    }

    #[tokio::test]
    async fn test_tools_have_titles_and_behaviour_hints() {
        let (client, _tmp) = setup_client(false).await;
        let tools = client.list_all_tools().await.unwrap();
        assert_eq!(tools.len(), 18);

        // (name, read_only, destructive, idempotent)
        let writes = [
            ("init_repository", false, true),
            ("create_adr", false, false),
            ("update_status", true, true),
            ("link_adrs", false, true),
            ("update_content", true, true),
            ("update_tags", true, true),
            ("bulk_update_status", true, true),
        ];
        for tool in &tools {
            let a = tool.annotations.as_ref().unwrap();
            assert!(tool.title.is_some(), "{} has no title", tool.name);
            assert_eq!(a.title, tool.title, "{}", tool.name);
            assert_eq!(a.open_world_hint, Some(false), "{}", tool.name);
            match writes.iter().find(|w| w.0 == tool.name) {
                Some(&(_, destructive, idempotent)) => {
                    assert_eq!(a.read_only_hint, Some(false), "{}", tool.name);
                    assert_eq!(a.destructive_hint, Some(destructive), "{}", tool.name);
                    assert_eq!(a.idempotent_hint, Some(idempotent), "{}", tool.name);
                }
                None => {
                    assert_eq!(a.read_only_hint, Some(true), "{}", tool.name);
                    assert_eq!(a.destructive_hint, Some(false), "{}", tool.name);
                }
            }
        }
    }

    #[tokio::test]
    async fn test_instructions_give_workflow_and_note_read_only() {
        for read_only in [false, true] {
            let temp = tempfile::tempdir().unwrap();
            let router = build_router_with_access(temp.path().to_path_buf(), read_only);
            let client = McpClient::connect(ChannelTransport::new(router))
                .await
                .unwrap();
            let init = client.initialize("test-client", "1.0.0").await.unwrap();
            let text = init.instructions.unwrap();
            assert!(text.contains("supersedes"), "{text}");
            assert!(text.contains("get_repository_info"), "{text}");
            assert_eq!(text.contains("read-only"), read_only, "{text}");
            // Guidance, not a copy of every tool description.
            assert!(text.len() < 2500, "{} bytes", text.len());
        }
    }

    #[tokio::test]
    async fn test_closed_value_sets_are_schema_enums() {
        let (client, _tmp) = setup_client(false).await;
        let tools = client.list_all_tools().await.unwrap();
        let property = |tool: &str, prop: &str| {
            let t = tools.iter().find(|t| t.name == tool).unwrap();
            serde_json::to_value(&t.input_schema).unwrap()["properties"][prop].clone()
        };
        let statuses = json!([
            "proposed",
            "accepted",
            "deprecated",
            "superseded",
            "rejected"
        ]);
        assert_eq!(property("update_status", "status")["enum"], statuses);
        assert_eq!(property("bulk_update_status", "status")["enum"], statuses);
        assert_eq!(
            property("link_adrs", "link_type")["enum"],
            json!([
                "supersedes",
                "superseded-by",
                "amends",
                "amended-by",
                "relates-to"
            ])
        );
        assert_eq!(
            property("create_adr", "format")["enum"],
            json!(["nygard", "madr", null])
        );
        assert_eq!(
            property("create_adr", "variant")["enum"],
            json!(["full", "minimal", "bare", "bare-minimal", null])
        );
        // Filters still take custom statuses, so they stay free strings.
        assert!(property("list_adrs", "status").get("enum").is_none());
    }

    #[tokio::test]
    async fn test_list_adrs_returns_initial_adr() {
        let (client, _tmp) = setup_client(false).await;
        let result = client.call_tool_text("list_adrs", json!({})).await.unwrap();

        let adrs: Vec<AdrSummary> = serde_json::from_str(&result).unwrap();
        assert_eq!(adrs.len(), 1);
        assert_eq!(adrs[0].number, 1);
        assert_eq!(adrs[0].status, "Accepted");
    }

    #[tokio::test]
    async fn test_get_adr_returns_content() {
        let (client, _tmp) = setup_client(false).await;
        let result = client
            .call_tool_text("get_adr", json!({"number": 1}))
            .await
            .unwrap();

        let adr: AdrDetail = serde_json::from_str(&result).unwrap();
        assert_eq!(adr.number, 1);
        assert!(!adr.content.is_empty());
    }

    #[tokio::test]
    async fn test_create_adr_and_get() {
        let (client, _tmp) = setup_client(false).await;

        // Create a new ADR
        let result = client
            .call_tool_text(
                "create_adr",
                json!({
                    "title": "Use PostgreSQL",
                    "context": "We need a database.",
                    "decision": "Use PostgreSQL.",
                    "consequences": "Need DBA skills."
                }),
            )
            .await
            .unwrap();

        let created: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert_eq!(created["number"], 2);
        assert_eq!(created["status"], "Proposed");

        // Retrieve it back
        let result = client
            .call_tool_text("get_adr", json!({"number": 2}))
            .await
            .unwrap();

        let adr: AdrDetail = serde_json::from_str(&result).unwrap();
        assert_eq!(adr.title, "Use PostgreSQL");
    }

    #[tokio::test]
    async fn test_search_adrs() {
        let (client, _tmp) = setup_client(false).await;

        // Create an ADR with searchable content
        client
            .call_tool_text(
                "create_adr",
                json!({"title": "Adopt Kubernetes for deployment"}),
            )
            .await
            .unwrap();

        let result = client
            .call_tool_text("search_adrs", json!({"query": "Kubernetes"}))
            .await
            .unwrap();

        let matches: Vec<serde_json::Value> = serde_json::from_str(&result).unwrap();
        assert!(!matches.is_empty(), "search should find Kubernetes ADR");
        assert!(
            matches
                .iter()
                .any(|m| m["title"].as_str().unwrap().contains("Kubernetes"))
        );
    }

    #[tokio::test]
    async fn test_update_status() {
        let (client, _tmp) = setup_client(false).await;

        client
            .call_tool_text("create_adr", json!({"title": "Use Redis"}))
            .await
            .unwrap();

        let result = client
            .call_tool_text("update_status", json!({"number": 2, "status": "accepted"}))
            .await
            .unwrap();

        let updated: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert_eq!(updated["new_status"], "Accepted");

        // Verify via get
        let result = client
            .call_tool_text("get_adr", json!({"number": 2}))
            .await
            .unwrap();
        let adr: AdrDetail = serde_json::from_str(&result).unwrap();
        assert_eq!(adr.status, "Accepted");
    }

    #[tokio::test]
    async fn test_link_adrs() {
        let (client, _tmp) = setup_client(false).await;

        client
            .call_tool_text("create_adr", json!({"title": "Use MySQL"}))
            .await
            .unwrap();
        client
            .call_tool_text("create_adr", json!({"title": "Use PostgreSQL"}))
            .await
            .unwrap();

        let result = client
            .call_tool_text(
                "link_adrs",
                json!({"source": 3, "target": 2, "link_type": "Supersedes"}),
            )
            .await
            .unwrap();
        assert!(result.contains("Supersedes"));

        // Verify the link via get_related_adrs
        let result = client
            .call_tool_text("get_related_adrs", json!({"number": 3}))
            .await
            .unwrap();
        let related: serde_json::Value = serde_json::from_str(&result).unwrap();
        let links = related["related"].as_array().unwrap();
        assert!(
            links.iter().any(|l| l["direction"] == "outgoing"),
            "expected outgoing link"
        );
    }

    #[tokio::test]
    async fn test_update_content() {
        let (client, _tmp) = setup_client(false).await;

        client
            .call_tool_text("create_adr", json!({"title": "Use Docker"}))
            .await
            .unwrap();

        client
            .call_tool_text(
                "update_content",
                json!({
                    "number": 2,
                    "context": "We need containerization.",
                    "decision": "Use Docker."
                }),
            )
            .await
            .unwrap();

        let result = client
            .call_tool_text("get_adr_sections", json!({"number": 2}))
            .await
            .unwrap();
        let sections: AdrSections = serde_json::from_str(&result).unwrap();
        assert!(sections.context.contains("containerization"));
        assert!(sections.decision.contains("Docker"));
    }

    #[tokio::test]
    async fn test_update_content_warns_on_settled_decision() {
        let (client, _tmp) = setup_client(false).await;
        client
            .call_tool_text("create_adr", json!({"title": "Use Postgres"}))
            .await
            .unwrap();

        // Proposed: decision rewrites are normal drafting, no warning.
        let result = client
            .call_tool_text(
                "update_content",
                json!({"number": 2, "decision": "We will use Postgres."}),
            )
            .await
            .unwrap();
        let value: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert!(value.get("warnings").is_none(), "{result}");

        for status in ["accepted", "superseded", "deprecated", "rejected"] {
            client
                .call_tool_text("update_status", json!({"number": 2, "status": status}))
                .await
                .unwrap();

            // Context-only edits stay quiet on any status.
            let result = client
                .call_tool_text(
                    "update_content",
                    json!({"number": 2, "context": "We need a database."}),
                )
                .await
                .unwrap();
            let value: serde_json::Value = serde_json::from_str(&result).unwrap();
            assert!(value.get("warnings").is_none(), "{status}: {result}");

            let result = client
                .call_tool_text(
                    "update_content",
                    json!({"number": 2, "decision": "We will use MySQL instead."}),
                )
                .await
                .unwrap();
            let value: serde_json::Value = serde_json::from_str(&result).unwrap();
            let warnings = value["warnings"].as_array().unwrap();
            assert_eq!(warnings.len(), 1, "{status}: {result}");
            let warning = warnings[0].as_str().unwrap();
            assert!(warning.contains(status), "{status}: {warning}");
            assert!(warning.contains("supersedes: 2"), "{status}: {warning}");
        }
    }

    #[tokio::test]
    async fn test_update_content_rejects_empty_body_patch() {
        // update_content with only `number` (no context/decision/consequences)
        // must error, not silently no-op.
        let (client, _tmp) = setup_client(false).await;
        client
            .call_tool_text("create_adr", json!({"title": "Empty patch target"}))
            .await
            .unwrap();

        let result = client
            .call_tool("update_content", json!({"number": 2}))
            .await
            .unwrap();
        assert!(
            result.is_error,
            "empty update_content must reject: {:?}",
            result
        );
        let text = format!("{:?}", result);
        assert!(
            text.contains("At least one of context, decision, or consequences")
                || text.contains("must be provided"),
            "error should mention required body fields: {text}"
        );
    }

    fn madr_file(tmp: &tempfile::TempDir, number: u32) -> String {
        let dir = tmp.path().join("doc/adr");
        let entry = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| {
                p.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with(&format!("{number:04}-"))
            })
            .unwrap();
        std::fs::read_to_string(entry).unwrap()
    }

    #[tokio::test]
    async fn test_create_madr_fills_every_section() {
        // #490: a MADR ADR can be created with no placeholder text left.
        let (client, tmp) = setup_client(true).await;
        let result = client
            .call_tool_text(
                "create_adr",
                json!({
                    "title": "Cache sessions in Redis",
                    "format": "madr",
                    "context": "Session lookups are slow.",
                    "decision": "Chosen option: \"Redis\", because it is fast and persists.",
                    "consequences": "* Good, because lookups are fast.\n* Bad, because one more service.",
                    "decision_drivers": ["Latency", "Operational cost"],
                    "considered_options": [
                        {"title": "Redis", "pros": ["it persists"], "cons": ["Bad, because it needs memory"]},
                        {"title": "Memcached", "description": "Plain cache.", "neutral": ["it is familiar"]}
                    ],
                    "confirmation": "A load test in CI checks p99 latency.",
                    "more_information": "Revisit after a year."
                }),
            )
            .await
            .unwrap();
        let value: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert_eq!(value["warnings"], json!([]), "{result}");

        let content = madr_file(&tmp, 2);
        assert!(!content.contains('{'), "placeholder left:\n{content}");
        for text in [
            "## Decision Drivers\n\n* Latency\n* Operational cost",
            "## Considered Options\n\n* Redis\n* Memcached",
            "### Confirmation\n\nA load test in CI checks p99 latency.",
            "### Redis\n\n* Good, because it persists\n* Bad, because it needs memory",
            "### Memcached\n\nPlain cache.\n\n* Neutral, because it is familiar",
            "## More Information\n\nRevisit after a year.",
        ] {
            assert!(content.contains(text), "missing {text:?}:\n{content}");
        }
    }

    #[tokio::test]
    async fn test_create_madr_sections_need_madr_format_and_variant() {
        let (client, tmp) = setup_client(true).await;
        let result = client
            .call_tool(
                "create_adr",
                json!({"title": "Nygard", "decision_drivers": ["Speed"]}),
            )
            .await
            .unwrap();
        assert!(result.is_error, "{}", result.all_text());
        assert!(result.all_text().contains("madr"), "{}", result.all_text());

        let result = client
            .call_tool(
                "create_adr",
                json!({"title": "Minimal", "format": "madr", "variant": "minimal", "confirmation": "Review"}),
            )
            .await
            .unwrap();
        assert!(result.is_error, "{}", result.all_text());
        assert!(
            result.all_text().contains("minimal"),
            "{}",
            result.all_text()
        );

        // Refused calls create nothing.
        let list = client.call_tool_text("list_adrs", json!({})).await.unwrap();
        let adrs: Vec<AdrSummary> = serde_json::from_str(&list).unwrap();
        assert_eq!(adrs.len(), 1, "{list}");

        // Option titles alone fit the minimal variant.
        client
            .call_tool_text(
                "create_adr",
                json!({
                    "title": "Minimal",
                    "format": "madr",
                    "variant": "minimal",
                    "considered_options": [{"title": "A"}, {"title": "B"}]
                }),
            )
            .await
            .unwrap();
        assert!(madr_file(&tmp, 2).contains("## Considered Options\n\n* A\n* B"));
    }

    #[tokio::test]
    async fn test_update_content_fills_madr_sections() {
        let (client, tmp) = setup_client(true).await;
        client
            .call_tool_text(
                "create_adr",
                json!({"title": "Pick a queue", "format": "madr", "decision": "Use SQS."}),
            )
            .await
            .unwrap();
        client
            .call_tool_text(
                "update_content",
                json!({
                    "number": 2,
                    "considered_options": [{"title": "SQS", "pros": ["managed"]}, {"title": "RabbitMQ"}],
                    "confirmation": "Architecture review."
                }),
            )
            .await
            .unwrap();
        let content = madr_file(&tmp, 2);
        assert!(content.contains("Use SQS."), "{content}");
        assert!(content.contains("* SQS\n* RabbitMQ"), "{content}");
        assert!(
            content.contains("### SQS\n\n* Good, because managed"),
            "{content}"
        );
        assert!(content.contains("Architecture review."), "{content}");
        // Untouched optional sections keep their template text.
        assert!(content.contains("## More Information\n\n{"), "{content}");

        // A Nygard ADR has no MADR sections.
        let result = client
            .call_tool(
                "update_content",
                json!({"number": 1, "confirmation": "Review"}),
            )
            .await
            .unwrap();
        assert!(result.is_error, "{}", result.all_text());
        assert!(
            result.all_text().contains("Confirmation"),
            "{}",
            result.all_text()
        );
    }

    #[tokio::test]
    async fn test_update_content_tool_description_requires_body_field() {
        let (client, _tmp) = setup_client(false).await;
        let tools = client.list_all_tools().await.unwrap();
        let update_content = tools
            .iter()
            .find(|t| t.name == "update_content")
            .expect("update_content tool");
        let desc = update_content.description.as_deref().unwrap_or("");
        assert!(
            desc.contains("At least one must be provided"),
            "tools/list description must state the body-field requirement: {desc}"
        );
    }

    #[tokio::test]
    async fn test_update_content_madr_preserves_decision() {
        // MADR 4.0.0 ADRs must not be re-rendered as Nygard/adr-tools on update_content.
        let (client, _tmp) = setup_client(true).await;

        client
            .call_tool_text(
                "create_adr",
                json!({
                    "title": "Use Redis for caching",
                    "format": "madr",
                    "context": "Original context about caching needs.",
                    "decision": "Chosen option: \"Redis\", because it is fast."
                }),
            )
            .await
            .unwrap();

        client
            .call_tool_text(
                "update_content",
                json!({
                    "number": 2,
                    "context": "Updated context text."
                }),
            )
            .await
            .unwrap();

        let result = client
            .call_tool_text("get_adr", json!({"number": 2}))
            .await
            .unwrap();
        let adr: AdrDetail = serde_json::from_str(&result).unwrap();

        assert!(
            adr.content.contains("Updated context text."),
            "context should be updated, got:\n{}",
            adr.content
        );
        assert!(
            adr.content.contains("Chosen option: \"Redis\""),
            "decision should be preserved, got:\n{}",
            adr.content
        );
        assert!(
            adr.content.contains("Context and Problem Statement"),
            "MADR 4.0.0 heading should be preserved, got:\n{}",
            adr.content
        );
        assert!(
            adr.content.contains("Decision Outcome"),
            "MADR 4.0.0 heading should be preserved, got:\n{}",
            adr.content
        );
        assert!(
            !adr.content
                .contains("What is the change that we're proposing"),
            "Nygard/adr-tools placeholder should not appear, got:\n{}",
            adr.content
        );
    }

    #[tokio::test]
    async fn test_update_content_madr_preserves_h3_subsections() {
        let (client, tmp) = setup_client(true).await;

        client
            .call_tool_text(
                "create_adr",
                json!({
                    "title": "Use Redis for caching",
                    "format": "madr",
                    "context": "Original context.",
                    "decision": "Chosen option: \"Redis\", because it is fast."
                }),
            )
            .await
            .unwrap();

        let adr_path = tmp.path().join("doc/adr/0002-use-redis-for-caching.md");
        let rich_content = r#"---
number: 2
title: Use Redis for caching
date: 2026-01-15
status: proposed
---

## Context and Problem Statement

Original context.

## Decision Outcome

Chosen option: "Redis", because it is fast.

### Consequences

* Good, because it provides pub/sub
* Bad, because it needs memory

### Confirmation

We will confirm via load tests.
"#;
        std::fs::write(&adr_path, rich_content).unwrap();

        client
            .call_tool_text(
                "update_content",
                json!({
                    "number": 2,
                    "context": "Updated context text."
                }),
            )
            .await
            .unwrap();

        let result = client
            .call_tool_text("get_adr", json!({"number": 2}))
            .await
            .unwrap();
        let adr: AdrDetail = serde_json::from_str(&result).unwrap();

        assert!(adr.content.contains("Updated context text."));
        assert!(adr.content.contains("### Consequences"));
        assert!(adr.content.contains("* Good, because it provides pub/sub"));
        assert!(adr.content.contains("* Bad, because it needs memory"));
        assert!(adr.content.contains("### Confirmation"));
        assert!(adr.content.contains("We will confirm via load tests."));
    }

    #[tokio::test]
    async fn test_create_adr_madr_with_consequences() {
        let (client, _tmp) = setup_client(true).await;

        client
            .call_tool_text(
                "create_adr",
                json!({
                    "title": "Use Redis for caching",
                    "format": "madr",
                    "context": "We need caching.",
                    "decision": "Chosen option: \"Redis\", because it is fast.",
                    "consequences": "* Good, because it provides pub/sub"
                }),
            )
            .await
            .unwrap();

        let result = client
            .call_tool_text("get_adr", json!({"number": 2}))
            .await
            .unwrap();
        let adr: AdrDetail = serde_json::from_str(&result).unwrap();

        assert!(adr.content.contains("### Consequences"));
        assert!(adr.content.contains("* Good, because it provides pub/sub"));
    }

    #[tokio::test]
    async fn test_update_content_madr_consequences_only() {
        let (client, tmp) = setup_client(true).await;

        client
            .call_tool_text(
                "create_adr",
                json!({
                    "title": "Use Redis for caching",
                    "format": "madr",
                    "context": "Context.",
                    "decision": "Chosen option: \"Redis\", because it is fast."
                }),
            )
            .await
            .unwrap();

        let adr_path = tmp.path().join("doc/adr/0002-use-redis-for-caching.md");
        let rich_content = r#"---
number: 2
title: Use Redis for caching
date: 2026-01-15
status: proposed
---

## Context and Problem Statement

Context.

## Decision Outcome

Chosen option: "Redis", because it is fast.

### Consequences

* Old consequence
"#;
        std::fs::write(&adr_path, rich_content).unwrap();

        client
            .call_tool_text(
                "update_content",
                json!({
                    "number": 2,
                    "consequences": "* New consequence"
                }),
            )
            .await
            .unwrap();

        let result = client
            .call_tool_text("get_adr", json!({"number": 2}))
            .await
            .unwrap();
        let adr: AdrDetail = serde_json::from_str(&result).unwrap();

        assert!(
            adr.content
                .contains("Chosen option: \"Redis\", because it is fast.")
        );
        assert!(adr.content.contains("* New consequence"));
        assert!(!adr.content.contains("* Old consequence"));
    }

    #[tokio::test]
    async fn test_get_adr_sections_madr_consequences_populated() {
        // Issue #338: get_adr_sections must map MADR `### Consequences`
        // (under `## Decision Outcome`) to the `consequences` field on read,
        // not leave it empty with the text folded into `decision`.
        let (client, tmp) = setup_client(true).await;

        client
            .call_tool_text(
                "create_adr",
                json!({
                    "title": "Use Redis for caching",
                    "format": "madr",
                    "context": "Context.",
                    "decision": "Chosen option: \"Redis\", because it is fast."
                }),
            )
            .await
            .unwrap();

        let adr_path = tmp.path().join("doc/adr/0002-use-redis-for-caching.md");
        let rich_content = r#"---
number: 2
title: Use Redis for caching
date: 2026-01-15
status: proposed
---

## Context and Problem Statement

Context.

## Decision Outcome

Chosen option: "Redis", because it is fast.

### Consequences

Good, because it provides pub/sub.
"#;
        std::fs::write(&adr_path, rich_content).unwrap();

        let result = client
            .call_tool_text("get_adr_sections", json!({"number": 2}))
            .await
            .unwrap();
        let sections: AdrSections = serde_json::from_str(&result).unwrap();

        assert!(
            sections
                .consequences
                .contains("Good, because it provides pub/sub"),
            "consequences section should be populated, got: {:?}",
            sections.consequences
        );
        assert!(
            sections.decision.contains("Chosen option: \"Redis\""),
            "decision intro should be preserved, got: {:?}",
            sections.decision
        );
        assert!(
            !sections
                .decision
                .contains("Good, because it provides pub/sub"),
            "consequences text must not leak into decision, got: {:?}",
            sections.decision
        );
    }

    #[tokio::test]
    async fn test_update_content_nygard_consequences_only() {
        // Nygard ADRs use top-level ## Consequences; consequences-only updates must
        // patch that H2 and leave ## Decision untouched (no MADR ### injection).
        let (client, tmp) = setup_client(true).await;

        client
            .call_tool_text(
                "create_adr",
                json!({
                    "title": "Use Redis for caching",
                    "context": "Context.",
                    "decision": "Original decision."
                }),
            )
            .await
            .unwrap();

        let adr_path = tmp.path().join("doc/adr/0002-use-redis-for-caching.md");
        let content = r#"---
number: 2
title: Use Redis for caching
date: 2026-01-15
status: proposed
---

## Context

Context.

## Decision

Original decision.

## Consequences

* Old item
"#;
        std::fs::write(&adr_path, content).unwrap();

        client
            .call_tool_text(
                "update_content",
                json!({
                    "number": 2,
                    "consequences": "* New item"
                }),
            )
            .await
            .unwrap();

        let result = client
            .call_tool_text("get_adr", json!({"number": 2}))
            .await
            .unwrap();
        let adr: AdrDetail = serde_json::from_str(&result).unwrap();

        assert!(adr.content.contains("Original decision."));
        assert!(adr.content.contains("## Consequences"));
        assert!(adr.content.contains("* New item"));
        assert!(!adr.content.contains("* Old item"));
        assert!(
            !adr.content.contains("### Consequences"),
            "Nygard ADR should not get MADR ### Consequences under Decision, got:\n{}",
            adr.content
        );
    }

    #[tokio::test]
    async fn test_update_status_madr_preserves_rich_body() {
        let (client, tmp) = setup_client(true).await;

        client
            .call_tool_text(
                "create_adr",
                json!({
                    "title": "Use Redis for caching",
                    "format": "madr",
                    "context": "Context.",
                    "decision": "Chosen option: \"Redis\", because it is fast."
                }),
            )
            .await
            .unwrap();

        let adr_path = tmp.path().join("doc/adr/0002-use-redis-for-caching.md");
        let rich_content = r#"---
number: 2
title: Use Redis for caching
date: 2026-01-15
status: proposed
---

## Context and Problem Statement

Context.

## Decision Outcome

Chosen option: "Redis", because it is fast.

### Consequences

* Good item

### Confirmation

Confirm via tests.
"#;
        std::fs::write(&adr_path, rich_content).unwrap();

        client
            .call_tool_text("update_status", json!({"number": 2, "status": "accepted"}))
            .await
            .unwrap();

        let result = client
            .call_tool_text("get_adr", json!({"number": 2}))
            .await
            .unwrap();
        let adr: AdrDetail = serde_json::from_str(&result).unwrap();

        assert!(
            adr.content.contains("status: accepted") || adr.status.eq_ignore_ascii_case("accepted")
        );
        assert!(adr.content.contains("### Consequences"));
        assert!(adr.content.contains("* Good item"));
        assert!(adr.content.contains("### Confirmation"));
        assert!(adr.content.contains("Confirm via tests."));
    }

    #[tokio::test]
    async fn test_update_tags_ng_mode() {
        let (client, _tmp) = setup_client(true).await;

        client
            .call_tool_text("create_adr", json!({"title": "Use gRPC"}))
            .await
            .unwrap();

        client
            .call_tool_text(
                "update_tags",
                json!({"number": 2, "tags": ["api", "networking"]}),
            )
            .await
            .unwrap();

        // Verify tags via list with filter
        let result = client
            .call_tool_text("list_adrs", json!({"tag": "api"}))
            .await
            .unwrap();
        let adrs: Vec<AdrSummary> = serde_json::from_str(&result).unwrap();
        assert!(adrs.iter().any(|a| a.number == 2));
    }

    #[tokio::test]
    async fn test_update_tags_merges_case_variants() {
        let (client, _tmp) = setup_client(true).await;
        client
            .call_tool_text("create_adr", json!({"title": "Use Redis"}))
            .await
            .unwrap();
        client
            .call_tool_text("update_tags", json!({"number": 2, "tags": ["caching"]}))
            .await
            .unwrap();

        let result = client
            .call_tool_text(
                "update_tags",
                json!({"number": 2, "tags": ["performance", "Caching"]}),
            )
            .await
            .unwrap();
        let value: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert_eq!(value["tags"], json!(["caching", "performance"]), "{result}");

        let result = client
            .call_tool_text(
                "update_tags",
                json!({"number": 2, "tags": ["API", "api", "Api"], "replace": true}),
            )
            .await
            .unwrap();
        let value: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert_eq!(value["tags"], json!(["API"]), "{result}");
    }

    #[tokio::test]
    async fn test_get_related_adrs_lists_a_supersede_once() {
        let (client, _tmp) = setup_client(true).await;
        client
            .call_tool_text("create_adr", json!({"title": "Use MySQL"}))
            .await
            .unwrap();
        client
            .call_tool_text(
                "create_adr",
                json!({"title": "Use Postgres", "supersedes": 2}),
            )
            .await
            .unwrap();

        for (number, other) in [(2, 3), (3, 2)] {
            let result = client
                .call_tool_text("get_related_adrs", json!({"number": number}))
                .await
                .unwrap();
            let value: serde_json::Value = serde_json::from_str(&result).unwrap();
            let related: Vec<_> = value["related"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|r| r["number"] == other)
                .collect();
            assert_eq!(related.len(), 1, "ADR {number}: {result}");
            assert_eq!(
                related[0]["direction"], "outgoing",
                "ADR {number}: {result}"
            );
        }
    }

    #[tokio::test]
    async fn test_link_adrs_self_link_error_text() {
        let (client, _tmp) = setup_client(false).await;
        let result = client
            .call_tool(
                "link_adrs",
                json!({"source": 1, "target": 1, "link_type": "relates-to"}),
            )
            .await
            .unwrap();
        assert!(result.is_error);
        let text = result.all_text();
        assert!(text.contains("cannot be linked to itself"), "{text}");
        assert!(!text.contains("format"), "{text}");
    }

    #[tokio::test]
    async fn test_get_repository_info() {
        let (client, _tmp) = setup_client(true).await;
        let result = client
            .call_tool_text("get_repository_info", json!({}))
            .await
            .unwrap();

        let info: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert_eq!(info["mode"], "nextgen");
        assert!(info["adr_count"].as_u64().unwrap() >= 1);
    }

    #[tokio::test]
    async fn test_rejected_status_is_consistent() {
        // #484: rejected ADRs written through MCP must not trip doctor, must be
        // counted, and must read back with the same casing as built-ins.
        let (client, tmp) = setup_client(true).await;
        client
            .call_tool_text("create_adr", json!({"title": "Adopt GraphQL"}))
            .await
            .unwrap();
        client
            .call_tool_text("update_status", json!({"number": 2, "status": "rejected"}))
            .await
            .unwrap();

        let result = client
            .call_tool_text("run_doctor", json!({}))
            .await
            .unwrap();
        assert!(!result.contains("status-mismatch"), "{result}");

        let info: serde_json::Value = serde_json::from_str(
            &client
                .call_tool_text("get_repository_info", json!({}))
                .await
                .unwrap(),
        )
        .unwrap();
        assert_eq!(info["statuses"]["rejected"], 1, "{info}");
        assert_eq!(info["statuses"]["other"], 0, "{info}");

        let list = client.call_tool_text("list_adrs", json!({})).await.unwrap();
        assert!(list.contains("\"Rejected\""), "{list}");

        // The CLI path (`adrs status 2 rejected`) parses to the same status.
        let repo = Repository::open(tmp.path()).unwrap();
        repo.set_status(2, "rejected".parse().unwrap(), None)
            .unwrap();
        let result = client
            .call_tool_text("run_doctor", json!({}))
            .await
            .unwrap();
        assert!(!result.contains("status-mismatch"), "{result}");
        let list = client.call_tool_text("list_adrs", json!({})).await.unwrap();
        assert!(list.contains("\"Rejected\""), "{list}");
    }

    #[tokio::test]
    async fn test_validate_adr() {
        let (client, _tmp) = setup_client(false).await;
        let result = client
            .call_tool_text("validate_adr", json!({"number": 1}))
            .await
            .unwrap();

        let validation: ValidationResult = serde_json::from_str(&result).unwrap();
        assert_eq!(validation.number, 1);
    }

    #[tokio::test]
    async fn test_compare_adrs() {
        let (client, _tmp) = setup_client(false).await;

        client
            .call_tool_text("create_adr", json!({"title": "Use REST"}))
            .await
            .unwrap();

        let result = client
            .call_tool_text("compare_adrs", json!({"source": 1, "target": 2}))
            .await
            .unwrap();

        let cmp: CompareResult = serde_json::from_str(&result).unwrap();
        assert_eq!(cmp.source.number, 1);
        assert_eq!(cmp.target.number, 2);
        assert!(cmp.differences.title_changed);
    }

    #[tokio::test]
    async fn test_bulk_update_status() {
        let (client, _tmp) = setup_client(false).await;

        client
            .call_tool_text("create_adr", json!({"title": "ADR A"}))
            .await
            .unwrap();
        client
            .call_tool_text("create_adr", json!({"title": "ADR B"}))
            .await
            .unwrap();

        let result = client
            .call_tool_text(
                "bulk_update_status",
                json!({"numbers": [2, 3], "status": "accepted"}),
            )
            .await
            .unwrap();

        let bulk: BulkUpdateResult = serde_json::from_str(&result).unwrap();
        assert_eq!(bulk.updated.len(), 2);
        assert!(bulk.failed.is_empty());
    }

    #[tokio::test]
    async fn test_suggest_tags() {
        let (client, _tmp) = setup_client(true).await;

        client
            .call_tool_text(
                "create_adr",
                json!({
                    "title": "Use PostgreSQL for database",
                    "context": "We need a relational database for storing user data and API records.",
                    "decision": "Use PostgreSQL as the primary database."
                }),
            )
            .await
            .unwrap();

        let result = client
            .call_tool_text("suggest_tags", json!({"number": 2}))
            .await
            .unwrap();

        let suggestions: SuggestTagsResult = serde_json::from_str(&result).unwrap();
        assert_eq!(suggestions.number, 2);
        assert!(!suggestions.suggested_tags.is_empty());
    }

    #[tokio::test]
    async fn test_suggest_tags_ignores_madr_placeholders_and_substrings() {
        // #486: MADR's Confirmation placeholder mentions "design" and "test",
        // and "sql" sits inside "PostgreSQL".
        let (client, _tmp) = setup_client(true).await;
        client
            .call_tool_text(
                "create_adr",
                json!({
                    "title": "Cache sessions in Redis",
                    "format": "madr",
                    "context": "Session lookups hit PostgreSQL on every request.",
                    "decision": "Store sessions in Redis.",
                    "consequences": "One more service to run."
                }),
            )
            .await
            .unwrap();

        let result = client
            .call_tool_text("suggest_tags", json!({"number": 2, "max_tags": 20}))
            .await
            .unwrap();
        let suggestions: SuggestTagsResult = serde_json::from_str(&result).unwrap();
        let tags: Vec<&str> = suggestions
            .suggested_tags
            .iter()
            .map(|t| t.tag.as_str())
            .collect();
        assert!(!tags.contains(&"testing"), "{result}");
        assert!(!tags.contains(&"architecture"), "{result}");
        let database = suggestions
            .suggested_tags
            .iter()
            .find(|t| t.tag == "database")
            .expect("redis still suggests database");
        assert!(!database.reason.contains("sql"), "{}", database.reason);
    }

    #[tokio::test]
    async fn test_list_adrs_filter_by_status() {
        let (client, _tmp) = setup_client(false).await;

        client
            .call_tool_text("create_adr", json!({"title": "Proposed ADR"}))
            .await
            .unwrap();

        // Filter for accepted (only the init ADR)
        let result = client
            .call_tool_text("list_adrs", json!({"status": "accepted"}))
            .await
            .unwrap();
        let adrs: Vec<AdrSummary> = serde_json::from_str(&result).unwrap();
        assert_eq!(adrs.len(), 1);
        assert_eq!(adrs[0].number, 1);

        // Filter for proposed (only the new one)
        let result = client
            .call_tool_text("list_adrs", json!({"status": "proposed"}))
            .await
            .unwrap();
        let adrs: Vec<AdrSummary> = serde_json::from_str(&result).unwrap();
        assert_eq!(adrs.len(), 1);
        assert_eq!(adrs[0].number, 2);
    }

    #[tokio::test]
    async fn test_get_nonexistent_adr_returns_error() {
        let (client, _tmp) = setup_client(false).await;
        let result = client
            .call_tool("get_adr", json!({"number": 999}))
            .await
            .unwrap();

        assert!(result.is_error);
    }

    #[tokio::test]
    async fn test_update_tags_compatible_mode_error() {
        // setup_client(false) creates a compatible (non-NG) repo
        let (client, _tmp) = setup_client(false).await;

        client
            .call_tool_text("create_adr", json!({"title": "ADR for tags test"}))
            .await
            .unwrap();

        let result = client
            .call_tool(
                "update_tags",
                json!({"number": 2, "tags": ["architecture"]}),
            )
            .await
            .unwrap();

        assert!(
            result.is_error,
            "update_tags should fail in compatible (non-NG) mode"
        );
    }

    #[tokio::test]
    async fn test_validate_adr_invalid_adr() {
        let (client, _tmp) = setup_client(false).await;

        client
            .call_tool_text("create_adr", json!({"title": "Incomplete ADR"}))
            .await
            .unwrap();

        // Blank the sections: " " trims to empty for validation but is truthy
        // to the template renderer (so it writes the space, not the placeholder).
        client
            .call_tool_text(
                "update_content",
                json!({"number": 2, "context": " ", "decision": " ", "consequences": " "}),
            )
            .await
            .unwrap();

        let result = client
            .call_tool_text("validate_adr", json!({"number": 2}))
            .await
            .unwrap();

        let validation: ValidationResult = serde_json::from_str(&result).unwrap();
        assert_eq!(validation.number, 2);
        assert!(
            !validation.issues.is_empty(),
            "ADR with blank sections should have validation issues"
        );
    }

    #[tokio::test]
    async fn test_update_status_rejects_invalid() {
        let (client, _tmp) = setup_client(false).await;

        client
            .call_tool_text("create_adr", json!({"title": "Test ADR"}))
            .await
            .unwrap();

        let result = client
            .call_tool("update_status", json!({"number": 2, "status": "banana"}))
            .await
            .unwrap();

        assert!(
            result.is_error,
            "update_status should reject unknown status 'banana'"
        );
    }

    #[tokio::test]
    async fn test_link_adrs_rejects_invalid_link_type() {
        let (client, _tmp) = setup_client(false).await;

        client
            .call_tool_text("create_adr", json!({"title": "ADR A"}))
            .await
            .unwrap();
        client
            .call_tool_text("create_adr", json!({"title": "ADR B"}))
            .await
            .unwrap();

        let result = client
            .call_tool(
                "link_adrs",
                json!({"source": 2, "target": 3, "link_type": "banana"}),
            )
            .await
            .unwrap();

        assert!(
            result.is_error,
            "link_adrs should reject unknown link_type 'banana'"
        );
    }

    #[tokio::test]
    async fn test_bulk_update_status_rejects_invalid() {
        let (client, _tmp) = setup_client(false).await;

        client
            .call_tool_text("create_adr", json!({"title": "ADR A"}))
            .await
            .unwrap();

        let result = client
            .call_tool(
                "bulk_update_status",
                json!({"numbers": [2], "status": "banana"}),
            )
            .await
            .unwrap();

        assert!(
            result.is_error,
            "bulk_update_status should reject unknown status 'banana'"
        );
    }

    #[tokio::test]
    async fn test_ping() {
        let (client, _tmp) = setup_client(false).await;
        client.ping().await.unwrap();
    }

    // A localized template exercises content that built-in templates cannot produce.
    const FRENCH_TEMPLATE: &str = r#"{% if is_ng %}---
number: {{ number }}
title: {{ title | tojson }}
status: {{ status | lower }}
date: {{ date }}
---
{% endif %}# {{ number }}. {{ title }}

## Contexte

{{ context or "Pourquoi cette décision ?" }}

## Décision

{{ decision or "À compléter." }}

## Conséquences

{{ consequences or "À évaluer." }}
"#;

    #[tokio::test]
    async fn test_create_adr_explicit_custom_template() {
        for ng in [false, true] {
            for absolute in [false, true] {
                let (client, temp) = setup_client(ng).await;
                let path = temp.path().join("français.md");
                std::fs::write(&path, FRENCH_TEMPLATE).unwrap();
                let config_path = temp
                    .path()
                    .join(if ng { "adrs.toml" } else { ".adrs.toml" });
                std::fs::write(
                    config_path,
                    format!(
                        "mode = \"{}\"\n[templates]\ncustom = \"missing.md\"\n",
                        if ng { "nextgen" } else { "compatible" }
                    ),
                )
                .unwrap();

                let result = client
                    .call_tool_text(
                        "create_adr",
                        json!({
                            "title": "Utiliser PostgreSQL",
                            "template": if absolute { path } else { PathBuf::from("français.md") },
                            "format": "madr",
                            "variant": "bare"
                        }),
                    )
                    .await
                    .unwrap();
                let created: serde_json::Value = serde_json::from_str(&result).unwrap();
                let content = std::fs::read_to_string(created["path"].as_str().unwrap()).unwrap();
                assert!(content.contains("# 2. Utiliser PostgreSQL"));
                assert!(content.contains("## Décision\n\nÀ compléter."));
                assert!(!content.contains("## Decision Outcome"));
                assert_eq!(content.starts_with("---\n"), ng);
            }
        }
    }

    #[tokio::test]
    async fn test_create_adr_configured_custom_template() {
        for ng in [false, true] {
            let (client, temp) = setup_client(ng).await;
            std::fs::create_dir(temp.path().join("templates")).unwrap();
            std::fs::write(temp.path().join("templates/fr.md"), FRENCH_TEMPLATE).unwrap();
            let config_path = temp
                .path()
                .join(if ng { "adrs.toml" } else { ".adrs.toml" });
            std::fs::write(
                config_path,
                format!(
                    "mode = \"{}\"\n[templates]\ncustom = \"templates/fr.md\"\n",
                    if ng { "nextgen" } else { "compatible" }
                ),
            )
            .unwrap();

            // Superseding must select the same template as ordinary creation.
            for supersedes in [None, Some(1)] {
                let result = client
                    .call_tool_text(
                        "create_adr",
                        json!({"title": "Décision française", "supersedes": supersedes}),
                    )
                    .await
                    .unwrap();
                let created: serde_json::Value = serde_json::from_str(&result).unwrap();
                let content = std::fs::read_to_string(created["path"].as_str().unwrap()).unwrap();
                assert!(content.contains("## Contexte"));
                assert!(content.contains("## Conséquences"));
                assert_eq!(content.starts_with("---\n"), ng);
            }
        }
    }

    #[tokio::test]
    async fn test_create_adr_localized_content_before_rendering() {
        for ng in [false, true] {
            for configured in [false, true] {
                for supersedes in [None, Some(1)] {
                    let (client, temp) = setup_client(ng).await;
                    let template = format!(
                        "{}\nParticipants: {{{{ decision_makers | join(', ') }}}}; {{{{ consulted | join(', ') }}}}; {{{{ informed | join(', ') }}}}\nTags: {{{{ tags | join(', ') }}}}\n{{% for link in links %}}{{{{ link.kind }}}}: {{{{ link.target }}}}{{% endfor %}}\n",
                        FRENCH_TEMPLATE
                    );
                    std::fs::write(temp.path().join("fr.md"), template).unwrap();
                    std::fs::write(
                        temp.path()
                            .join(if ng { "adrs.toml" } else { ".adrs.toml" }),
                        format!(
                            "mode = \"{}\"\ndefault_status = \"accepted\"\n[templates]\n{}",
                            if ng { "nextgen" } else { "compatible" },
                            if configured {
                                "custom = \"fr.md\"\n"
                            } else {
                                ""
                            }
                        ),
                    )
                    .unwrap();
                    let result = client
                        .call_tool_text(
                            "create_adr",
                            json!({
                                "title": "Avec contenu",
                                "template": if configured { None } else { Some("fr.md") },
                                "supersedes": supersedes,
                                "context": "Parce que.",
                                "decision": "Utiliser PostgreSQL.",
                                "consequences": "Former l'équipe.",
                                "decision_makers": ["Alice"],
                                "consulted": ["Bob"],
                                "informed": ["Carol"],
                                "tags": ["database"]
                            }),
                        )
                        .await
                        .unwrap();
                    let created: serde_json::Value = serde_json::from_str(&result).unwrap();
                    let content =
                        std::fs::read_to_string(created["path"].as_str().unwrap()).unwrap();
                    assert!(content.contains("## Contexte\n\nParce que."));
                    assert!(content.contains("## Décision\n\nUtiliser PostgreSQL."));
                    assert!(content.contains("## Conséquences\n\nFormer l'équipe."));
                    assert!(content.contains("Participants: Alice; Bob; Carol"));
                    assert_eq!(content.contains("Tags: database"), ng);
                    assert_eq!(content.contains("Supersedes: 1"), supersedes.is_some());
                    assert_eq!(created["status"], "Accepted");
                    assert_eq!(created["content_populated"], true);
                    let repo = Repository::open(temp.path()).unwrap();
                    assert_eq!(repo.list().unwrap().len(), 2);
                    assert_eq!(
                        repo.get(1).unwrap().status == AdrStatus::Superseded,
                        supersedes.is_some()
                    );
                    if supersedes.is_some() {
                        assert!(repo.get(1).unwrap().links.iter().any(|link| link.target == 2 && link.kind == LinkKind::SupersededBy));
                    }
                }
            }
        }
    }

    #[tokio::test]
    async fn test_create_adr_rejects_templates_outside_repository() {
        let (client, temp) = setup_client(false).await;
        let outside = tempfile::tempdir_in(temp.path().parent().unwrap()).unwrap();
        let outside_path = outside.path().join("outside.md");
        std::fs::write(&outside_path, FRENCH_TEMPLATE).unwrap();
        let paths = vec![
            outside_path,
            PathBuf::from("..")
                .join(outside.path().file_name().unwrap())
                .join("outside.md"),
        ];
        #[cfg(unix)]
        let paths = {
            let mut paths = paths;
            std::os::unix::fs::symlink(outside.path(), temp.path().join("escape")).unwrap();
            paths.push(PathBuf::from("escape/outside.md"));
            paths
        };
        for path in paths {
            let result = client
                .call_tool(
                    "create_adr",
                    json!({
                        "title": "Must not be created", "template": path, "supersedes": 1
                    }),
                )
                .await
                .unwrap();
            assert!(result.is_error);
            assert!(result.all_text().contains("within the repository root"));
        }
        let repo = Repository::open(temp.path()).unwrap();
        assert_eq!(repo.list().unwrap().len(), 1);
        assert_ne!(repo.get(1).unwrap().status, AdrStatus::Superseded);

        // Configuration is operator-controlled and may still reference external files.
        std::fs::write(
            temp.path().join(".adrs.toml"),
            format!(
                "[templates]\ncustom = {}\n",
                serde_json::to_string(outside.path().join("outside.md").to_str().unwrap()).unwrap()
            ),
        )
        .unwrap();
        client
            .call_tool_text(
                "create_adr",
                json!({"title": "Trusted config", "context": "Contenu."}),
            )
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn test_create_adr_invalid_template_config() {
        for field in ["format", "variant"] {
            let (client, temp) = setup_client(false).await;
            std::fs::write(
                temp.path().join(".adrs.toml"),
                format!("[templates]\n{field} = \"invalid\"\n"),
            )
            .unwrap();
            let result = client
                .call_tool("create_adr", json!({"title": "Invalid config"}))
                .await
                .unwrap();
            assert!(result.is_error);
            assert!(
                result
                    .all_text()
                    .contains(&format!("Invalid {field} 'invalid' in config"))
            );
        }
    }

    #[tokio::test]
    async fn test_create_adr_custom_template_missing_superseded_does_not_write() {
        let (client, temp) = setup_client(false).await;
        std::fs::write(temp.path().join("fr.md"), FRENCH_TEMPLATE).unwrap();
        let initial_path = temp
            .path()
            .join("doc/adr/0001-record-architecture-decisions.md");
        let original = std::fs::read(&initial_path).unwrap();
        let result = client
            .call_tool(
                "create_adr",
                json!({
                    "title": "Invalid supersedes", "template": "fr.md", "supersedes": 999,
                    "context": "Parce que."
                }),
            )
            .await
            .unwrap();
        assert!(result.is_error);
        assert_eq!(
            std::fs::read_dir(temp.path().join("doc/adr"))
                .unwrap()
                .count(),
            1
        );
        assert_eq!(std::fs::read(initial_path).unwrap(), original);
    }

    #[tokio::test]
    async fn test_create_adr_builtin_overrides_configured_custom_template() {
        let (client, temp) = setup_client(true).await;
        std::fs::write(
            temp.path().join("adrs.toml"),
            "[templates]\nformat = \"madr\"\nvariant = \"bare-minimal\"\ncustom = \"missing.md\"\n",
        )
        .unwrap();
        for params in [
            json!({"title": "Format override", "format": "nygard"}),
            json!({"title": "Variant override", "variant": "minimal"}),
        ] {
            let nygard = params.get("format").is_some();
            let result = client.call_tool_text("create_adr", params).await.unwrap();
            let created: serde_json::Value = serde_json::from_str(&result).unwrap();
            let content = std::fs::read_to_string(created["path"].as_str().unwrap()).unwrap();
            if nygard {
                assert!(content.contains("## Context\n\n\n"));
                assert!(!content.contains("What is the issue"));
            } else {
                assert!(content.contains("## Context and Problem Statement"));
                assert!(!content.contains("## Decision Drivers"));
            }
        }
    }

    #[tokio::test]
    async fn test_create_adr_custom_template_errors_do_not_write() {
        for configured in [false, true] {
            for broken_template in [None, Some("{% if %}"), Some("{{ missing_function() }}")] {
                let (client, temp) = setup_client(false).await;
                if let Some(content) = broken_template {
                    std::fs::write(temp.path().join("broken.md"), content).unwrap();
                }
                let mut params = json!({"title": "Must not be created", "supersedes": 1});
                if configured {
                    std::fs::write(
                        temp.path().join(".adrs.toml"),
                        "[templates]\ncustom = \"broken.md\"\n",
                    )
                    .unwrap();
                } else {
                    params["template"] = json!("broken.md");
                }
                let initial_path = temp
                    .path()
                    .join("doc/adr/0001-record-architecture-decisions.md");
                let original = std::fs::read(&initial_path).unwrap();
                let result = client.call_tool("create_adr", params).await.unwrap();
                assert!(result.is_error, "{}", result.all_text());
                if broken_template.is_none() {
                    assert!(result.all_text().contains("broken.md"));
                }
                assert_eq!(
                    std::fs::read_dir(temp.path().join("doc/adr"))
                        .unwrap()
                        .count(),
                    1
                );
                assert_eq!(std::fs::read(initial_path).unwrap(), original);
            }
        }
    }

    // ========== New tests for #230 and #234 ==========

    #[tokio::test]
    async fn test_create_adr_madr_format() {
        let (client, _tmp) = setup_client(true).await;

        client
            .call_tool_text(
                "create_adr",
                json!({
                    "title": "Use MADR format",
                    "format": "madr"
                }),
            )
            .await
            .unwrap();

        let result = client
            .call_tool_text("get_adr", json!({"number": 2}))
            .await
            .unwrap();

        let adr: AdrDetail = serde_json::from_str(&result).unwrap();
        assert!(
            adr.content.contains("Context and Problem Statement"),
            "MADR format ADR should contain 'Context and Problem Statement', got:\n{}",
            adr.content
        );
    }

    #[tokio::test]
    async fn test_create_adr_madr_with_decision_makers() {
        let (client, _tmp) = setup_client(true).await;

        client
            .call_tool_text(
                "create_adr",
                json!({
                    "title": "Use MADR with decision makers",
                    "format": "madr",
                    "decision_makers": ["Alice", "Bob"]
                }),
            )
            .await
            .unwrap();

        let result = client
            .call_tool_text("get_adr", json!({"number": 2}))
            .await
            .unwrap();

        let adr: AdrDetail = serde_json::from_str(&result).unwrap();
        assert!(
            adr.content.contains("Alice"),
            "MADR ADR content should contain 'Alice', got:\n{}",
            adr.content
        );
        assert!(
            adr.content.contains("Bob"),
            "MADR ADR content should contain 'Bob', got:\n{}",
            adr.content
        );
    }

    #[tokio::test]
    async fn test_create_adr_with_tags_ng_mode() {
        let (client, _tmp) = setup_client(true).await;

        client
            .call_tool_text(
                "create_adr",
                json!({
                    "title": "Use Redis for caching",
                    "tags": ["api", "security"]
                }),
            )
            .await
            .unwrap();

        // Verify tag filter works for the newly created ADR
        let result = client
            .call_tool_text("list_adrs", json!({"tag": "api"}))
            .await
            .unwrap();
        let adrs: Vec<AdrSummary> = serde_json::from_str(&result).unwrap();
        assert!(
            adrs.iter().any(|a| a.number == 2),
            "ADR #2 should appear when filtering by tag 'api'"
        );
    }

    #[tokio::test]
    async fn test_create_adr_with_tags_compatible_mode_warns() {
        // setup_client(false) creates a compatible (non-NG) repo
        let (client, _tmp) = setup_client(false).await;

        let result = client
            .call_tool(
                "create_adr",
                json!({
                    "title": "ADR with tags in compat mode",
                    "tags": ["api"]
                }),
            )
            .await
            .unwrap();

        // Must NOT be an error
        assert!(
            !result.is_error,
            "create_adr with tags in compatible mode should warn, not error"
        );

        // Response JSON should include a warnings array with at least one entry
        let text = result.all_text();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        let warnings = value["warnings"].as_array().unwrap();
        assert!(
            !warnings.is_empty(),
            "response should contain at least one warning when tags are given in compatible mode"
        );
    }

    #[tokio::test]
    async fn test_create_adr_madr_variant_bare() {
        // The MADR bare template uses empty YAML fields (decision-makers:, consulted:,
        // informed: with no values), which the current parser cannot round-trip. This
        // test therefore only verifies that create_adr accepts format=madr + variant=bare
        // and succeeds (produces a file at the returned path). A full read-back test is
        // not feasible here until the parser handles null YAML values.
        let (client, _tmp) = setup_client(true).await;

        let result = client
            .call_tool(
                "create_adr",
                json!({
                    "title": "MADR bare variant ADR",
                    "format": "madr",
                    "variant": "bare"
                }),
            )
            .await
            .unwrap();

        assert!(
            !result.is_error,
            "create_adr with format=madr and variant=bare should succeed"
        );

        let text = result.all_text();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["number"], 2, "created ADR should be number 2");
        assert_eq!(
            value["status"], "Proposed",
            "created ADR should be Proposed"
        );
    }

    #[tokio::test]
    async fn test_create_adr_invalid_format() {
        let (client, _tmp) = setup_client(false).await;

        let result = client
            .call_tool(
                "create_adr",
                json!({
                    "title": "Invalid format test",
                    "format": "bogus"
                }),
            )
            .await
            .unwrap();

        assert!(
            result.is_error,
            "create_adr with invalid format should return an error"
        );
    }

    #[tokio::test]
    async fn test_create_adr_invalid_variant() {
        let (client, _tmp) = setup_client(false).await;

        let result = client
            .call_tool(
                "create_adr",
                json!({
                    "title": "Invalid variant test",
                    "variant": "bogus"
                }),
            )
            .await
            .unwrap();

        assert!(
            result.is_error,
            "create_adr with invalid variant should return an error"
        );
    }

    // ========== New tests for #231, #232, #233 ==========

    #[tokio::test]
    async fn test_list_adrs_filter_by_since() {
        let (client, _tmp) = setup_client(false).await;
        // Filter by a far-future date -- should return no ADRs
        let result = client
            .call_tool_text("list_adrs", json!({"since": "2099-01-01"}))
            .await
            .unwrap();
        let adrs: Vec<AdrSummary> = serde_json::from_str(&result).unwrap();
        assert_eq!(adrs.len(), 0, "no ADRs should be on or after 2099-01-01");
    }

    #[tokio::test]
    async fn test_list_adrs_filter_by_until() {
        let (client, _tmp) = setup_client(false).await;
        // Filter by a past date -- the init ADR (today) should not appear
        let result = client
            .call_tool_text("list_adrs", json!({"until": "2000-01-01"}))
            .await
            .unwrap();
        let adrs: Vec<AdrSummary> = serde_json::from_str(&result).unwrap();
        assert_eq!(adrs.len(), 0, "no ADRs should be on or before 2000-01-01");
    }

    #[tokio::test]
    async fn test_list_adrs_filter_by_decider() {
        let (client, _tmp) = setup_client(true).await;
        // Create an ADR with decision_makers via MADR format
        client
            .call_tool_text(
                "create_adr",
                json!({
                    "title": "Use gRPC",
                    "format": "madr",
                    "decision_makers": ["Alice Smith", "Bob Jones"]
                }),
            )
            .await
            .unwrap();

        // Filter by decider "alice" -- should find the new ADR
        let result = client
            .call_tool_text("list_adrs", json!({"decider": "alice"}))
            .await
            .unwrap();
        let adrs: Vec<AdrSummary> = serde_json::from_str(&result).unwrap();
        assert!(
            adrs.iter().any(|a| a.number == 2),
            "should find ADR #2 with decider 'alice'"
        );

        // Filter by decider "charlie" -- should return empty
        let result = client
            .call_tool_text("list_adrs", json!({"decider": "charlie"}))
            .await
            .unwrap();
        let adrs: Vec<AdrSummary> = serde_json::from_str(&result).unwrap();
        assert_eq!(adrs.len(), 0, "no ADRs with decider 'charlie'");
    }

    #[tokio::test]
    async fn test_list_adrs_invalid_since_date() {
        let (client, _tmp) = setup_client(false).await;
        let result = client
            .call_tool("list_adrs", json!({"since": "not-a-date"}))
            .await
            .unwrap();
        assert!(result.is_error, "invalid since date should return an error");
    }

    #[tokio::test]
    async fn test_search_adrs_case_sensitive() {
        let (client, _tmp) = setup_client(false).await;

        client
            .call_tool_text(
                "create_adr",
                json!({
                    "title": "Use PostgreSQL for Database",
                    "context": "PostgreSQL is the chosen database."
                }),
            )
            .await
            .unwrap();

        // Case-insensitive (default) -- should match
        let result = client
            .call_tool_text("search_adrs", json!({"query": "postgresql"}))
            .await
            .unwrap();
        let matches: Vec<serde_json::Value> = serde_json::from_str(&result).unwrap();
        assert!(!matches.is_empty(), "case-insensitive search should match");

        // Case-sensitive, wrong case -- should NOT match
        let result = client
            .call_tool_text(
                "search_adrs",
                json!({"query": "postgresql", "case_sensitive": true}),
            )
            .await
            .unwrap();
        let matches: Vec<serde_json::Value> = serde_json::from_str(&result).unwrap();
        assert!(
            matches.is_empty(),
            "case-sensitive search for 'postgresql' should not match 'PostgreSQL'"
        );

        // Case-sensitive, correct case -- should match
        let result = client
            .call_tool_text(
                "search_adrs",
                json!({"query": "PostgreSQL", "case_sensitive": true}),
            )
            .await
            .unwrap();
        let matches: Vec<serde_json::Value> = serde_json::from_str(&result).unwrap();
        assert!(
            !matches.is_empty(),
            "case-sensitive search for 'PostgreSQL' should match"
        );
    }

    #[tokio::test]
    async fn test_search_adrs_status_filter() {
        let (client, _tmp) = setup_client(false).await;

        // Init ADR is "Accepted", create a proposed one
        client
            .call_tool_text(
                "create_adr",
                json!({"title": "Proposed ADR about databases"}),
            )
            .await
            .unwrap();

        // Search with status=proposed -- should only find the proposed one
        let result = client
            .call_tool_text("search_adrs", json!({"query": "adr", "status": "proposed"}))
            .await
            .unwrap();
        let matches: Vec<serde_json::Value> = serde_json::from_str(&result).unwrap();
        for m in &matches {
            assert_eq!(
                m["status"].as_str().unwrap().to_lowercase(),
                "proposed",
                "all search results should be proposed"
            );
        }
    }

    #[tokio::test]
    async fn test_search_adrs_returns_snippets() {
        let (client, _tmp) = setup_client(false).await;

        client
            .call_tool_text(
                "create_adr",
                json!({
                    "title": "Snippet Test ADR",
                    "context": "We need to evaluate the performance of the system under load.",
                    "decision": "Use a load balancer for better performance.",
                }),
            )
            .await
            .unwrap();

        let result = client
            .call_tool_text("search_adrs", json!({"query": "performance"}))
            .await
            .unwrap();
        let matches: Vec<serde_json::Value> = serde_json::from_str(&result).unwrap();
        assert!(
            !matches.is_empty(),
            "should find ADR with 'performance' in it"
        );

        let first = &matches[0];
        let snippets = first["matches"].as_array().unwrap();
        assert!(
            !snippets.is_empty(),
            "should have at least one match snippet"
        );
        for s in snippets {
            assert!(
                s["section"].is_string(),
                "each snippet should have a section"
            );
            assert!(
                s["snippet"].is_string(),
                "each snippet should have a snippet"
            );
        }
    }

    #[tokio::test]
    async fn test_run_doctor_reports_a_broken_link() {
        let (client, tmp) = setup_client(false).await;
        let path = tmp
            .path()
            .join("doc/adr/0001-record-architecture-decisions.md");
        let content = std::fs::read_to_string(&path).unwrap();
        std::fs::write(
            &path,
            content.replace(
                "Accepted",
                "Accepted\n\nAmends [9. Missing](0009-missing.md)",
            ),
        )
        .unwrap();

        let text = client
            .call_tool_text("run_doctor", json!({}))
            .await
            .unwrap();
        let report: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert!(report["warning_count"].as_u64().unwrap() > 0, "{text}");
        let issues = report["issues"].as_array().unwrap();
        assert!(
            issues
                .iter()
                .any(|i| i["message"].as_str().is_some_and(|m| m.contains('9'))),
            "{text}"
        );
    }

    async fn client_for_root(root: PathBuf) -> McpClient {
        let transport = ChannelTransport::new(build_router(root));
        let client = McpClient::connect(transport).await.unwrap();
        client.initialize("test-client", "1.0.0").await.unwrap();
        client
    }

    #[tokio::test]
    async fn test_init_repository_refuses_a_missing_or_file_root() {
        let temp = tempfile::tempdir().unwrap();
        let client = client_for_root(temp.path().join("missing")).await;
        let result = client
            .call_tool("init_repository", json!({}))
            .await
            .unwrap();
        assert!(result.is_error, "{}", result.all_text());
        assert!(
            result.all_text().contains("Repository root does not exist"),
            "{}",
            result.all_text()
        );

        let file = temp.path().join("file");
        std::fs::write(&file, "").unwrap();
        let client = client_for_root(file).await;
        let result = client
            .call_tool("init_repository", json!({}))
            .await
            .unwrap();
        assert!(result.is_error, "{}", result.all_text());
        assert!(
            result.all_text().contains("not a directory"),
            "{}",
            result.all_text()
        );
    }

    #[tokio::test]
    async fn test_run_doctor_healthy_repo() {
        let (client, _tmp) = setup_client(false).await;
        let result = client
            .call_tool_text("run_doctor", json!({}))
            .await
            .unwrap();

        let report: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert!(report["healthy"].is_boolean());
        assert!(report["issues"].is_array());
        assert!(
            report["config_warnings"].as_array().unwrap().is_empty(),
            "fresh repo should have no config warnings"
        );
        assert_eq!(
            report["error_count"].as_u64().unwrap(),
            0,
            "fresh repo should have no errors"
        );
    }

    #[tokio::test]
    async fn test_list_and_doctor_toml_file_combinations() {
        use adrs_core::{CONFIG_FILE, HIDDEN_CONFIG_FILE, LEGACY_CONFIG_FILE, Repository};

        for ng in [false, true] {
            for (toml, hidden, legacy) in [
                (false, false, false),
                (false, false, true),
                (false, true, false),
                (false, true, true),
                (true, false, false),
                (true, false, true),
                (true, true, false),
                (true, true, true),
            ] {
                let expect_dup = toml && hidden;
                let temp = tempfile::tempdir().unwrap();
                Repository::init(temp.path(), None, ng).unwrap();
                let _ = std::fs::remove_file(temp.path().join(CONFIG_FILE));
                let _ = std::fs::remove_file(temp.path().join(HIDDEN_CONFIG_FILE));
                let _ = std::fs::remove_file(temp.path().join(LEGACY_CONFIG_FILE));
                if toml {
                    std::fs::write(temp.path().join(CONFIG_FILE), "adr_dir = \"doc/adr\"\n")
                        .unwrap();
                }
                if hidden {
                    std::fs::write(
                        temp.path().join(HIDDEN_CONFIG_FILE),
                        "adr_dir = \"doc/adr\"\n",
                    )
                    .unwrap();
                }
                if legacy {
                    std::fs::write(temp.path().join(LEGACY_CONFIG_FILE), "doc/adr\n").unwrap();
                }

                let router = build_router(temp.path().to_path_buf());
                let transport = ChannelTransport::new(router);
                let client = McpClient::connect(transport).await.unwrap();
                client.initialize("test-client", "1.0.0").await.unwrap();

                let listed = client.call_tool_text("list_adrs", json!({})).await.unwrap();
                assert!(
                    listed.contains("number") || listed.contains("["),
                    "list_adrs should succeed for toml={toml} hidden={hidden} legacy={legacy} ng={ng}, got {listed}"
                );

                let result = client
                    .call_tool_text("run_doctor", json!({}))
                    .await
                    .unwrap();
                let report: serde_json::Value = serde_json::from_str(&result).unwrap();
                assert!(
                    report["issues"].is_array(),
                    "run_doctor should return issues for toml={toml} hidden={hidden} legacy={legacy} ng={ng}"
                );
                let warnings = report["config_warnings"].as_array().unwrap();
                let has_dup = warnings.iter().any(|w| {
                    w.as_str().is_some_and(|s| {
                        s.contains("both adrs.toml and .adrs.toml are present; using adrs.toml")
                    })
                });
                assert_eq!(
                    has_dup, expect_dup,
                    "run_doctor config_warnings dual-TOML mismatch for toml={toml} hidden={hidden} legacy={legacy} ng={ng}: {warnings:?}"
                );
            }
        }
    }

    #[tokio::test]
    async fn test_export_adrs_all() {
        let (client, _tmp) = setup_client(false).await;
        let result = client
            .call_tool_text("export_adrs", json!({}))
            .await
            .unwrap();

        let export: serde_json::Value = serde_json::from_str(&result).unwrap();
        let adrs = export["adrs"].as_array().unwrap();
        assert!(
            !adrs.is_empty(),
            "export should contain at least the init ADR"
        );
        assert!(adrs[0]["number"].is_number());
        assert!(adrs[0]["title"].is_string());
    }

    #[tokio::test]
    async fn test_export_adrs_filtered_by_numbers() {
        let (client, _tmp) = setup_client(false).await;

        client
            .call_tool_text("create_adr", json!({"title": "ADR Two"}))
            .await
            .unwrap();
        client
            .call_tool_text("create_adr", json!({"title": "ADR Three"}))
            .await
            .unwrap();

        // Export only ADR #2
        let result = client
            .call_tool_text("export_adrs", json!({"numbers": [2]}))
            .await
            .unwrap();

        let export: serde_json::Value = serde_json::from_str(&result).unwrap();
        let adrs = export["adrs"].as_array().unwrap();
        assert_eq!(adrs.len(), 1, "should export exactly 1 ADR");
        assert_eq!(adrs[0]["number"].as_u64().unwrap(), 2);
    }

    #[tokio::test]
    async fn test_export_adrs_metadata_only() {
        let (client, _tmp) = setup_client(false).await;

        client
            .call_tool_text(
                "create_adr",
                json!({
                    "title": "ADR with content",
                    "context": "Some context here.",
                    "decision": "Some decision here."
                }),
            )
            .await
            .unwrap();

        let result = client
            .call_tool_text("export_adrs", json!({"metadata_only": true}))
            .await
            .unwrap();

        let export: serde_json::Value = serde_json::from_str(&result).unwrap();
        let adrs = export["adrs"].as_array().unwrap();
        // Find ADR #2
        let adr2 = adrs
            .iter()
            .find(|a| a["number"].as_u64() == Some(2))
            .unwrap();
        // context, decision should be absent (null or not present) in metadata_only mode
        assert!(
            adr2.get("context").is_none() || adr2["context"].is_null(),
            "context should be absent in metadata_only mode"
        );
        assert!(
            adr2.get("decision").is_none() || adr2["decision"].is_null(),
            "decision should be absent in metadata_only mode"
        );
    }

    // ========== Empty-state bootstrap tests (#349) ==========

    /// Helper: create an MCP client bound to an existing but *uninitialized*
    /// directory (no `Repository::init` call), mirroring `mcp serve` started at
    /// an unconfigured path.
    async fn setup_uninitialized_client() -> (McpClient, tempfile::TempDir) {
        let temp = tempfile::tempdir().unwrap();
        let router = build_router(temp.path().to_path_buf());
        let transport = ChannelTransport::new(router);
        let client = McpClient::connect(transport).await.unwrap();
        client.initialize("test-client", "1.0.0").await.unwrap();
        (client, temp)
    }

    #[tokio::test]
    async fn test_uninitialized_server_advertises_init_tool() {
        let (client, _tmp) = setup_uninitialized_client().await;
        let tools = client.list_all_tools().await.unwrap();
        assert_eq!(tools.len(), 18, "expected 18 tools, got {}", tools.len());
        let names: Vec<_> = tools.iter().map(|t| t.name.as_str()).collect();
        assert!(
            names.contains(&"init_repository"),
            "init_repository must be available before initialization"
        );
    }

    #[tokio::test]
    async fn test_repository_tools_error_before_init_without_terminating() {
        let (client, _tmp) = setup_uninitialized_client().await;

        // A repository-dependent tool returns a structured error, not a crash.
        let result = client.call_tool("list_adrs", json!({})).await.unwrap();
        assert!(
            result.is_error,
            "list_adrs should error before initialization"
        );

        // The server is still alive and responsive after the failed call.
        client.ping().await.unwrap();

        // And it can still be initialized in the same session.
        let init = client
            .call_tool("init_repository", json!({}))
            .await
            .unwrap();
        assert!(
            !init.is_error,
            "init_repository should succeed on empty dir"
        );
    }

    #[tokio::test]
    async fn test_init_repository_compatible_mode() {
        let (client, temp) = setup_uninitialized_client().await;

        let result = client
            .call_tool_text("init_repository", json!({}))
            .await
            .unwrap();
        let init: serde_json::Value = serde_json::from_str(&result).unwrap();

        assert_eq!(init["mode"], "compatible");
        assert_eq!(init["adr_directory"], "doc/adr");
        assert!(
            init["config_path"].as_str().unwrap().ends_with(".adr-dir"),
            "compatible mode writes .adr-dir, got {}",
            init["config_path"]
        );
        assert!(temp.path().join(".adr-dir").exists());

        // The initial ADR exists and repository tools now work in the same session.
        let initial = init["initial_adr_path"].as_str().unwrap();
        assert!(
            std::path::Path::new(initial).exists(),
            "initial ADR path should exist: {initial}"
        );

        let adrs: Vec<AdrSummary> =
            serde_json::from_str(&client.call_tool_text("list_adrs", json!({})).await.unwrap())
                .unwrap();
        assert_eq!(adrs.len(), 1);
        assert_eq!(adrs[0].number, 1);
    }

    #[tokio::test]
    async fn test_init_repository_nextgen_mode() {
        let (client, temp) = setup_uninitialized_client().await;

        let result = client
            .call_tool_text("init_repository", json!({"nextgen": true}))
            .await
            .unwrap();
        let init: serde_json::Value = serde_json::from_str(&result).unwrap();

        assert_eq!(init["mode"], "nextgen");
        assert!(
            init["config_path"].as_str().unwrap().ends_with("adrs.toml"),
            "nextgen mode writes adrs.toml, got {}",
            init["config_path"]
        );
        assert!(temp.path().join("adrs.toml").exists());

        // get_repository_info agrees the session is now nextgen.
        let info: serde_json::Value = serde_json::from_str(
            &client
                .call_tool_text("get_repository_info", json!({}))
                .await
                .unwrap(),
        )
        .unwrap();
        assert_eq!(info["mode"], "nextgen");
    }

    #[tokio::test]
    async fn test_init_repository_custom_adr_dir() {
        let (client, temp) = setup_uninitialized_client().await;

        let result = client
            .call_tool_text("init_repository", json!({"adr_dir": "docs/decisions"}))
            .await
            .unwrap();
        let init: serde_json::Value = serde_json::from_str(&result).unwrap();

        assert_eq!(init["adr_directory"], "docs/decisions");
        assert!(temp.path().join("docs/decisions").is_dir());
    }

    #[tokio::test]
    async fn test_init_repository_repeat_reuses_existing() {
        let (client, temp) = setup_uninitialized_client().await;

        client
            .call_tool_text("init_repository", json!({}))
            .await
            .unwrap();

        let config_before = std::fs::read_to_string(temp.path().join(".adr-dir")).unwrap();

        // Same as CLI `adrs init`: a second call succeeds and leaves a matching
        // config in place. `nextgen` does not convert `.adr-dir` into `adrs.toml`.
        let repeat = client
            .call_tool_text("init_repository", json!({"nextgen": true}))
            .await
            .unwrap();
        let init: serde_json::Value = serde_json::from_str(&repeat).unwrap();
        assert_eq!(
            std::path::Path::new(init["config_path"].as_str().unwrap())
                .file_name()
                .unwrap()
                .to_string_lossy(),
            ".adr-dir",
            "reuse must report the existing config, got {}",
            init["config_path"]
        );

        assert!(
            !temp.path().join("adrs.toml").exists(),
            "repeat must not write a new config"
        );
        assert_eq!(
            std::fs::read_to_string(temp.path().join(".adr-dir")).unwrap(),
            config_before,
            "repeat must not modify existing config"
        );
    }

    #[tokio::test]
    async fn test_init_repository_reuses_preinitialized() {
        let (client, _tmp) = setup_client(false).await;
        let result = client
            .call_tool_text("init_repository", json!({}))
            .await
            .unwrap();
        let init: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert!(
            init["config_path"].is_string(),
            "init on an existing repository should reuse it, got {result}"
        );
    }

    #[tokio::test]
    async fn test_init_repository_reuses_existing_toml_files() {
        // CLI `init` is idempotent (#358); MCP `init_repository` matches that.
        // A pre-existing `adrs.toml` or `.adrs.toml` is reused with or without
        // nextgen, and the file is left byte-for-byte unchanged.
        for (filename, nextgen) in [
            ("adrs.toml", false),
            ("adrs.toml", true),
            (".adrs.toml", false),
            (".adrs.toml", true),
        ] {
            let temp = tempfile::tempdir().unwrap();
            std::fs::create_dir_all(temp.path().join("doc/adr")).unwrap();
            let original = "adr_dir = \"doc/adr\"\n";
            std::fs::write(temp.path().join(filename), original).unwrap();
            let router = build_router(temp.path().to_path_buf());
            let transport = ChannelTransport::new(router);
            let client = McpClient::connect(transport).await.unwrap();
            client.initialize("test-client", "1.0.0").await.unwrap();

            let result = client
                .call_tool_text("init_repository", json!({ "nextgen": nextgen }))
                .await
                .unwrap();
            let init: serde_json::Value = serde_json::from_str(&result).unwrap();
            let reported = std::path::Path::new(init["config_path"].as_str().unwrap())
                .file_name()
                .unwrap()
                .to_string_lossy();
            assert_eq!(
                reported, filename,
                "{filename} nextgen={nextgen} should report that file, got {}",
                init["config_path"]
            );
            assert_eq!(
                std::fs::read_to_string(temp.path().join(filename)).unwrap(),
                original,
                "{filename} nextgen={nextgen} must not be rewritten"
            );
            assert!(
                !temp.path().join(".adr-dir").exists(),
                "reuse must not write .adr-dir"
            );
            if filename == ".adrs.toml" {
                assert!(
                    !temp.path().join("adrs.toml").exists(),
                    "reuse of .adrs.toml must not write adrs.toml"
                );
            }
        }

        let temp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(temp.path().join("doc/adr")).unwrap();
        std::fs::write(temp.path().join("adrs.toml"), "adr_dir = \"doc/adr\"\n").unwrap();
        std::fs::write(temp.path().join(".adrs.toml"), "adr_dir = \"doc/adr\"\n").unwrap();
        let router = build_router(temp.path().to_path_buf());
        let transport = ChannelTransport::new(router);
        let client = McpClient::connect(transport).await.unwrap();
        client.initialize("test-client", "1.0.0").await.unwrap();
        let result = client
            .call_tool_text("init_repository", json!({}))
            .await
            .unwrap();
        let init: serde_json::Value = serde_json::from_str(&result).unwrap();
        let reported = std::path::Path::new(init["config_path"].as_str().unwrap())
            .file_name()
            .unwrap()
            .to_string_lossy();
        assert_eq!(
            reported, "adrs.toml",
            "both TOML files: reuse should report adrs.toml, got {}",
            init["config_path"]
        );
        assert!(
            temp.path().join(".adrs.toml").exists(),
            "shadowed .adrs.toml must be left in place"
        );
        assert!(!temp.path().join(".adr-dir").exists());
    }

    /// A client whose router registers only the read tools.
    async fn setup_read_only_client() -> (McpClient, tempfile::TempDir) {
        let temp = tempfile::tempdir().unwrap();
        adrs_core::Repository::init(temp.path(), None, false).unwrap();
        let router = build_router_with_access(temp.path().to_path_buf(), true);
        let transport = ChannelTransport::new(router);
        let client = McpClient::connect(transport).await.unwrap();
        client.initialize("test-client", "1.0.0").await.unwrap();
        (client, temp)
    }

    #[tokio::test]
    async fn test_read_only_mode_registers_exactly_the_read_tools() {
        let (client, _tmp) = setup_read_only_client().await;
        let tools = client.list_all_tools().await.unwrap();
        let mut names: Vec<_> = tools.iter().map(|tool| tool.name.as_str()).collect();
        names.sort_unstable();
        assert_eq!(
            names,
            [
                "compare_adrs",
                "export_adrs",
                "get_adr",
                "get_adr_sections",
                "get_related_adrs",
                "get_repository_info",
                "list_adrs",
                "run_doctor",
                "search_adrs",
                "suggest_tags",
                "validate_adr",
            ]
        );
    }

    #[tokio::test]
    async fn test_default_mode_still_registers_every_tool() {
        let (client, _tmp) = setup_client(false).await;
        let tools = client.list_all_tools().await.unwrap();
        assert_eq!(
            tools.len(),
            18,
            "read-only mode must not change the default"
        );
    }

    #[tokio::test]
    async fn test_read_only_mode_write_tools_do_not_exist() {
        // Omitted rather than registered-and-refused, so a client that cannot
        // deny tools locally never sees them at all.
        let (client, _tmp) = setup_read_only_client().await;
        for (tool, args) in [
            ("create_adr", json!({"title": "Must not be created"})),
            ("init_repository", json!({})),
            ("update_status", json!({"number": 1, "status": "accepted"})),
            (
                "bulk_update_status",
                json!({"numbers": [1], "status": "accepted"}),
            ),
        ] {
            let error = client
                .call_tool_text(tool, args)
                .await
                .expect_err("{tool} must not be registered in read-only mode");
            let message = error.to_string().to_lowercase();
            assert!(
                message.contains("unknown tool") || message.contains("not found"),
                "{tool}: expected an unknown-tool error, got: {error}"
            );
        }
    }

    #[tokio::test]
    async fn test_read_only_mode_leaves_the_repository_untouched() {
        let (client, temp) = setup_read_only_client().await;
        let before = std::fs::read_dir(temp.path().join("doc/adr"))
            .unwrap()
            .count();
        let _ = client
            .call_tool_text("create_adr", json!({"title": "Must not be created"}))
            .await;
        let after = std::fs::read_dir(temp.path().join("doc/adr"))
            .unwrap()
            .count();
        assert_eq!(before, after, "read-only mode must not write any ADR");
    }

    #[tokio::test]
    async fn test_read_tools_all_carry_the_read_only_hint() {
        // The `ro` token sets the annotation and decides registration, so a
        // tool surviving read-only mode without the hint means they drifted.
        let (client, _tmp) = setup_read_only_client().await;
        for tool in client.list_all_tools().await.unwrap() {
            assert!(
                tool.annotations.as_ref().is_some_and(|a| a.is_read_only()),
                "{} survived read-only mode without readOnlyHint",
                tool.name
            );
        }
    }

    #[tokio::test]
    async fn test_tool_surface_works_in_a_non_default_adr_dir() {
        // Drives the read and write tools against a nested, non-default
        // directory. All 56 other tool tests run through `setup_client`, which
        // hardcodes `doc/adr`, so nothing here was ever exercised outside the
        // default layout -- the gap that hid the init_repository data loss.
        let adr_dir = "docs/architecture/decisions";
        let (client, temp) = setup_client_with_adr_dir(adr_dir, true).await;
        let dir = temp.path().join(adr_dir);

        let created = client
            .call_tool_text("create_adr", json!({"title": "Use Redis"}))
            .await
            .unwrap();
        let created: serde_json::Value = serde_json::from_str(&created).unwrap();
        let number = created["number"].as_u64().expect("created ADR number") as u32;

        // The file must land in the configured directory, not the default.
        assert!(
            created["path"]
                .as_str()
                .expect("path")
                .contains("docs/architecture/decisions")
                || created["path"]
                    .as_str()
                    .expect("path")
                    .contains("docs\\architecture\\decisions"),
            "created ADR should live in the configured directory, got {}",
            created["path"]
        );
        assert!(
            !temp.path().join("doc/adr").exists(),
            "nothing should create the default directory"
        );

        let before = std::fs::read_dir(&dir).unwrap().count();

        client
            .call_tool_text("create_adr", json!({"title": "Use Postgres"}))
            .await
            .unwrap();
        client
            .call_tool_text(
                "update_status",
                json!({"number": number, "status": "accepted"}),
            )
            .await
            .unwrap();
        client
            .call_tool_text(
                "update_content",
                json!({"number": number, "context": "Traffic grew."}),
            )
            .await
            .unwrap();
        client
            .call_tool_text("update_tags", json!({"number": number, "tags": ["cache"]}))
            .await
            .unwrap();
        client
            .call_tool_text(
                "link_adrs",
                json!({"source": number, "target": number + 1, "link_type": "Relates to"}),
            )
            .await
            .unwrap();

        // Reads must see the writes, in the configured directory.
        let listed = client.call_tool_text("list_adrs", json!({})).await.unwrap();
        let listed: serde_json::Value = serde_json::from_str(&listed).unwrap();
        assert_eq!(
            listed.as_array().map(Vec::len),
            Some(before + 1),
            "list_adrs should see both created ADRs: {listed}"
        );

        let got = client
            .call_tool_text("get_adr", json!({"number": number}))
            .await
            .unwrap();
        assert!(got.contains("Traffic grew."), "update_content not visible");

        let searched = client
            .call_tool_text("search_adrs", json!({"query": "Traffic"}))
            .await
            .unwrap();
        assert!(
            searched.contains(&number.to_string()),
            "search should find the updated ADR: {searched}"
        );

        let related = client
            .call_tool_text("get_related_adrs", json!({"number": number}))
            .await
            .unwrap();
        assert!(
            related.contains(&(number + 1).to_string()),
            "link should be visible: {related}"
        );

        let exported = client
            .call_tool_text("export_adrs", json!({}))
            .await
            .unwrap();
        assert!(exported.contains("Use Redis"), "export missed the ADR");

        let doctor = client
            .call_tool_text("run_doctor", json!({}))
            .await
            .unwrap();
        let doctor: serde_json::Value = serde_json::from_str(&doctor).unwrap();
        assert_eq!(
            doctor["issues"].as_array().map(Vec::len),
            Some(0),
            "a repository in a non-default directory should be healthy: {doctor}"
        );

        let info = client
            .call_tool_text("get_repository_info", json!({}))
            .await
            .unwrap();
        assert!(
            info.contains("decisions"),
            "repository info should report the configured directory: {info}"
        );

        // Still nothing at the default location, after every tool has run.
        assert!(!temp.path().join("doc/adr").exists());
    }

    #[tokio::test]
    async fn test_init_repository_preserves_a_non_default_adr_dir() {
        // With `adr_dir` omitted, init must resolve it from the config already
        // present rather than substituting the `doc/adr` default. Substituting
        // it fails `Repository::init`'s reuse check, and init then deletes the
        // config and re-points the repository at `doc/adr`, orphaning the ADRs.
        //
        // Every other fixture in this file uses the default directory, which is
        // why this path went uncovered.
        for nextgen in [false, true] {
            let temp = tempfile::tempdir().unwrap();
            let original = "adr_dir = \"docs/decisions\"\ndefault_status = \"accepted\"\n";
            std::fs::write(temp.path().join("adrs.toml"), original).unwrap();
            std::fs::create_dir_all(temp.path().join("docs/decisions")).unwrap();
            std::fs::write(
                temp.path().join("docs/decisions/0001-real.md"),
                "# 1. Real\n",
            )
            .unwrap();

            let router = build_router(temp.path().to_path_buf());
            let transport = ChannelTransport::new(router);
            let client = McpClient::connect(transport).await.unwrap();
            client.initialize("test-client", "1.0.0").await.unwrap();
            client
                .call_tool_text("init_repository", json!({ "nextgen": nextgen }))
                .await
                .unwrap();

            assert_eq!(
                std::fs::read_to_string(temp.path().join("adrs.toml")).ok(),
                Some(original.to_string()),
                "nextgen={nextgen}: adrs.toml must survive init untouched"
            );
            assert!(
                !temp.path().join(".adr-dir").exists(),
                "nextgen={nextgen}: init must not re-point the repository at doc/adr"
            );
            assert!(
                !temp.path().join("doc/adr").exists(),
                "nextgen={nextgen}: init must not create the default directory"
            );
        }
    }

    #[tokio::test]
    async fn test_init_repository_preserves_a_legacy_adr_dir_file() {
        // The plain adr-tools layout: `.adr-dir` naming a non-default directory.
        let temp = tempfile::tempdir().unwrap();
        std::fs::write(temp.path().join(".adr-dir"), "docs/adr").unwrap();
        std::fs::create_dir_all(temp.path().join("docs/adr")).unwrap();
        std::fs::write(temp.path().join("docs/adr/0001-real.md"), "# 1. Real\n").unwrap();

        let router = build_router(temp.path().to_path_buf());
        let transport = ChannelTransport::new(router);
        let client = McpClient::connect(transport).await.unwrap();
        client.initialize("test-client", "1.0.0").await.unwrap();
        client
            .call_tool_text("init_repository", json!({}))
            .await
            .unwrap();

        assert_eq!(
            std::fs::read_to_string(temp.path().join(".adr-dir")).unwrap(),
            "docs/adr",
            ".adr-dir must still name the configured directory"
        );
        assert!(
            !temp.path().join("doc/adr").exists(),
            "init must not create the default directory alongside it"
        );
    }

    #[tokio::test]
    async fn test_init_repository_preserves_a_non_default_hidden_toml() {
        // Same guarantee for the `.adrs.toml` name this PR introduced.
        let temp = tempfile::tempdir().unwrap();
        let original = "adr_dir = \"docs/decisions\"\n";
        std::fs::write(temp.path().join(".adrs.toml"), original).unwrap();
        std::fs::create_dir_all(temp.path().join("docs/decisions")).unwrap();

        let router = build_router(temp.path().to_path_buf());
        let transport = ChannelTransport::new(router);
        let client = McpClient::connect(transport).await.unwrap();
        client.initialize("test-client", "1.0.0").await.unwrap();
        client
            .call_tool_text("init_repository", json!({}))
            .await
            .unwrap();

        assert_eq!(
            std::fs::read_to_string(temp.path().join(".adrs.toml")).ok(),
            Some(original.to_string()),
            ".adrs.toml must survive init untouched"
        );
        assert!(!temp.path().join(".adr-dir").exists());
        assert!(!temp.path().join("doc/adr").exists());
    }

    #[tokio::test]
    async fn test_init_repository_rejects_parent_traversal() {
        let (client, temp) = setup_uninitialized_client().await;
        let result = client
            .call_tool("init_repository", json!({"adr_dir": "../escape"}))
            .await
            .unwrap();
        assert!(
            result.is_error,
            "adr_dir escaping the root must be rejected"
        );
        assert!(
            !temp.path().join(".adr-dir").exists(),
            "rejected init must not write config"
        );
    }

    #[tokio::test]
    async fn test_link_adrs_is_idempotent_and_refuses_self_link() {
        let (client, tmp) = setup_client(false).await;
        client
            .call_tool_text("create_adr", json!({"title": "Two"}))
            .await
            .unwrap();

        for _ in 0..2 {
            let result = client
                .call_tool(
                    "link_adrs",
                    json!({"source": 2, "target": 1, "link_type": "amends"}),
                )
                .await
                .unwrap();
            assert!(!result.is_error, "{}", result.all_text());
        }
        let content = std::fs::read_to_string(tmp.path().join("doc/adr/0002-two.md")).unwrap();
        assert_eq!(content.matches("Amends [1.").count(), 1, "{content}");

        let result = client
            .call_tool(
                "link_adrs",
                json!({"source": 2, "target": 2, "link_type": "amends"}),
            )
            .await
            .unwrap();
        assert!(result.is_error);
        assert!(
            result.all_text().contains("itself"),
            "{}",
            result.all_text()
        );
    }

    #[tokio::test]
    async fn test_init_repository_rejects_absolute_adr_dir() {
        // POSIX-style absolute paths ("/etc") and paths with a leading
        // separator ("\\etc") must be rejected on every platform, even where
        // `Path::is_absolute` does not treat them as absolute (Windows).
        for dir in ["/etc/adr", "\\etc\\adr"] {
            let (client, _tmp) = setup_uninitialized_client().await;
            let result = client
                .call_tool("init_repository", json!({ "adr_dir": dir }))
                .await
                .unwrap();
            assert!(result.is_error, "absolute adr_dir must be rejected: {dir}");
        }
    }

    #[tokio::test]
    async fn test_full_session_works_after_init() {
        let (client, _tmp) = setup_uninitialized_client().await;

        client
            .call_tool_text("init_repository", json!({}))
            .await
            .unwrap();

        // Create and read back an ADR without restarting the server.
        let created: serde_json::Value = serde_json::from_str(
            &client
                .call_tool_text("create_adr", json!({"title": "Use PostgreSQL"}))
                .await
                .unwrap(),
        )
        .unwrap();
        assert_eq!(created["number"], 2);

        let adr: AdrDetail = serde_json::from_str(
            &client
                .call_tool_text("get_adr", json!({"number": 2}))
                .await
                .unwrap(),
        )
        .unwrap();
        assert_eq!(adr.title, "Use PostgreSQL");
    }

    #[tokio::test]
    async fn test_update_status_accepts_rejected() {
        let (client, _tmp) = setup_client(false).await;
        client
            .call_tool_text("create_adr", json!({"title": "Use Redis"}))
            .await
            .unwrap();

        let result = client
            .call_tool_text("update_status", json!({"number": 2, "status": "rejected"}))
            .await
            .unwrap();
        let updated: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert_eq!(updated["new_status"], "Rejected");

        let result = client
            .call_tool_text("get_adr", json!({"number": 2}))
            .await
            .unwrap();
        let adr: AdrDetail = serde_json::from_str(&result).unwrap();
        assert_eq!(adr.status, "Rejected");

        let result = client
            .call_tool_text(
                "bulk_update_status",
                json!({"numbers": [1, 2], "status": "REJECTED"}),
            )
            .await
            .unwrap();
        assert!(result.contains("Rejected"), "{result}");
    }

    #[tokio::test]
    async fn test_update_status_error_lists_rejected() {
        let (client, _tmp) = setup_client(false).await;
        let result = client
            .call_tool("update_status", json!({"number": 1, "status": "banana"}))
            .await
            .unwrap();
        assert!(result.is_error);
        assert!(
            result.all_text().contains("rejected"),
            "{}",
            result.all_text()
        );
    }

    #[tokio::test]
    async fn test_create_adr_bad_supersedes_writes_nothing() {
        for ng in [false, true] {
            let (client, tmp) = setup_client(ng).await;
            let result = client
                .call_tool("create_adr", json!({"title": "Orphan", "supersedes": 99}))
                .await
                .unwrap();
            assert!(result.is_error);
            let count = std::fs::read_dir(tmp.path().join("doc/adr"))
                .unwrap()
                .count();
            assert_eq!(count, 1, "failed create must not leave a file behind");
        }
    }

    #[tokio::test]
    async fn test_init_repository_refuses_to_repoint_existing_repo() {
        let (client, tmp) = setup_client(false).await;
        let before = std::fs::read_to_string(tmp.path().join(".adr-dir")).unwrap();

        let result = client
            .call_tool("init_repository", json!({"adr_dir": "other/adr"}))
            .await
            .unwrap();
        assert!(result.is_error, "re-pointing an initialized repo must fail");
        assert!(
            result.all_text().contains("doc/adr"),
            "{}",
            result.all_text()
        );
        assert_eq!(
            std::fs::read_to_string(tmp.path().join(".adr-dir")).unwrap(),
            before
        );
        assert!(!tmp.path().join("other").exists());

        // Same directory is still idempotent.
        let result = client
            .call_tool("init_repository", json!({"adr_dir": "doc/adr"}))
            .await
            .unwrap();
        assert!(!result.is_error, "{}", result.all_text());
    }

    #[tokio::test]
    async fn test_init_repository_warns_on_mode_mismatch() {
        let (client, _tmp) = setup_client(false).await;
        let result = client
            .call_tool_text("init_repository", json!({"nextgen": true}))
            .await
            .unwrap();
        let value: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert_eq!(value["mode"], "compatible");
        assert_eq!(value["warnings"].as_array().unwrap().len(), 1, "{result}");
    }

    #[tokio::test]
    async fn test_update_status_leaving_superseded_takes_effect() {
        for ng in [false, true] {
            let (client, tmp) = setup_client(ng).await;
            client
                .call_tool_text("create_adr", json!({"title": "Old"}))
                .await
                .unwrap();
            client
                .call_tool_text("create_adr", json!({"title": "New", "supersedes": 2}))
                .await
                .unwrap();

            client
                .call_tool_text("update_status", json!({"number": 2, "status": "accepted"}))
                .await
                .unwrap();

            let result = client
                .call_tool_text("get_adr", json!({"number": 2}))
                .await
                .unwrap();
            let adr: AdrDetail = serde_json::from_str(&result).unwrap();
            assert_eq!(adr.status, "Accepted", "ng={ng}");
            let content = std::fs::read_to_string(tmp.path().join("doc/adr/0002-old.md")).unwrap();
            assert!(
                !content.to_lowercase().contains("superseded"),
                "ng={ng}: stale supersession left behind:\n{content}"
            );
        }
    }

    #[tokio::test]
    async fn test_update_status_superseded_by_requires_superseded() {
        let (client, _tmp) = setup_client(false).await;
        client
            .call_tool_text("create_adr", json!({"title": "A"}))
            .await
            .unwrap();
        let result = client
            .call_tool(
                "update_status",
                json!({"number": 1, "status": "accepted", "superseded_by": 2}),
            )
            .await
            .unwrap();
        assert!(result.is_error);
        assert!(result.all_text().contains("superseded_by"));
    }

    #[tokio::test]
    async fn test_section_text_with_heading_is_refused() {
        let (client, tmp) = setup_client(false).await;
        client
            .call_tool_text("create_adr", json!({"title": "A"}))
            .await
            .unwrap();
        let path = tmp.path().join("doc/adr/0002-a.md");
        let before = std::fs::read_to_string(&path).unwrap();

        let result = client
            .call_tool(
                "update_content",
                json!({"number": 2, "decision": "We do it.\n\n## Status\n\nAccepted"}),
            )
            .await
            .unwrap();
        assert!(result.is_error);
        assert!(
            result.all_text().contains("heading"),
            "{}",
            result.all_text()
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), before);

        // Headings inside a code fence and level-3 headings are fine.
        let result = client
            .call_tool(
                "update_content",
                json!({"number": 2, "decision": "### Detail\n\n```md\n## Status\n```"}),
            )
            .await
            .unwrap();
        assert!(!result.is_error, "{}", result.all_text());

        let result = client
            .call_tool(
                "create_adr",
                json!({"title": "B", "context": "# Top\n\ntext"}),
            )
            .await
            .unwrap();
        assert!(result.is_error);
        assert!(!tmp.path().join("doc/adr/0003-b.md").exists());
    }

    #[tokio::test]
    async fn test_create_adr_refuses_empty_or_multiline_title() {
        let (client, tmp) = setup_client(false).await;
        for title in ["", "   ", "Line one\nLine two"] {
            let result = client
                .call_tool("create_adr", json!({"title": title}))
                .await
                .unwrap();
            assert!(result.is_error, "title {title:?} must be refused");
        }
        assert_eq!(
            std::fs::read_dir(tmp.path().join("doc/adr"))
                .unwrap()
                .count(),
            1
        );
    }

    // ========== MADR and custom template content (#437) ==========

    #[tokio::test]
    async fn test_madr_sections_are_not_glued_together() {
        let (client, _tmp) = setup_client(true).await;
        client
            .call_tool_text(
                "create_adr",
                json!({"title": "Pick a database", "format": "madr",
                       "context": "We need storage.", "decision": "Use Postgres.",
                       "consequences": "Ops work."}),
            )
            .await
            .unwrap();

        let text = client
            .call_tool_text("get_adr_sections", json!({"number": 2}))
            .await
            .unwrap();
        let sections: serde_json::Value = serde_json::from_str(&text).unwrap();
        let decision = sections["decision"].as_str().unwrap();
        assert!(
            decision.starts_with("Use Postgres.\n\n### Confirmation"),
            "{decision}"
        );
    }

    #[tokio::test]
    async fn test_create_madr_reports_placeholder_sections() {
        let (client, _tmp) = setup_client(true).await;
        let text = client
            .call_tool_text(
                "create_adr",
                json!({"title": "Pick a database", "format": "madr",
                       "context": "We need storage.", "decision": "Use Postgres."}),
            )
            .await
            .unwrap();
        let response: serde_json::Value = serde_json::from_str(&text).unwrap();
        let warnings = response["warnings"].to_string();
        assert!(warnings.contains("Considered Options"), "{warnings}");
        assert!(warnings.contains("Confirmation"), "{warnings}");
        assert!(
            !warnings.contains("Context and Problem Statement"),
            "{warnings}"
        );
    }

    #[tokio::test]
    async fn test_create_with_custom_template_reports_dropped_fields() {
        let (client, tmp) = setup_client(false).await;
        std::fs::write(
            tmp.path().join("short.md"),
            "# {{ number }}. {{ title }}\n\nDate: {{ date }}\n\n## Status\n\n{{ status }}\n\n## Context\n\n{{ context }}\n\n## Decision\n\n{{ decision }}\n",
        )
        .unwrap();
        let text = client
            .call_tool_text(
                "create_adr",
                json!({"title": "Short", "template": "short.md",
                       "context": "Some context.", "decision": "A decision.",
                       "consequences": "Never written."}),
            )
            .await
            .unwrap();
        let response: serde_json::Value = serde_json::from_str(&text).unwrap();
        let warnings = response["warnings"].to_string();
        assert!(
            warnings.contains("'consequences' was not written"),
            "{warnings}"
        );
        assert!(!warnings.contains("'context'"), "{warnings}");
    }

    #[tokio::test]
    async fn test_validate_adr_reports_lint_issues_like_run_doctor() {
        let (client, _tmp) = setup_client(true).await;
        client
            .call_tool_text(
                "create_adr",
                json!({"title": "Pick a database", "format": "madr", "decision": "Use Postgres."}),
            )
            .await
            .unwrap();

        let text = client
            .call_tool_text("validate_adr", json!({"number": 2}))
            .await
            .unwrap();
        let result: serde_json::Value = serde_json::from_str(&text).unwrap();
        let issues = result["issues"].to_string();
        assert!(issues.contains("[ADR"), "{issues}");
    }

    #[test]
    fn test_keyword_matches_whole_words_and_inflections() {
        assert!(keyword_matches("we use sql here", "sql"));
        assert!(!keyword_matches("we use postgresql here", "sql"));
        assert!(!keyword_matches("restore the backup", "rest"));
        assert!(keyword_matches("a restful api", "rest"));
        assert!(keyword_matches("unit tests run in ci", "test"));
        assert!(!keyword_matches("the latest version", "test"));
        assert!(keyword_matches("blue-green deployment", "deploy"));
        assert!(keyword_matches("set up ci/cd.", "ci/cd"));
        assert!(keyword_matches("sessions are cached", "cache"));
    }

    #[test]
    fn test_tag_analysis_text_drops_placeholders_and_comments() {
        let text = tag_analysis_text(
            "Use Redis\n### Confirmation\n\n{Is there a test? A design review?}\n<!-- design -->\nKeep it.",
        );
        assert!(text.contains("use redis"), "{text}");
        assert!(text.contains("keep it."), "{text}");
        assert!(!text.contains("test"), "{text}");
        assert!(!text.contains("design"), "{text}");
    }

    #[test]
    fn test_placeholder_sections_skips_frontmatter_comments_and_code() {
        let content = "---\ntitle: {x}\n---\n\n## A\n\nfine\n<!-- {comment} -->\n\n## B\n\n```\n{code}\n```\n\n## C\n\n* {option}\n";
        assert_eq!(placeholder_sections(content, &[]), ["C"]);
    }

    #[test]
    fn test_placeholder_sections_skips_supplied_braces_and_multiline_comments() {
        let content = "## Context\n\nGET /users/{id}\n\n## Consequences\n\n<!--\n{example}\n-->\n\n## Options\n\n<!--\n### Hidden\n-->\n* {option}\n\n<!--\n```\n-->\n## Drivers\n\n{driver}\n";
        assert_eq!(
            placeholder_sections(content, &["GET /users/{id}"]),
            ["Options", "Drivers"]
        );
    }

    #[tokio::test]
    async fn test_create_dropped_field_check_matches_whole_lines() {
        let (client, tmp) = setup_client(false).await;
        std::fs::write(
            tmp.path().join("ctx.md"),
            "# {{ number }}. {{ title }}\n\n## Status\n\n{{ status }}\n\n## Context\n\n{{ context }}\n",
        )
        .unwrap();
        let text = client
            .call_tool_text(
                "create_adr",
                json!({"title": "Caching", "template": "ctx.md",
                       "context": "Use Redis for cache.", "decision": "Use Redis"}),
            )
            .await
            .unwrap();
        let warnings =
            serde_json::from_str::<serde_json::Value>(&text).unwrap()["warnings"].to_string();
        assert!(
            warnings.contains("'decision' was not written"),
            "{warnings}"
        );

        let text = client
            .call_tool_text(
                "create_adr",
                json!({"title": "Rationale", "format": "madr",
                       "decision": "### Rationale\nFast."}),
            )
            .await
            .unwrap();
        let warnings =
            serde_json::from_str::<serde_json::Value>(&text).unwrap()["warnings"].to_string();
        assert!(!warnings.contains("was not written"), "{warnings}");

        std::fs::write(
            tmp.path().join("inline.md"),
            "# {{ number }}. {{ title }}\n\n## Status\n\n{{ status }}\n\nDecision: {{ decision }}\n",
        )
        .unwrap();
        let text = client
            .call_tool_text(
                "create_adr",
                json!({"title": "Inline", "template": "inline.md", "decision": "Use Redis."}),
            )
            .await
            .unwrap();
        let warnings =
            serde_json::from_str::<serde_json::Value>(&text).unwrap()["warnings"].to_string();
        assert!(!warnings.contains("was not written"), "{warnings}");

        let text = client
            .call_tool_text(
                "create_adr",
                json!({"title": "Same text", "template": "ctx.md",
                       "context": "Use Redis.", "decision": "Use Redis."}),
            )
            .await
            .unwrap();
        let warnings =
            serde_json::from_str::<serde_json::Value>(&text).unwrap()["warnings"].to_string();
        assert!(
            warnings.contains("'decision' was not written"),
            "{warnings}"
        );
    }

    #[tokio::test]
    async fn test_create_accepts_fields_rendered_on_one_line() {
        let (client, tmp) = setup_client(false).await;
        std::fs::write(
            tmp.path().join("pair.md"),
            "# {{ number }}. {{ title }}\n\n{{ status }}\n\n{{ context }} -> {{ decision }}\n",
        )
        .unwrap();
        let text = client
            .call_tool_text(
                "create_adr",
                json!({"title": "Pair", "template": "pair.md",
                       "context": "Latency", "decision": "Cache"}),
            )
            .await
            .unwrap();
        let warnings =
            serde_json::from_str::<serde_json::Value>(&text).unwrap()["warnings"].to_string();
        assert!(!warnings.contains("was not written"), "{warnings}");
    }

    #[test]
    fn test_placeholder_sections_skips_inline_code() {
        let content = "## Example\n\nUse `GET /users/{id}`.\n\n## Options\n\n* {option}\n";
        assert_eq!(placeholder_sections(content, &[]), ["Options"]);
    }

    #[tokio::test]
    async fn test_create_dropped_field_check_follows_conditionals_and_filters() {
        let (client, tmp) = setup_client(false).await;
        std::fs::write(
            tmp.path().join("cond.md"),
            "# {{ number }}. {{ title }}\n\n{{ status }}\n\n## Decision\n\n{% if context %}{{ decision }}{% endif %}\n",
        )
        .unwrap();
        std::fs::write(
            tmp.path().join("upper.md"),
            "# {{ number }}. {{ title }}\n\n{{ status }}\n\n## Decision\n\n{{ decision | upper }}\n",
        )
        .unwrap();
        for (template, dropped) in [("cond.md", true), ("upper.md", false)] {
            let text = client
                .call_tool_text(
                    "create_adr",
                    json!({"title": template, "template": template, "decision": "Cache"}),
                )
                .await
                .unwrap();
            let warnings =
                serde_json::from_str::<serde_json::Value>(&text).unwrap()["warnings"].to_string();
            assert_eq!(
                warnings.contains("'decision' was not written"),
                dropped,
                "{template}: {warnings}"
            );
        }
    }

    #[test]
    fn test_placeholder_sections_tracks_fence_length() {
        let content = "## Context\n\n````md\n```\n{inside}\n````\n\n## Options\n\n* {option}\n";
        assert_eq!(placeholder_sections(content, &[]), ["Options"]);
    }

    #[tokio::test]
    async fn test_create_reports_field_dropped_even_when_title_matches() {
        let (client, tmp) = setup_client(false).await;
        std::fs::write(
            tmp.path().join("bare.md"),
            "# {{ number }}. {{ title }}\n\n## Status\n\n{{ status }}\n",
        )
        .unwrap();
        let text = client
            .call_tool_text(
                "create_adr",
                json!({"title": "Cache", "template": "bare.md",
                       "decision": "Cache\nUse Redis."}),
            )
            .await
            .unwrap();
        let response: serde_json::Value = serde_json::from_str(&text).unwrap();
        let warnings = response["warnings"].to_string();
        assert!(
            warnings.contains("'decision' was not written"),
            "{warnings}"
        );
    }

    #[tokio::test]
    async fn test_validate_adr_honors_doctor_ignore() {
        let (client, tmp) = setup_client(false).await;
        client
            .call_tool_text(
                "create_adr",
                json!({"title": "Pick a database", "context": "C.", "decision": "D.",
                       "consequences": "E."}),
            )
            .await
            .unwrap();
        let path = tmp.path().join("doc/adr/0002-pick-a-database.md");
        let content = std::fs::read_to_string(&path).unwrap();
        let without_date: String = content
            .lines()
            .filter(|line| !line.starts_with("Date:"))
            .map(|line| format!("{line}\n"))
            .collect();
        std::fs::write(&path, without_date).unwrap();

        let text = client
            .call_tool_text("validate_adr", json!({"number": 2}))
            .await
            .unwrap();
        assert!(text.contains("ADR003"), "{text}");

        std::fs::write(
            tmp.path().join(".adrs.toml"),
            "[doctor]\nignore = [\"ADR003\"]\n",
        )
        .unwrap();
        let text = client
            .call_tool_text("validate_adr", json!({"number": 2}))
            .await
            .unwrap();
        assert!(!text.contains("ADR003"), "{text}");
    }

    // ========== Argument and error checks (#441) ==========

    #[tokio::test]
    async fn test_list_and_search_refuse_an_unknown_status_filter() {
        let (client, _tmp) = setup_client(false).await;
        for (tool, args) in [
            ("list_adrs", json!({"status": "bogus"})),
            ("search_adrs", json!({"query": "record", "status": "bogus"})),
        ] {
            let result = client.call_tool(tool, args).await.unwrap();
            assert!(result.is_error, "{tool}: {}", result.all_text());
            assert!(result.all_text().contains("Unknown status filter 'bogus'"));
        }

        let result = client
            .call_tool("list_adrs", json!({"status": "Accepted"}))
            .await
            .unwrap();
        assert!(!result.is_error, "{}", result.all_text());
    }

    #[tokio::test]
    async fn test_list_accepts_a_custom_status_used_in_the_repository() {
        let (client, tmp) = setup_client(false).await;
        let repo = adrs_core::Repository::open(tmp.path()).unwrap();
        repo.set_status(1, AdrStatus::Custom("Draft".to_string()), None)
            .unwrap();

        let result = client
            .call_tool("list_adrs", json!({"status": "draft"}))
            .await
            .unwrap();
        assert!(!result.is_error, "{}", result.all_text());
        assert!(result.all_text().contains("Record architecture decisions"));
    }

    #[tokio::test]
    async fn test_unknown_arguments_are_refused() {
        let (client, _tmp) = setup_client(false).await;
        let result = client
            .call_tool("get_adr", json!({"number": 1, "bogus": 1}))
            .await
            .unwrap();
        assert!(result.is_error, "{}", result.all_text());
        assert!(result.all_text().contains("bogus"), "{}", result.all_text());
    }

    #[tokio::test]
    async fn test_uninitialized_error_names_the_init_tool() {
        let (client, _tmp) = setup_uninitialized_client().await;
        let result = client.call_tool("list_adrs", json!({})).await.unwrap();
        assert!(result.is_error);
        assert!(
            result.all_text().contains("init_repository"),
            "{}",
            result.all_text()
        );
        // The error must not read as an instruction to initialize on the
        // agent's own: the plugin skill says to ask the user first (#488).
        assert!(
            result.all_text().contains("Ask the user"),
            "{}",
            result.all_text()
        );
    }

    #[tokio::test]
    async fn test_broken_config_above_the_root_is_reported() {
        let temp = tempfile::tempdir().unwrap();
        std::fs::create_dir(temp.path().join(".git")).unwrap();
        std::fs::write(temp.path().join("adrs.toml"), "adr_dir = [unclosed\n").unwrap();
        let sub = temp.path().join("sub");
        std::fs::create_dir(&sub).unwrap();
        let router = build_router(sub);
        let client = McpClient::connect(ChannelTransport::new(router))
            .await
            .unwrap();
        client.initialize("test-client", "1.0.0").await.unwrap();

        let result = client.call_tool("list_adrs", json!({})).await.unwrap();
        assert!(result.is_error);
        assert!(
            result.all_text().contains("could not be loaded"),
            "{}",
            result.all_text()
        );
    }

    #[tokio::test]
    async fn test_edits_refuse_a_duplicated_number() {
        let (client, tmp) = setup_client(false).await;
        let adr_dir = tmp.path().join("doc/adr");
        let original = std::fs::read_dir(&adr_dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .next()
            .unwrap();
        let copy = adr_dir.join("0001-copy.md");
        std::fs::copy(&original, &copy).unwrap();
        let before = (
            std::fs::read_to_string(&original).unwrap(),
            std::fs::read_to_string(&copy).unwrap(),
        );

        for (tool, args) in [
            (
                "update_status",
                json!({"number": 1, "status": "deprecated"}),
            ),
            (
                "bulk_update_status",
                json!({"numbers": [1], "status": "deprecated"}),
            ),
            (
                "update_content",
                json!({"number": 1, "decision": "Changed."}),
            ),
        ] {
            let result = client.call_tool(tool, args).await.unwrap();
            let text = result.all_text();
            assert!(
                text.contains("used by more than one file"),
                "{tool}: {text}"
            );
        }

        let after = (
            std::fs::read_to_string(&original).unwrap(),
            std::fs::read_to_string(&copy).unwrap(),
        );
        assert_eq!(before, after, "a file changed");
    }

    #[tokio::test]
    async fn test_superseded_by_refuses_a_duplicated_number() {
        let (client, tmp) = setup_client(false).await;
        client
            .call_tool_text("create_adr", json!({"title": "Second"}))
            .await
            .unwrap();
        let adr_dir = tmp.path().join("doc/adr");
        std::fs::copy(adr_dir.join("0002-second.md"), adr_dir.join("0002-copy.md")).unwrap();

        for (tool, args) in [
            (
                "update_status",
                json!({"number": 1, "status": "superseded", "superseded_by": 2}),
            ),
            (
                "bulk_update_status",
                json!({"numbers": [1], "status": "superseded", "superseded_by": 2}),
            ),
        ] {
            let result = client.call_tool(tool, args).await.unwrap();
            assert!(
                result.all_text().contains("used by more than one file"),
                "{tool}: {}",
                result.all_text()
            );
        }
        let copy = std::fs::read_to_string(adr_dir.join("0002-copy.md")).unwrap();
        assert!(!copy.contains("Supersedes"), "{copy}");
    }

    #[tokio::test]
    async fn test_links_and_supersession_refuse_a_duplicated_number() {
        let (client, tmp) = setup_client(false).await;
        client
            .call_tool_text("create_adr", json!({"title": "Second"}))
            .await
            .unwrap();
        client
            .call_tool_text(
                "update_status",
                json!({"number": 1, "status": "superseded", "superseded_by": 2}),
            )
            .await
            .unwrap();
        let adr_dir = tmp.path().join("doc/adr");
        std::fs::copy(adr_dir.join("0002-second.md"), adr_dir.join("0002-copy.md")).unwrap();
        let snapshot = || {
            let mut files: Vec<_> = std::fs::read_dir(&adr_dir)
                .unwrap()
                .map(|entry| {
                    let path = entry.unwrap().path();
                    (path.clone(), std::fs::read_to_string(path).unwrap())
                })
                .collect();
            files.sort();
            files
        };
        let before = snapshot();

        for (tool, args) in [
            ("update_status", json!({"number": 1, "status": "accepted"})),
            (
                "bulk_update_status",
                json!({"numbers": [1], "status": "accepted"}),
            ),
            (
                "link_adrs",
                json!({"source": 1, "target": 2, "link_type": "amends"}),
            ),
            ("create_adr", json!({"title": "Third", "supersedes": 2})),
        ] {
            let result = client.call_tool(tool, args).await.unwrap();
            assert!(
                result.all_text().contains("used by more than one file"),
                "{tool}: {}",
                result.all_text()
            );
        }
        assert_eq!(before, snapshot(), "a file changed");
    }

    #[tokio::test]
    async fn test_status_change_tolerates_a_missing_superseding_adr() {
        for (tool, args) in [
            ("update_status", json!({"number": 1, "status": "accepted"})),
            (
                "bulk_update_status",
                json!({"numbers": [1], "status": "accepted"}),
            ),
        ] {
            let (client, tmp) = setup_client(false).await;
            client
                .call_tool_text("create_adr", json!({"title": "Second", "supersedes": 1}))
                .await
                .unwrap();
            let adr_dir = tmp.path().join("doc/adr");
            std::fs::rename(adr_dir.join("0002-second.md"), tmp.path().join("moved.md")).unwrap();

            let result = client.call_tool(tool, args).await.unwrap();
            let text = result.all_text();
            assert!(!result.is_error, "{tool}: {text}");
            if tool == "bulk_update_status" {
                let value: serde_json::Value = serde_json::from_str(&text).unwrap();
                assert_eq!(value["failed"], json!([]), "{text}");
            }
            let adr = Repository::open(tmp.path()).unwrap().get(1).unwrap();
            assert_eq!(adr.status, AdrStatus::Accepted, "{tool}");
        }
    }

    #[tokio::test]
    async fn test_open_repo_explains_a_missing_adr_dir_and_a_parent_repository() {
        let temp = tempfile::tempdir().unwrap();
        std::fs::write(temp.path().join(".adr-dir"), "missing").unwrap();
        let state = AdrState::new(temp.path().to_path_buf(), false);
        let err = state.open_repo().unwrap_err();
        assert!(err.contains("does not exist"), "{err}");

        let temp = tempfile::tempdir().unwrap();
        std::fs::create_dir(temp.path().join(".git")).unwrap();
        adrs_core::Repository::init(temp.path(), None, false).unwrap();
        let sub = temp.path().join("sub");
        std::fs::create_dir(&sub).unwrap();
        let state = AdrState::new(sub.clone(), false);
        let err = state.open_repo().unwrap_err();
        assert!(err.contains("Restart the server"), "{err}");

        let temp = tempfile::tempdir().unwrap();
        std::fs::write(temp.path().join("file"), "").unwrap();
        std::fs::write(temp.path().join(".adr-dir"), "file").unwrap();
        let err = AdrState::new(temp.path().to_path_buf(), false)
            .open_repo()
            .unwrap_err();
        assert!(err.contains("is not a directory"), "{err}");

        let temp = tempfile::tempdir().unwrap();
        std::fs::create_dir(temp.path().join(".git")).unwrap();
        let err = AdrState::new(temp.path().join("missing"), false)
            .open_repo()
            .unwrap_err();
        assert!(err.contains("the directory does not exist"), "{err}");
    }

    #[tokio::test]
    async fn test_bulk_update_reports_a_missing_superseded_by_per_adr() {
        let (client, _tmp) = setup_client(false).await;
        let text = client
            .call_tool_text(
                "bulk_update_status",
                json!({"numbers": [1, 99], "status": "superseded", "superseded_by": 42}),
            )
            .await
            .unwrap();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["failed"].as_array().unwrap().len(), 2, "{text}");
    }

    #[tokio::test]
    async fn test_edits_count_an_unparseable_file_as_a_claim_on_the_number() {
        let (client, tmp) = setup_client(false).await;
        let adr_dir = tmp.path().join("doc/adr");
        std::fs::write(adr_dir.join("0001-copy.md"), [0xff, 0xfe]).unwrap();
        let result = client
            .call_tool(
                "update_status",
                json!({"number": 1, "status": "deprecated"}),
            )
            .await
            .unwrap();
        assert!(
            result.all_text().contains("used by more than one file"),
            "{}",
            result.all_text()
        );
    }

    #[tokio::test]
    async fn test_tools_without_parameters_refuse_unknown_arguments() {
        let (client, _tmp) = setup_client(false).await;
        for tool in ["get_repository_info", "run_doctor"] {
            let result = client.call_tool(tool, json!({"bogus": 1})).await.unwrap();
            assert!(result.is_error, "{tool}: {}", result.all_text());
            let result = client.call_tool(tool, json!({})).await.unwrap();
            assert!(!result.is_error, "{tool}: {}", result.all_text());
        }
    }

    #[tokio::test]
    async fn test_status_filter_matches_spelling_and_case_variants() {
        let (client, tmp) = setup_client(true).await;
        client
            .call_tool_text("create_adr", json!({"title": "Second"}))
            .await
            .unwrap();
        let repo = adrs_core::Repository::open(tmp.path()).unwrap();
        repo.set_status(1, AdrStatus::Superseded, Some(2)).unwrap();
        repo.set_status(2, AdrStatus::Custom("Ébauche".to_string()), None)
            .unwrap();

        for (filter, title) in [
            ("superceded", "Record architecture decisions"),
            ("ébauche", "Second"),
        ] {
            let result = client
                .call_tool("list_adrs", json!({"status": filter}))
                .await
                .unwrap();
            assert!(!result.is_error, "{filter}: {}", result.all_text());
            assert!(
                result.all_text().contains(title),
                "{filter}: {}",
                result.all_text()
            );
        }
    }

    #[tokio::test]
    async fn test_read_only_error_does_not_suggest_init_repository() {
        let temp = tempfile::tempdir().unwrap();
        let router = build_router_with_access(temp.path().to_path_buf(), true);
        let client = McpClient::connect(ChannelTransport::new(router))
            .await
            .unwrap();
        client.initialize("test-client", "1.0.0").await.unwrap();

        let result = client.call_tool("list_adrs", json!({})).await.unwrap();
        assert!(result.is_error);
        assert!(
            result.all_text().contains("read-only"),
            "{}",
            result.all_text()
        );
        assert!(
            !result.all_text().contains("init_repository"),
            "{}",
            result.all_text()
        );
    }
}
