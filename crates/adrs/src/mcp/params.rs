//! MCP tool parameter types.

use anyhow::Result;
use serde::Deserialize;
use std::path::PathBuf;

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

    /// Skip this many results (default 0)
    #[schemars(
        description = "Skip this many results before returning any (optional, default 0). Use with limit to page."
    )]
    pub offset: Option<u32>,

    /// Return at most this many results
    #[schemars(
        description = "Return at most this many results (optional, default 50). The response's next_offset fetches the next page."
    )]
    pub limit: Option<u32>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListTemplatesParams {
    /// Built-in template to show
    #[schemars(
        description = "Built-in template whose text to include (optional). Leave out to list the templates only.",
        extend("enum" = ["nygard", "madr", null])
    )]
    pub format: Option<String>,

    /// Variant of that template
    #[schemars(
        description = "Variant of the template given in format (optional, default 'full').",
        extend("enum" = ["full", "minimal", "bare", "bare-minimal", null])
    )]
    pub variant: Option<String>,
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

    /// Skip this many results (default 0)
    #[schemars(
        description = "Skip this many results before returning any (optional, default 0). Use with limit to page."
    )]
    pub offset: Option<u32>,

    /// Return at most this many results
    #[schemars(
        description = "Return at most this many results (optional, default 50). The response's next_offset fetches the next page."
    )]
    pub limit: Option<u32>,
}

/// Arguments of `run_doctor`. All optional, and missing or `null`
/// arguments are accepted as `{}`, as they were before it took any.
#[derive(Debug, Default)]
pub struct RunDoctorParams(pub(super) RunDoctorFields);

impl schemars::JsonSchema for RunDoctorParams {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        RunDoctorFields::schema_name()
    }

    fn inline_schema() -> bool {
        true
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        RunDoctorFields::json_schema(generator)
    }
}

impl<'de> Deserialize<'de> for RunDoctorParams {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Self(
            Option::<RunDoctorFields>::deserialize(deserializer)?.unwrap_or_default(),
        ))
    }
}

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunDoctorFields {
    /// Only report issues at or above this severity
    #[schemars(
        description = "Only list issues at or above this severity: 'error', 'warning' or 'info' (optional; all when omitted). Counts still cover every issue.",
        extend("enum" = ["error", "warning", "info", null])
    )]
    pub severity: Option<String>,

    /// Skip this many issues (default 0)
    #[schemars(
        description = "Skip this many issues before listing any (optional, default 0). Use with limit to page."
    )]
    pub offset: Option<u32>,

    /// List at most this many issues
    #[schemars(
        description = "List at most this many issues (optional, default 50). Counts still cover every issue; next_offset fetches the next page."
    )]
    pub limit: Option<u32>,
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

    /// Status instead of the configured default
    #[schemars(
        description = "Status for the new ADR, instead of the configured default status (optional). Leave it out unless the user chose a status; acceptance is normally a human's call.",
        extend("enum" = ["proposed", "accepted", "deprecated", "rejected", null])
    )]
    pub status: Option<String>,

    /// A link to another existing ADR
    #[schemars(
        description = "Link the new ADR to an existing one (optional); the reverse link is written on the target. Use supersedes, not this, to replace a decision."
    )]
    pub link: Option<NewAdrLinkParam>,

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
        description = "People who made the decision (optional, most useful with MADR format). Need NextGen mode."
    )]
    pub decision_makers: Option<Vec<String>>,

    /// Consulted people for MADR format
    #[schemars(
        description = "People consulted for input (optional, most useful with MADR format). Need NextGen mode."
    )]
    pub consulted: Option<Vec<String>>,

    /// Informed people for MADR format
    #[schemars(
        description = "People kept informed (optional, most useful with MADR format). Need NextGen mode."
    )]
    pub informed: Option<Vec<String>>,

    /// Tags for categorization (NextGen mode only)
    #[schemars(
        description = "Tags for categorization. Need NextGen mode; refused in compatible mode."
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

/// A link from a new ADR to an existing one.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NewAdrLinkParam {
    /// Target ADR number
    #[schemars(description = "The existing ADR to link to")]
    pub target: u32,

    /// Link type, as seen from the new ADR
    #[schemars(
        description = "Link type from the new ADR: amends, amended-by, or relates-to",
        extend("enum" = ["amends", "amended-by", "relates-to"])
    )]
    pub link_type: String,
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
pub(super) struct MadrSectionArgs {
    pub(super) decision_drivers: Option<Vec<String>>,
    pub(super) considered_options: Option<Vec<ConsideredOptionParam>>,
    pub(super) confirmation: Option<String>,
    pub(super) more_information: Option<String>,
}

impl MadrSectionArgs {
    pub(super) fn is_empty(&self) -> bool {
        self.decision_drivers.is_none()
            && self.considered_options.is_none()
            && self.confirmation.is_none()
            && self.more_information.is_none()
    }

    /// Whether any section other than Considered Options' title list is set,
    /// which the minimal MADR variants have no heading for.
    pub(super) fn needs_full_variant(&self) -> bool {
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
    pub(super) fn apply(&self, patch: &mut adrs_core::BodySectionPatch) -> Result<(), String> {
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
    pub(super) fn supplied_text(&self) -> String {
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
    pub(super) fn render(&self) -> String {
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

    /// New title
    #[schemars(
        description = "New title (optional). Rewrites the heading and frontmatter title, renames the file when the title's slug changes, and updates links to it in other ADRs."
    )]
    pub title: Option<String>,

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
