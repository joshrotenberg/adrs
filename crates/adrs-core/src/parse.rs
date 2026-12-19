//! ADR parsing - supports both legacy markdown and YAML frontmatter formats.

use crate::{Adr, AdrLink, AdrStatus, Error, LinkKind, Result};
use pulldown_cmark::{Event, HeadingLevel, Parser as MdParser, Tag, TagEnd};
use regex::Regex;
use std::path::Path;
use std::sync::LazyLock;
use time::format_description::well_known::Iso8601;
use time::{Date, Month, OffsetDateTime};

/// Regex for parsing legacy status links like "Supersedes [1. Title](0001-title.md)".
///
/// The kind may contain hyphens, as in `superseded-by` or a custom kind such as
/// `depends-on` (#460), but must start with a word character, so a Markdown
/// list item (`- [1. Title](0001-title.md)`) is not read as a link.
///
/// The title may hold brackets, as in `Use [RFC] format` or `Use [ as a
/// delimiter`, and the filename parentheses, as in `0002-two(v2).md`. Groups:
/// 1 kind, 2 number, 3 title, 4 file number, 5 rest of the filename. Use
/// [`link_captures`], which refuses a match that spans two links.
static LINK_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(\w[\w\s-]*)\s+\[(\d+)\.\s+(.+)\]\((\d{4})-(.+)\.md\)$").unwrap()
});

/// The start of a second ADR link, `[N. `, inside a captured title.
static NESTED_LINK_REGEX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[\d+\.\s").unwrap());

/// Match a legacy status link, as [`LINK_REGEX`] does, but only when the line
/// holds a single ADR link: a title that contains the start of another
/// (`[N. `), or a filename that contains `](`, means the match spans two
/// links. Other brackets and parentheses in a title, as in
/// `Use handlers[i](x)`, are kept.
pub(crate) fn link_captures(line: &str) -> Option<regex::Captures<'_>> {
    let caps = LINK_REGEX.captures(line)?;
    let spans_links = NESTED_LINK_REGEX.is_match(&caps[3]) || caps[5].contains("](");
    (!spans_links).then_some(caps)
}

/// Regex for extracting ADR number from filename.
static NUMBER_REGEX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\d{4})-.*\.md$").unwrap());

/// Map a markdown H2 heading (normalized to lowercase) to a canonical ADR body field.
///
/// Recognizes section names from the two supported on-disk formats:
/// - **Nygard/adr-tools** — `Context`, `Decision`, `Consequences` (Michael Nygard's
///   layout, as implemented by [adr-tools](https://github.com/npryce/adr-tools))
/// - **MADR 4.0.0** — `Context and Problem Statement`, `Decision Outcome`, and
///   `Consequences` when present as a top-level H2
///
/// This function only classifies H2 headings. `### Consequences`, the MADR 4.0.0
/// H3 that appears under `## Decision Outcome` / `## Decision`, is handled as a
/// narrow exception in [`Parser::parse_sections`] and
/// [`Parser::extract_sections_raw`], using this same mapping to recognize the H3's
/// title so both paths stay in sync (see issue #338).
pub(crate) fn canonical_section_field(section: &str) -> Option<&'static str> {
    match section.trim().to_lowercase().as_str() {
        "context" | "context and problem statement" => Some("context"),
        "decision" | "decision outcome" => Some("decision"),
        "consequences" => Some("consequences"),
        _ => None,
    }
}

/// Parser for ADR files.
#[derive(Debug, Default)]
pub struct Parser {
    _private: (),
}

impl Parser {
    /// Create a new parser.
    pub fn new() -> Self {
        Self::default()
    }

    /// Parse an ADR from a file.
    pub fn parse_file(&self, path: &Path) -> Result<Adr> {
        let content = std::fs::read_to_string(path)?;
        let mut adr = self.parse(&content)?;

        // Extract number from filename if not in frontmatter
        if adr.number == 0 {
            adr.number = extract_number_from_path(path)?;
        }

        adr.path = Some(path.to_path_buf());
        Ok(adr)
    }

    /// Parse an ADR from a string.
    pub fn parse(&self, content: &str) -> Result<Adr> {
        // Normalize CRLF line endings for parsing only. This is read-side
        // tolerance: the normalized copy is local to this call and is never
        // written back anywhere, so on-disk files keep whatever line endings
        // they already have.
        let normalized;
        let content: &str = if content.contains("\r\n") {
            normalized = content.replace("\r\n", "\n");
            &normalized
        } else {
            content
        };

        // Check for YAML frontmatter
        if content.starts_with("---\n") {
            self.parse_frontmatter(content)
        } else {
            self.parse_legacy(content)
        }
    }

    /// Parse ADR with YAML frontmatter.
    fn parse_frontmatter(&self, content: &str) -> Result<Adr> {
        let parts: Vec<&str> = content.splitn(3, "---\n").collect();
        if parts.len() < 3 {
            return Err(Error::InvalidFormat {
                path: Default::default(),
                reason: "Invalid frontmatter format".into(),
            });
        }

        let yaml = parts[1];
        let body = parts[2];

        // Parse frontmatter
        let mut adr: Adr = serde_norway::from_str(yaml)?;

        // If title is missing from frontmatter, try to extract from body H1
        if adr.title.is_empty()
            && let Some((num, title)) = extract_h1_title(body)
        {
            adr.title = title;
            if adr.number == 0 {
                adr.number = num;
            }
        }

        // Parse body sections (Nygard/adr-tools and MADR 4.0.0 heading aliases)
        let sections = self.parse_sections(body);
        for (key, value) in &sections {
            match canonical_section_field(key) {
                Some("context") => adr.context = value.clone(),
                Some("decision") => adr.decision = value.clone(),
                Some("consequences") => adr.consequences = value.clone(),
                _ => {}
            }
        }

        Ok(adr)
    }

    /// Parse legacy markdown format (adr-tools compatible).
    fn parse_legacy(&self, content: &str) -> Result<Adr> {
        let mut adr = Adr::new(0, "");

        // Use a simpler approach: split by H2 sections and parse each
        let sections = self.extract_sections_raw(content);

        // Parse H1 title
        if let Some((num, title)) = extract_h1_title(content) {
            adr.number = num;
            adr.title = title;
        }

        // Parse the `Date:` line from the preamble (between the H1 and the
        // first `## ` section), if present. `Adr::new` already defaulted
        // `adr.date` to today, so an absent or unparseable line is a no-op.
        if let Some(date) = extract_legacy_date(content) {
            adr.date = date;
        }

        // Apply sections
        for (name, content) in &sections {
            self.apply_section(&mut adr, name, content);
        }

        Ok(adr)
    }

    /// Extract sections from raw markdown text.
    ///
    /// `## ` headings are the section boundaries. As a narrow exception for MADR
    /// 4.0.0 documents that have no YAML frontmatter (e.g. the bare-minimal
    /// template), a `### ` heading whose title canonically maps to `consequences`
    /// and appears while the enclosing `## ` section maps to `decision` starts its
    /// own `consequences` entry instead of continuing to accumulate into
    /// `decision`. Any other H3 (e.g. `### Confirmation`) is not specially
    /// recognized; its raw line and body stay part of the enclosing section's
    /// text, matching the pre-existing behavior for every heading below H2. See
    /// [`Self::parse_sections`] for the YAML-frontmatter-body equivalent.
    fn extract_sections_raw(&self, content: &str) -> Vec<(String, String)> {
        let mut sections = Vec::new();
        let mut current_section: Option<String> = None;
        let mut current_field: Option<&'static str> = None;
        let mut section_content = String::new();

        // MADR `### Consequences` nested under the decision `## ` section.
        let mut consequences_content = String::new();
        let mut has_consequences_subsection = false;
        let mut in_consequences = false;

        for line in content.lines() {
            if line.starts_with("## ") {
                // Save previous section
                if let Some(ref name) = current_section {
                    sections.push((name.clone(), section_content.trim().to_string()));
                }
                if has_consequences_subsection {
                    sections.push((
                        "consequences".to_string(),
                        consequences_content.trim().to_string(),
                    ));
                }
                current_section = Some(line.trim_start_matches("## ").trim().to_lowercase());
                current_field = canonical_section_field(current_section.as_deref().unwrap_or(""));
                section_content.clear();
                consequences_content.clear();
                has_consequences_subsection = false;
                in_consequences = false;
            } else if line.starts_with("### ") {
                let heading = line.trim_start_matches("### ").trim();
                // A new H3 always ends a prior Consequences subsection; only
                // divert into `consequences` when this H3 itself starts one.
                in_consequences = current_field == Some("decision")
                    && canonical_section_field(heading) == Some("consequences");
                if in_consequences {
                    has_consequences_subsection = true;
                } else if current_section.is_some() {
                    section_content.push_str(line);
                    section_content.push('\n');
                }
            } else if in_consequences {
                consequences_content.push_str(line);
                consequences_content.push('\n');
            } else if current_section.is_some() {
                section_content.push_str(line);
                section_content.push('\n');
            }
        }

        // Save final section
        if let Some(ref name) = current_section {
            sections.push((name.clone(), section_content.trim().to_string()));
        }
        if has_consequences_subsection {
            sections.push((
                "consequences".to_string(),
                consequences_content.trim().to_string(),
            ));
        }

        sections
    }

    /// Apply a parsed section to the ADR.
    fn apply_section(&self, adr: &mut Adr, section: &str, content: &str) {
        let content = content.trim().to_string();
        if section == "status" {
            self.parse_status_section(adr, &content);
            return;
        }
        match canonical_section_field(section) {
            Some("context") => adr.context = content,
            Some("decision") => adr.decision = content,
            Some("consequences") => adr.consequences = content,
            _ => {}
        }
    }

    /// Parse the status section for status and links.
    ///
    /// The first line that opens with a status keyword wins. Prose under the
    /// status is common (`Accepted. Amended by ...`), and a later line that
    /// happens to begin with a keyword must not silently redefine the status
    /// -- which line that is depends only on where the paragraph wraps.
    ///
    /// A `Superseded by` link still forces `Superseded` regardless, because
    /// adr-tools does not always update the keyword when it adds the link.
    fn parse_status_section(&self, adr: &mut Adr, content: &str) {
        let mut status_from_keyword = false;
        // A custom status as `set_status` writes it: the first paragraph,
        // when it is a single line that is not a link or list item.
        let first_line = single_line_first_paragraph(content).filter(|l| is_custom_status_line(l));

        for line in content.lines() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }

            // Read the keyword before the link check, so a status sharing a
            // line with a link (`Accepted. Amended by [1. T](0001-t.md)`) is
            // still seen.
            if !status_from_keyword && let Some(status) = leading_status_keyword(line) {
                adr.status = status;
                status_from_keyword = true;
            }

            // Check for link pattern: "Supersedes [1. Title](0001-title.md)"
            if let Some(caps) = link_captures(line) {
                let kind_str = caps.get(1).map(|m| m.as_str()).unwrap_or("");
                let target: u32 = caps
                    .get(2)
                    .and_then(|m| m.as_str().parse().ok())
                    .unwrap_or(0);

                if target > 0 {
                    let kind: LinkKind = kind_str.trim().parse().unwrap_or(LinkKind::RelatesTo);

                    // If this is a "Superseded by" link, set status to Superseded
                    // (adr-tools doesn't always have a separate status line)
                    if matches!(kind, LinkKind::SupersededBy) {
                        adr.status = AdrStatus::Superseded;
                    }

                    adr.links.push(AdrLink::new(target, kind));
                }
            }
        }

        // No known keyword: a custom status reads back as itself, unless a
        // superseded-by link already decided the status.
        if !status_from_keyword
            && !matches!(adr.status, AdrStatus::Superseded)
            && let Some(line) = first_line
        {
            adr.status = AdrStatus::Custom(line.to_string());
        }
    }

    /// Parse markdown sections into a map.
    ///
    /// H2 headings are the top-level section boundaries. As a narrow exception
    /// for MADR 4.0.0 documents, an H3 heading whose title canonically maps to
    /// `consequences` and appears directly under the H2 that maps to `decision`
    /// (`## Decision` / `## Decision Outcome`) starts its own `consequences`
    /// entry instead of continuing to accumulate into `decision`. Any other H3
    /// (e.g. `### Confirmation`) is not specially recognized: its heading text
    /// and body continue to fold into the enclosing H2's text, matching the
    /// pre-existing behavior for every heading level other than H2. Because this
    /// walks pulldown-cmark's event stream rather than scanning lines, fenced
    /// code blocks containing heading-lookalike text are never mistaken for real
    /// boundaries (see [`Self::extract_sections_raw`] for the no-frontmatter
    /// equivalent of the H3 exception, and issue #338 for the bug this closes).
    fn parse_sections(&self, content: &str) -> std::collections::HashMap<String, String> {
        let mut sections = std::collections::HashMap::new();
        let mut current_section: Option<String> = None;
        let mut current_field: Option<&'static str> = None;
        let mut section_content = String::new();

        // MADR `### Consequences` nested under the decision H2. `Some` once such
        // a subsection has been opened; further text is only routed here while
        // `in_consequences` is true.
        let mut consequences_content: Option<String> = None;
        let mut in_consequences = false;

        // Heading title currently being captured (any level), and the level it
        // belongs to. Buffered rather than applied event-by-event so a `### `
        // heading's title can be inspected in full before deciding whether it
        // starts a Consequences subsection or folds into the enclosing text.
        let mut heading_level: Option<HeadingLevel> = None;
        let mut heading_text = String::new();

        // Active list markers, one entry per nesting level. `None` is a bullet
        // list; `Some(n)` is an ordered list whose next item number is `n`.
        // pulldown-cmark emits no SoftBreak between sibling items, so each
        // `Start(Item)` re-emits a separator and marker to keep list items from
        // concatenating into one run of text.
        let mut list_stack: Vec<Option<u64>> = Vec::new();

        let parser = MdParser::new(content);

        for event in parser {
            match event {
                Event::Start(Tag::Heading { level, .. }) => match level {
                    HeadingLevel::H2 => {
                        if let Some(text) = consequences_content.take() {
                            sections.insert("consequences".to_string(), text.trim().to_string());
                        }
                        if let Some(ref section) = current_section {
                            sections.insert(section.clone(), section_content.trim().to_string());
                        }
                        section_content.clear();
                        current_field = None;
                        in_consequences = false;
                        heading_level = Some(HeadingLevel::H2);
                        heading_text.clear();
                    }
                    HeadingLevel::H3 => {
                        // A new H3 always ends a prior Consequences subsection;
                        // only this H3 itself (checked at its End event) can
                        // open a new one.
                        in_consequences = false;
                        heading_level = Some(HeadingLevel::H3);
                        heading_text.clear();
                    }
                    _ => {}
                },
                Event::End(TagEnd::Heading(level)) => match level {
                    HeadingLevel::H2 => {
                        current_section = Some(heading_text.trim().to_lowercase());
                        current_field = canonical_section_field(&heading_text);
                        heading_level = None;
                    }
                    HeadingLevel::H3 => {
                        if current_field == Some("decision")
                            && canonical_section_field(&heading_text) == Some("consequences")
                        {
                            in_consequences = true;
                            consequences_content.get_or_insert_with(String::new);
                        } else {
                            // Keep a folded H3 (MADR `### Confirmation`) as a
                            // heading of its own instead of gluing its title to
                            // the text around it (#437).
                            push_block_break(&mut section_content);
                            section_content.push_str("### ");
                            section_content.push_str(heading_text.trim());
                            section_content.push_str("\n\n");
                        }
                        heading_level = None;
                    }
                    _ => {
                        heading_level = None;
                    }
                },
                Event::Text(text) => {
                    if heading_level.is_some() {
                        heading_text.push_str(&text);
                    } else if in_consequences {
                        consequences_content
                            .get_or_insert_with(String::new)
                            .push_str(&text);
                    } else {
                        section_content.push_str(&text);
                    }
                }
                Event::SoftBreak | Event::HardBreak if heading_level.is_none() => {
                    if in_consequences {
                        consequences_content
                            .get_or_insert_with(String::new)
                            .push('\n');
                    } else {
                        section_content.push('\n');
                    }
                }
                // Separate paragraphs, so two paragraphs do not run together.
                Event::End(TagEnd::Paragraph) if heading_level.is_none() => {
                    if in_consequences {
                        push_block_break(consequences_content.get_or_insert_with(String::new));
                    } else {
                        push_block_break(&mut section_content);
                    }
                }
                Event::Start(Tag::List(first)) => list_stack.push(first),
                Event::End(TagEnd::List(_)) => {
                    list_stack.pop();
                    // A tight list's last item ends without a paragraph
                    // end, so end the whole list as a block.
                    if list_stack.is_empty() && heading_level.is_none() {
                        if in_consequences {
                            push_block_break(consequences_content.get_or_insert_with(String::new));
                        } else {
                            push_block_break(&mut section_content);
                        }
                    }
                }
                Event::Start(Tag::Item) if heading_level.is_none() => {
                    let marker = match list_stack.last_mut() {
                        Some(Some(n)) => {
                            let m = format!("{n}. ");
                            *n += 1;
                            m
                        }
                        _ => "- ".to_string(),
                    };
                    let buf = if in_consequences {
                        consequences_content.get_or_insert_with(String::new)
                    } else {
                        &mut section_content
                    };
                    if !buf.is_empty() && !buf.ends_with('\n') {
                        buf.push('\n');
                    }
                    buf.push_str(&marker);
                }
                _ => {}
            }
        }

        if let Some(text) = consequences_content.take() {
            sections.insert("consequences".to_string(), text.trim().to_string());
        }
        if let Some(ref section) = current_section {
            sections.insert(section.clone(), section_content.trim().to_string());
        }

        sections
    }
}

/// End the current block of section text with a blank line, once.
fn push_block_break(buf: &mut String) {
    if buf.is_empty() || buf.ends_with("\n\n") {
        return;
    }
    if !buf.ends_with('\n') {
        buf.push('\n');
    }
    buf.push('\n');
}

/// Extract a title from the first H1 heading in markdown content.
///
/// Returns `(number, title)` where number is extracted from patterns like `# 1. Title`,
/// or `0` if the H1 has no number prefix.
fn extract_h1_title(content: &str) -> Option<(u32, String)> {
    let title_line = content.lines().find(|l| l.starts_with("# "))?;
    let title_str = title_line.trim_start_matches("# ").trim();
    if title_str.is_empty() {
        return None;
    }
    if let Some((num, title)) = parse_numbered_title(title_str) {
        Some((num, title))
    } else {
        Some((0, title_str.to_string()))
    }
}

/// Extract the date from a Nygard-style `Date: YYYY-MM-DD` line.
///
/// Only lines in the preamble before the ADR's first `## ` section heading
/// are considered, so a `Date:` mentioned later in the document (e.g. in
/// prose) is not mistaken for the ADR's date. Returns `None` if no such line
/// exists or its value does not parse as an ISO 8601 date, in which case the
/// caller should keep the default (today).
fn extract_legacy_date(content: &str) -> Option<Date> {
    for line in content.lines() {
        if line.starts_with("## ") {
            break;
        }
        if let Some(rest) = line.trim().strip_prefix("Date:") {
            return Date::parse(rest.trim(), &Iso8601::DATE).ok();
        }
    }
    None
}

/// Parse a numbered title like "1. Use Rust" into (1, "Use Rust").
fn parse_numbered_title(title: &str) -> Option<(u32, String)> {
    let parts: Vec<&str> = title.splitn(2, ". ").collect();
    if parts.len() == 2
        && let Ok(num) = parts[0].parse::<u32>()
    {
        return Some((num, parts[1].to_string()));
    }
    None
}

/// Extract ADR number from a file path.
fn extract_number_from_path(path: &Path) -> Result<u32> {
    let filename =
        path.file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| Error::InvalidFormat {
                path: path.to_path_buf(),
                reason: "Invalid filename".into(),
            })?;

    NUMBER_REGEX
        .captures(filename)
        .and_then(|caps| caps.get(1))
        .and_then(|m| m.as_str().parse().ok())
        .ok_or_else(|| Error::InvalidFormat {
            path: path.to_path_buf(),
            reason: "Cannot extract ADR number from filename".into(),
        })
}

/// Get today's date.
pub(crate) fn today() -> Date {
    let now = OffsetDateTime::now_utc();
    Date::from_calendar_date(now.year(), now.month(), now.day()).unwrap_or_else(|_| {
        // Fallback to a safe default
        Date::from_calendar_date(2024, Month::January, 1).unwrap()
    })
}

/// Format a date as YYYY-MM-DD.
pub(crate) fn format_date(date: Date) -> String {
    format!(
        "{:04}-{:02}-{:02}",
        date.year(),
        date.month() as u8,
        date.day()
    )
}

/// The status keyword a line opens with, if any.
///
/// Trailing punctuation is tolerated so `Accepted.` and `Accepted,` resolve
/// the same as `Accepted`. Only the recognised keywords are accepted: anything
/// else is prose, not a status.
/// The first paragraph of `content`, trimmed, when it is a single line.
fn single_line_first_paragraph(content: &str) -> Option<&str> {
    let mut lines = content.lines().map(str::trim).skip_while(|l| l.is_empty());
    let first = lines.next()?;
    match lines.next() {
        None => Some(first),
        Some("") => Some(first),
        Some(_) => None,
    }
}

/// Whether `line` can be a custom status: not a sentence (ending in `.`, `!`
/// or `?`), and holding no link of any kind (no `[`), list marker, heading,
/// quote, table, code or HTML.
fn is_custom_status_line(line: &str) -> bool {
    let ordered_item = {
        let rest = line.trim_start_matches(|c: char| c.is_ascii_digit());
        rest.len() < line.len() && rest.starts_with(['.', ')'])
    };
    !ordered_item
        && !line.ends_with(['.', '!', '?'])
        && !line.contains('[')
        && !line.starts_with(['-', '*', '+', '#', '>', '<', '|', '`'])
}

pub(crate) fn leading_status_keyword(line: &str) -> Option<AdrStatus> {
    let word = line.split_whitespace().next()?;
    let word = word.trim_end_matches(|c: char| !c.is_alphanumeric());

    matches!(
        word.to_lowercase().as_str(),
        // Include "superceded" for adr-tools compatibility (common typo)
        "proposed" | "accepted" | "deprecated" | "superseded" | "superceded" | "draft" | "rejected"
    )
    .then(|| word.parse().unwrap_or(AdrStatus::Proposed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;
    use test_case::test_case;

    // ========== Parser Creation ==========

    #[test]
    fn test_parser_new() {
        let _parser = Parser::new();
        // Parser creation succeeds - just confirms it compiles
    }

    #[test]
    fn test_parser_default() {
        let _parser = Parser::default();
    }

    // ========== Status Section Precedence (issue #376) ==========

    /// Parse an ADR whose `## Status` section holds `status`.
    fn parse_with_status(status: &str) -> Adr {
        let content = format!(
            "# 1. Case\n\nDate: 2026-08-21\n\n## Status\n\n{status}\n\n\
             ## Context\n\nc\n\n## Decision\n\nd\n\n## Consequences\n\nq\n"
        );
        Parser::new().parse(&content).unwrap()
    }

    #[test]
    fn status_tolerates_trailing_punctuation() {
        for status in ["Accepted", "Accepted.", "Accepted,", "Accepted!"] {
            assert_eq!(
                parse_with_status(status).status,
                AdrStatus::Accepted,
                "{status:?} should parse as Accepted"
            );
        }
    }

    #[test]
    fn status_is_read_from_a_line_that_also_carries_a_link() {
        let adr = parse_with_status("Accepted. Amended by [ADR-0001](0001-case-1.md).");
        assert_eq!(adr.status, AdrStatus::Accepted);
    }

    #[test]
    fn later_prose_does_not_override_the_status() {
        // These two differ only in where the paragraph wraps. Before the fix
        // the first reported Superseded and the second Accepted.
        let wrapped_before = parse_with_status(
            "Accepted\n\nAmended by [ADR-0001](0001-case-1.md) - the earlier framing is\n\
             superseded for this layer.",
        );
        let wrapped_after = parse_with_status(
            "Accepted\n\nAmended by [ADR-0001](0001-case-1.md) - the earlier framing is superseded\n\
             for this layer.",
        );

        assert_eq!(wrapped_before.status, AdrStatus::Accepted);
        assert_eq!(wrapped_after.status, AdrStatus::Accepted);
        assert_eq!(wrapped_before.status, wrapped_after.status);
    }

    #[test]
    fn superseded_by_link_still_wins_over_an_earlier_keyword() {
        // adr-tools appends the link without always updating the keyword, so
        // the link has to keep forcing Superseded.
        let adr = parse_with_status("Accepted\n\nSuperseded by [2. Two](0002-two.md)");
        assert_eq!(adr.status, AdrStatus::Superseded);
    }

    #[test]
    fn supersedes_link_does_not_mark_this_adr_superseded() {
        // "Supersedes" is this ADR superseding another one.
        let adr = parse_with_status("Accepted\n\nSupersedes [1. One](0001-one.md)");
        assert_eq!(adr.status, AdrStatus::Accepted);
    }

    #[test]
    fn own_supersede_output_round_trips() {
        // What `adrs supersede` writes: keyword first, then the link.
        let adr = parse_with_status("Superseded\n\nSuperseded by [3. Three](0003-three.md)");
        assert_eq!(adr.status, AdrStatus::Superseded);
    }

    #[test]
    fn a_status_section_of_pure_prose_leaves_the_default() {
        let adr = parse_with_status("This decision is still being discussed.");
        assert_eq!(adr.status, AdrStatus::Proposed);
    }

    // ========== Legacy Format Parsing ==========

    #[test]
    fn test_parse_legacy_format() {
        let content = r#"# 1. Use Rust

## Status

Accepted

## Context

We need a systems programming language.

## Decision

We will use Rust.

## Consequences

We get memory safety without garbage collection.
"#;

        let parser = Parser::new();
        let adr = parser.parse(content).unwrap();

        assert_eq!(adr.number, 1);
        assert_eq!(adr.title, "Use Rust");
        assert_eq!(adr.status, AdrStatus::Accepted);
        assert!(adr.context.contains("systems programming"));
        assert!(adr.decision.contains("use Rust"));
        assert!(adr.consequences.contains("memory safety"));
    }

    #[test]
    fn test_parse_legacy_minimal() {
        let content = r#"# 1. Minimal ADR

## Status

Proposed

## Context

Context.

## Decision

Decision.

## Consequences

Consequences.
"#;

        let parser = Parser::new();
        let adr = parser.parse(content).unwrap();

        assert_eq!(adr.number, 1);
        assert_eq!(adr.title, "Minimal ADR");
        assert_eq!(adr.status, AdrStatus::Proposed);
        assert_eq!(adr.context, "Context.");
        assert_eq!(adr.decision, "Decision.");
        assert_eq!(adr.consequences, "Consequences.");
    }

    #[test]
    fn test_parse_legacy_multiline_sections() {
        let content = r#"# 1. Multiline Test

## Status

Accepted

## Context

This is a context section
that spans multiple lines.

With paragraphs too.

## Decision

This is the decision.
Also multiple lines.

## Consequences

- Point 1
- Point 2
- Point 3
"#;

        let parser = Parser::new();
        let adr = parser.parse(content).unwrap();

        assert!(adr.context.contains("multiple lines"));
        assert!(adr.context.contains("paragraphs"));
        assert!(adr.decision.contains("Also multiple lines"));
        assert!(adr.consequences.contains("Point 1"));
        assert!(adr.consequences.contains("Point 2"));
    }

    #[test_case("Proposed" => AdrStatus::Proposed; "proposed")]
    #[test_case("Accepted" => AdrStatus::Accepted; "accepted")]
    #[test_case("Deprecated" => AdrStatus::Deprecated; "deprecated")]
    #[test_case("Superseded" => AdrStatus::Superseded; "superseded")]
    #[test_case("Draft" => AdrStatus::Custom("Draft".into()); "draft")]
    #[test_case("Rejected" => AdrStatus::Custom("Rejected".into()); "rejected")]
    fn test_parse_legacy_status_types(status: &str) -> AdrStatus {
        let content = format!(
            r#"# 1. Test

## Status

{status}

## Context

Context.

## Decision

Decision.

## Consequences

Consequences.
"#
        );

        let parser = Parser::new();
        let adr = parser.parse(&content).unwrap();
        adr.status
    }

    #[test]
    fn test_parse_legacy_with_date_line() {
        let content = r#"# 1. Record architecture decisions

Date: 2024-01-15

## Status

Accepted

## Context

Context.

## Decision

Decision.

## Consequences

Consequences.
"#;

        let parser = Parser::new();
        let adr = parser.parse(content).unwrap();

        assert_eq!(adr.number, 1);
        assert_eq!(adr.title, "Record architecture decisions");
        assert_eq!(adr.status, AdrStatus::Accepted);
    }

    #[test]
    fn test_parse_legacy_title_without_number() {
        let content = r#"# Use Rust

## Status

Proposed

## Context

Context.

## Decision

Decision.

## Consequences

Consequences.
"#;

        let parser = Parser::new();
        let adr = parser.parse(content).unwrap();

        assert_eq!(adr.number, 0);
        assert_eq!(adr.title, "Use Rust");
    }

    #[test]
    fn test_parse_legacy_status_with_links() {
        let content = r#"# 2. Use PostgreSQL

## Status

Accepted

Supersedes [1. Use MySQL](0001-use-mysql.md)

## Context

Context.

## Decision

Decision.

## Consequences

Consequences.
"#;

        let parser = Parser::new();
        let adr = parser.parse(content).unwrap();

        assert_eq!(adr.status, AdrStatus::Accepted);
        assert_eq!(adr.links.len(), 1);
        assert_eq!(adr.links[0].target, 1);
        assert_eq!(adr.links[0].kind, LinkKind::Supersedes);
    }

    #[test]
    fn test_parse_legacy_multiple_links() {
        let content = r#"# 5. Combined Decision

## Status

Accepted

Supersedes [1. First](0001-first.md)
Supersedes [2. Second](0002-second.md)
Amends [3. Third](0003-third.md)

## Context

Context.

## Decision

Decision.

## Consequences

Consequences.
"#;

        let parser = Parser::new();
        let adr = parser.parse(content).unwrap();

        assert_eq!(adr.links.len(), 3);
        assert_eq!(adr.links[0].target, 1);
        assert_eq!(adr.links[0].kind, LinkKind::Supersedes);
        assert_eq!(adr.links[1].target, 2);
        assert_eq!(adr.links[1].kind, LinkKind::Supersedes);
        assert_eq!(adr.links[2].target, 3);
        assert_eq!(adr.links[2].kind, LinkKind::Amends);
    }

    fn legacy_with_status(status: &str) -> Adr {
        let content = format!(
            "# 1. Example\n\nDate: 2026-01-22\n\n## Status\n\n{status}\n\n## Context\n\nC.\n\n## Decision\n\nD.\n\n## Consequences\n\nE.\n"
        );
        Parser::new().parse(&content).unwrap()
    }

    #[test_case("Aaa" ; "one word")]
    #[test_case("Pending final review by team" ; "several words")]
    #[test_case("On hold until the vendor contract is signed in Q3" ; "long")]
    fn test_parse_legacy_custom_status(status: &str) {
        assert_eq!(
            legacy_with_status(status).status,
            AdrStatus::Custom(status.to_string())
        );
    }

    #[test]
    fn test_parse_legacy_wrapped_paragraph_is_not_a_status() {
        let adr = legacy_with_status("This decision is still\nbeing discussed.");
        assert_eq!(adr.status, AdrStatus::Proposed);
    }

    #[test_case("1. Awaiting review" ; "ordered item")]
    #[test_case("2) Awaiting review" ; "ordered item with paren")]
    #[test_case("[Review][board]" ; "reference link")]
    fn test_parse_legacy_markdown_construct_is_not_a_status(line: &str) {
        let adr = legacy_with_status(line);
        assert_eq!(adr.status, AdrStatus::Proposed);
    }

    #[test]
    fn test_parse_legacy_link_only_status_is_not_custom() {
        let adr = legacy_with_status("Amended by [2. Other](0002-other.md)");
        assert_eq!(adr.status, AdrStatus::Proposed);
        assert_eq!(adr.links.len(), 1);
    }

    #[test]
    fn test_parse_superseded_status() {
        let content = r#"# 1. Record architecture decisions

Date: 2026-01-22

## Status

Superseded

Superseded by [2. ...](0002-....md)

## Context

Some context.

## Decision

Some decision.

## Consequences

Some consequences.
"#;

        let parser = Parser::new();
        let adr = parser.parse(content).unwrap();

        assert_eq!(adr.number, 1);
        assert_eq!(adr.status, AdrStatus::Superseded);
    }

    // ========== Frontmatter Format Parsing ==========

    #[test]
    fn test_parse_frontmatter_format() {
        let content = r#"---
number: 2
title: Use PostgreSQL
date: 2024-01-15
status: accepted
links:
  - target: 1
    kind: supersedes
---

## Context

We need a database.

## Decision

We will use PostgreSQL.

## Consequences

We get ACID compliance.
"#;

        let parser = Parser::new();
        let adr = parser.parse(content).unwrap();

        assert_eq!(adr.number, 2);
        assert_eq!(adr.title, "Use PostgreSQL");
        assert_eq!(adr.status, AdrStatus::Accepted);
        assert_eq!(adr.links.len(), 1);
        assert_eq!(adr.links[0].target, 1);
        assert_eq!(adr.links[0].kind, LinkKind::Supersedes);
    }

    #[test]
    fn test_parse_frontmatter_minimal() {
        let content = r#"---
number: 1
title: Simple ADR
date: 2024-01-01
status: proposed
---

## Context

Context.

## Decision

Decision.

## Consequences

Consequences.
"#;

        let parser = Parser::new();
        let adr = parser.parse(content).unwrap();

        assert_eq!(adr.number, 1);
        assert_eq!(adr.title, "Simple ADR");
        assert_eq!(adr.status, AdrStatus::Proposed);
    }

    #[test]
    fn test_parse_frontmatter_no_links() {
        let content = r#"---
number: 1
title: Test ADR
date: 2024-01-01
status: accepted
---

## Context

Context.

## Decision

Decision.

## Consequences

Consequences.
"#;

        let parser = Parser::new();
        let adr = parser.parse(content).unwrap();

        assert!(adr.links.is_empty());
    }

    #[test]
    fn test_parse_frontmatter_multiple_links() {
        let content = r#"---
number: 5
title: Multi Link ADR
date: 2024-01-01
status: accepted
links:
  - target: 1
    kind: supersedes
  - target: 2
    kind: amends
  - target: 3
    kind: relatesto
---

## Context

Context.

## Decision

Decision.

## Consequences

Consequences.
"#;

        let parser = Parser::new();
        let adr = parser.parse(content).unwrap();

        assert_eq!(adr.links.len(), 3);
        assert_eq!(adr.links[0].kind, LinkKind::Supersedes);
        assert_eq!(adr.links[1].kind, LinkKind::Amends);
        assert_eq!(adr.links[2].kind, LinkKind::RelatesTo);
    }

    #[test]
    fn test_parse_frontmatter_all_statuses() {
        for (status_str, expected) in [
            ("proposed", AdrStatus::Proposed),
            ("accepted", AdrStatus::Accepted),
            ("deprecated", AdrStatus::Deprecated),
            ("superseded", AdrStatus::Superseded),
        ] {
            let content = format!(
                r#"---
number: 1
title: Test
date: 2024-01-01
status: {status_str}
---

## Context

Context.
"#
            );

            let parser = Parser::new();
            let adr = parser.parse(&content).unwrap();
            assert_eq!(adr.status, expected, "Failed for status: {status_str}");
        }
    }

    #[test]
    fn test_parse_frontmatter_invalid_format() {
        let content = r#"---
not valid yaml {{{{
---

## Context

Context.
"#;

        let parser = Parser::new();
        let result = parser.parse(content);
        assert!(result.is_err());
    }

    #[test]
    fn test_parse_frontmatter_incomplete() {
        let content = r#"---
number: 1
title: Test
"#;

        let parser = Parser::new();
        let result = parser.parse(content);
        assert!(result.is_err());
    }

    // ========== MADR Format Parsing ==========

    #[test]
    fn test_parse_madr_format() {
        // MADR format with number and title in frontmatter
        let content = r#"---
number: 2
title: Use Redis for caching
status: proposed
date: 2024-01-15
---

# Use Redis for caching

## Context and Problem Statement

We need a caching solution.

## Decision Outcome

We will use Redis.

### Consequences

* Good, because fast
"#;

        let parser = Parser::new();
        let adr = parser.parse(content).unwrap();

        assert_eq!(adr.number, 2);
        assert_eq!(adr.title, "Use Redis for caching");
        assert_eq!(adr.status, AdrStatus::Proposed);
        assert!(adr.context.contains("caching solution"));
        assert!(adr.decision.contains("use Redis"));
    }

    #[test]
    fn test_parse_madr_with_decision_makers() {
        let content = r#"---
number: 1
title: Use MADR Format
status: accepted
date: 2024-01-01
---

# Use MADR Format

## Context and Problem Statement

Context.
"#;

        let parser = Parser::new();
        let adr = parser.parse(content).unwrap();

        assert_eq!(adr.number, 1);
        assert_eq!(adr.title, "Use MADR Format");
        assert_eq!(adr.status, AdrStatus::Accepted);
        assert_eq!(adr.context, "Context.");
    }

    #[test]
    fn test_parse_madr_frontmatter_populates_body_sections() {
        let content = r#"---
number: 1
title: Use MADR Format
date: 2024-09-15
status: accepted
---

## Context and Problem Statement

We need a standard format for ADRs.

## Decision Outcome

Chosen option: "MADR 4.0.0", because it provides rich metadata.
"#;

        let parser = Parser::new();
        let adr = parser.parse(content).unwrap();

        assert!(adr.context.contains("standard format"));
        assert!(adr.decision.contains("MADR 4.0.0"));
    }

    // ========== List-item separators in parsed sections (#346) ==========

    #[test]
    fn test_parse_sections_bullet_items_keep_separator() {
        // Consecutive bullet items in a top-level `## Consequences` section must
        // not concatenate (pulldown-cmark emits no SoftBreak between siblings).
        // Mirrors corpus fixtures 0004 and 0007.
        let content = r#"---
number: 4
title: Use MADR format for ADRs
status: accepted
date: 2024-02-15
---

## Consequences

- Better tooling support with structured metadata
- Clear tracking of decision-makers and stakeholders
"#;

        let parser = Parser::new();
        let adr = parser.parse(content).unwrap();

        assert!(
            !adr.consequences.contains("metadataClear"),
            "list items concatenated without a separator:\n{}",
            adr.consequences
        );
        assert_eq!(
            adr.consequences,
            "- Better tooling support with structured metadata\n\
             - Clear tracking of decision-makers and stakeholders"
        );
    }

    #[test]
    fn test_parse_sections_h3_consequences_bullet_items_keep_separator() {
        // The `### Consequences` under `## Decision Outcome` buffer needs the
        // same separator handling as top-level sections.
        let content = r#"---
number: 2
title: Use Redis for caching
status: proposed
date: 2024-01-15
---

## Decision Outcome

Chosen option: "Redis".

### Consequences

- Stateless authentication reduces database load
- Refresh token rotation improves security
"#;

        let parser = Parser::new();
        let adr = parser.parse(content).unwrap();

        assert!(
            !adr.consequences.contains("loadRefresh"),
            "H3 list items concatenated without a separator:\n{}",
            adr.consequences
        );
        assert_eq!(
            adr.consequences,
            "- Stateless authentication reduces database load\n\
             - Refresh token rotation improves security"
        );
    }

    #[test]
    fn test_parse_sections_ordered_list_reemits_numbers() {
        // Ordered lists re-emit their numeric markers rather than a bullet.
        let content = r#"---
number: 5
title: Ordered steps
status: accepted
date: 2024-02-15
---

## Context

1. First step
2. Second step
3. Third step
"#;

        let parser = Parser::new();
        let adr = parser.parse(content).unwrap();

        assert_eq!(adr.context, "1. First step\n2. Second step\n3. Third step");
    }

    // ========== MADR H3 Consequences Read Round-Trip (#338) ==========

    #[test]
    fn test_parse_madr_h3_consequences_excluded_from_decision() {
        // `### Consequences` under `## Decision Outcome` must populate
        // `adr.consequences`, not get folded into `adr.decision`.
        let content = r#"---
number: 2
title: Use Redis for caching
date: 2024-01-15
status: proposed
---

## Context and Problem Statement

We need a caching solution.

## Decision Outcome

Chosen option: "Redis", because it is fast.

### Consequences

* Good, because it reduces database load
* Bad, because it adds operational complexity
"#;

        let parser = Parser::new();
        let adr = parser.parse(content).unwrap();

        assert_eq!(
            adr.decision,
            "Chosen option: \"Redis\", because it is fast."
        );
        assert!(
            !adr.decision.contains("Good, because it reduces"),
            "consequences text leaked into decision:\n{}",
            adr.decision
        );
        assert!(
            !adr.decision.to_lowercase().contains("consequences"),
            "Consequences heading text leaked into decision:\n{}",
            adr.decision
        );
        assert!(
            adr.consequences
                .contains("Good, because it reduces database load")
        );
        assert!(
            adr.consequences
                .contains("Bad, because it adds operational complexity")
        );
    }

    #[test]
    fn test_parse_madr_h3_confirmation_stays_in_decision() {
        // A non-Consequences H3 (e.g. `### Confirmation`) is not diverted: it
        // keeps folding into `decision`, both before and after a real `###
        // Consequences` subsection.
        let content = r#"---
number: 2
title: Use Redis for caching
date: 2024-01-15
status: proposed
---

## Decision Outcome

Chosen option: "Redis", because it is fast.

### Consequences

* Good, because it reduces database load

### Confirmation

We will confirm via load tests.
"#;

        let parser = Parser::new();
        let adr = parser.parse(content).unwrap();

        assert!(adr.decision.contains("Chosen option: \"Redis\""));
        assert!(
            adr.decision.contains("We will confirm via load tests."),
            "Confirmation subsection should stay part of decision:\n{}",
            adr.decision
        );
        assert!(
            !adr.decision.contains("Good, because it reduces"),
            "consequences text must not appear in decision:\n{}",
            adr.decision
        );
        // The single list item round-trips with its re-emitted bullet marker
        // (#346).
        assert_eq!(adr.consequences, "- Good, because it reduces database load");
    }

    #[test]
    fn test_parse_nygard_consequences_h2_and_no_h3_still_works() {
        // Control case: a Nygard-style top-level `## Consequences` H2 with no
        // H3 anywhere must parse exactly as before the #338 fix.
        let content = r#"---
number: 2
title: Use PostgreSQL
date: 2024-01-15
status: accepted
---

## Context

We need a database.

## Decision

We will use PostgreSQL.

## Consequences

We get ACID compliance.
"#;

        let parser = Parser::new();
        let adr = parser.parse(content).unwrap();

        assert_eq!(adr.decision, "We will use PostgreSQL.");
        assert_eq!(adr.consequences, "We get ACID compliance.");
    }

    #[test]
    fn test_parse_legacy_madr_h3_consequences_excluded_from_decision() {
        // Same exception, no-frontmatter path: MADR's bare/minimal templates
        // have no YAML frontmatter, so this goes through `parse_legacy` /
        // `extract_sections_raw` rather than `parse_sections`.
        let content = r#"# Use Redis for caching

## Context and Problem Statement

We need a caching solution.

## Decision Outcome

Chosen option: "Redis", because it is fast.

### Consequences

* Good, because it reduces database load

### Confirmation

We will confirm via load tests.
"#;

        let parser = Parser::new();
        let adr = parser.parse(content).unwrap();

        assert!(
            adr.decision
                .contains("Chosen option: \"Redis\", because it is fast.")
        );
        // The legacy path folds non-Consequences H3 lines verbatim (including
        // the `### ` marker), matching its pre-existing behavior for headings
        // below H2.
        assert!(
            adr.decision.contains("### Confirmation"),
            "Confirmation subsection should stay part of decision:\n{}",
            adr.decision
        );
        assert!(adr.decision.contains("We will confirm via load tests."));
        assert!(
            !adr.decision.contains("Good, because it reduces"),
            "consequences text must not leak into legacy-path decision:\n{}",
            adr.decision
        );
        assert!(
            adr.consequences
                .contains("Good, because it reduces database load")
        );
    }

    #[test]
    fn test_parse_madr_missing_number_fails() {
        // MADR without number field should fail
        let content = r#"---
title: Missing Number
status: proposed
date: 2024-01-01
---

# Missing Number

## Context and Problem Statement

Context.
"#;

        let parser = Parser::new();
        let result = parser.parse(content);
        // Should fail because number is required
        assert!(result.is_err() || result.unwrap().number == 0);
    }

    // ========== File Parsing ==========

    #[test]
    fn test_parse_file_legacy() {
        let temp = TempDir::new().unwrap();
        let file_path = temp.path().join("0001-use-rust.md");

        std::fs::write(
            &file_path,
            r#"# 1. Use Rust

## Status

Accepted

## Context

Context.

## Decision

Decision.

## Consequences

Consequences.
"#,
        )
        .unwrap();

        let parser = Parser::new();
        let adr = parser.parse_file(&file_path).unwrap();

        assert_eq!(adr.number, 1);
        assert_eq!(adr.title, "Use Rust");
        assert_eq!(adr.path, Some(file_path));
    }

    #[test]
    fn test_parse_file_extracts_number_from_filename() {
        let temp = TempDir::new().unwrap();
        let file_path = temp.path().join("0042-some-decision.md");

        // ADR without number in title
        std::fs::write(
            &file_path,
            r#"# Some Decision

## Status

Proposed

## Context

Context.

## Decision

Decision.

## Consequences

Consequences.
"#,
        )
        .unwrap();

        let parser = Parser::new();
        let adr = parser.parse_file(&file_path).unwrap();

        assert_eq!(adr.number, 42);
    }

    #[test]
    fn test_parse_file_nonexistent() {
        let parser = Parser::new();
        let result = parser.parse_file(Path::new("/nonexistent/path/0001-test.md"));
        assert!(result.is_err());
    }

    // ========== Helper Function Tests ==========

    #[test]
    fn test_parse_numbered_title() {
        assert_eq!(
            parse_numbered_title("1. Use Rust"),
            Some((1, "Use Rust".into()))
        );
        assert_eq!(
            parse_numbered_title("42. Complex Decision"),
            Some((42, "Complex Decision".into()))
        );
        assert_eq!(parse_numbered_title("Use Rust"), None);
    }

    #[test_case("1. Simple" => Some((1, "Simple".into())); "simple")]
    #[test_case("123. Large Number" => Some((123, "Large Number".into())); "large number")]
    #[test_case("1. With. Dots. In. Title" => Some((1, "With. Dots. In. Title".into())); "dots in title")]
    #[test_case("No Number" => None; "no number")]
    #[test_case("1 Missing Period" => None; "missing period")]
    #[test_case(". Missing Number" => None; "missing number")]
    fn test_parse_numbered_title_cases(input: &str) -> Option<(u32, String)> {
        parse_numbered_title(input)
    }

    #[test]
    fn test_extract_number_from_path() {
        let path = Path::new("doc/adr/0001-use-rust.md");
        assert_eq!(extract_number_from_path(path).unwrap(), 1);

        let path = Path::new("0042-complex-decision.md");
        assert_eq!(extract_number_from_path(path).unwrap(), 42);

        let path = Path::new("9999-max-four-digit.md");
        assert_eq!(extract_number_from_path(path).unwrap(), 9999);
    }

    #[test]
    fn test_extract_number_from_path_invalid() {
        let result = extract_number_from_path(Path::new("not-an-adr.md"));
        assert!(result.is_err());

        let result = extract_number_from_path(Path::new("1-too-few-digits.md"));
        assert!(result.is_err());
    }

    #[test]
    fn test_today() {
        let date = today();
        assert!(date.year() >= 2024);
        assert!(date.month() as u8 >= 1 && date.month() as u8 <= 12);
        assert!(date.day() >= 1 && date.day() <= 31);
    }

    #[test]
    fn test_format_date() {
        let date = Date::from_calendar_date(2024, Month::March, 5).unwrap();
        assert_eq!(format_date(date), "2024-03-05");
    }

    #[test_case(2024, Month::January, 1 => "2024-01-01"; "new year")]
    #[test_case(2024, Month::December, 31 => "2024-12-31"; "end of year")]
    #[test_case(2000, Month::February, 29 => "2000-02-29"; "leap day")]
    #[test_case(2024, Month::July, 15 => "2024-07-15"; "mid year")]
    fn test_format_date_cases(year: i32, month: Month, day: u8) -> String {
        let date = Date::from_calendar_date(year, month, day).unwrap();
        format_date(date)
    }

    // ========== Edge Cases ==========

    #[test]
    fn test_parse_empty_content() {
        let parser = Parser::new();
        let adr = parser.parse("").unwrap();

        assert_eq!(adr.number, 0);
        assert!(adr.title.is_empty());
    }

    #[test]
    fn test_parse_only_title() {
        let content = "# 1. Just a Title";

        let parser = Parser::new();
        let adr = parser.parse(content).unwrap();

        assert_eq!(adr.number, 1);
        assert_eq!(adr.title, "Just a Title");
    }

    #[test]
    fn test_parse_extra_sections_ignored() {
        let content = r#"# 1. Test

## Status

Proposed

## Context

Context.

## Decision

Decision.

## Consequences

Consequences.

## Notes

These should be ignored.

## References

- ref1
- ref2
"#;

        let parser = Parser::new();
        let adr = parser.parse(content).unwrap();

        // Extra sections are ignored, main content is still parsed
        assert_eq!(adr.number, 1);
        assert_eq!(adr.status, AdrStatus::Proposed);
    }

    #[test]
    fn test_parse_case_insensitive_sections() {
        let content = r#"# 1. Case Test

## STATUS

Accepted

## CONTEXT

Context.

## DECISION

Decision.

## CONSEQUENCES

Consequences.
"#;

        let parser = Parser::new();
        let adr = parser.parse(content).unwrap();

        // Sections should be matched case-insensitively
        assert_eq!(adr.status, AdrStatus::Accepted);
        assert_eq!(adr.context, "Context.");
    }

    #[test]
    fn test_parse_content_with_markdown_formatting() {
        let content = r#"# 1. Formatted ADR

## Status

Accepted

## Context

We have **bold** and *italic* text.

Also `code` and [links](https://example.com).

## Decision

```rust
fn main() {
    println!("Hello");
}
```

## Consequences

| Column 1 | Column 2 |
|----------|----------|
| Value 1  | Value 2  |
"#;

        let parser = Parser::new();
        let adr = parser.parse(content).unwrap();

        assert!(adr.context.contains("bold"));
        assert!(adr.decision.contains("fn main"));
        assert!(adr.consequences.contains("Column 1"));
    }

    // ========== Regex Tests ==========

    #[test]
    fn test_link_regex_allows_brackets_in_title() {
        let caps = link_captures("Amends [2. Use [RFC] format](0002-use-rfc-format.md)").unwrap();
        assert_eq!(&caps[1], "Amends");
        assert_eq!(&caps[2], "2");
    }

    #[test]
    fn test_link_regex_allows_parentheses_in_filename() {
        let caps = link_captures("Amends [2. Two](0002-two(v2).md)").unwrap();
        assert_eq!(&caps[4], "0002");
    }

    #[test]
    fn test_link_regex_allows_nested_and_unbalanced_brackets_in_title() {
        for (line, title) in [
            (
                "Amends [2. Use [[RFC]] format](0002-use-rfc-format.md)",
                "Use [[RFC]] format",
            ),
            (
                "Amends [2. Use [ as delimiter](0002-use-as-delimiter.md)",
                "Use [ as delimiter",
            ),
            ("Amends [2. Use [RFC]](0002-use-rfc.md)", "Use [RFC]"),
            (
                "Amends [2. Use handlers[i](x)](0002-use-handlers-i-x.md)",
                "Use handlers[i](x)",
            ),
        ] {
            let caps = link_captures(line).unwrap();
            assert_eq!(&caps[3], title, "{line}");
            assert_eq!(&caps[4], "0002", "{line}");
        }
    }

    #[test]
    fn test_link_regex_does_not_join_a_reference_link_and_an_inline_link() {
        assert!(
            link_captures("Superseded by [2. Vendor][vendor] per [3. Three](0003-three.md)")
                .is_none()
        );
    }

    #[test]
    fn test_link_regex_does_not_join_two_links() {
        assert!(
            link_captures(
                "Superseded by [2. Vendor](https://example.org) per [3. Three](0003-three.md)"
            )
            .is_none()
        );
    }

    #[test]
    fn test_link_regex_pattern() {
        let content = "Supersedes [1. Use MySQL](0001-use-mysql.md)";
        let caps = link_captures(content).unwrap();

        assert_eq!(caps.get(1).unwrap().as_str(), "Supersedes");
        assert_eq!(caps.get(2).unwrap().as_str(), "1");
        assert_eq!(caps.get(4).unwrap().as_str(), "0001");
    }

    #[test]
    fn test_link_regex_amended_by() {
        let content = "Amended by [3. Update API](0003-update-api.md)";
        let caps = link_captures(content).unwrap();

        assert_eq!(caps.get(1).unwrap().as_str(), "Amended by");
        assert_eq!(caps.get(2).unwrap().as_str(), "3");
    }

    #[test]
    fn test_link_regex_hyphenated_kind() {
        let content = "depends-on [1. Use MySQL](0001-use-mysql.md)";
        let caps = link_captures(content).unwrap();

        assert_eq!(caps.get(1).unwrap().as_str(), "depends-on");
        assert_eq!(caps.get(2).unwrap().as_str(), "1");
    }

    #[test]
    fn test_link_regex_ignores_list_items() {
        for line in [
            "- [1. Use MySQL](0001-use-mysql.md)",
            "-- [1. Use MySQL](0001-use-mysql.md)",
            " - [1. Use MySQL](0001-use-mysql.md)",
        ] {
            assert!(link_captures(line).is_none(), "matched {line:?}");
        }
    }

    #[test]
    fn test_parse_sections_ends_a_tight_list_before_the_next_paragraph() {
        let parser = Parser::new();
        let sections =
            parser.parse_sections("## Context\n\n- One\n- Two\n\nMore.\n\n## Decision\n\nD.\n");
        assert_eq!(sections["context"], "- One\n- Two\n\nMore.");
    }

    #[test]
    fn test_parse_sections_keeps_paragraphs_and_folded_h3_apart() {
        let content = "## Decision Outcome\n\nUse Postgres.\n\nIt is supported.\n\n### Confirmation\n\nA review.\n\n## Context and Problem Statement\n\nWe need storage.\n";
        let sections = Parser::new().parse_sections(content);

        assert_eq!(
            sections["decision outcome"],
            "Use Postgres.\n\nIt is supported.\n\n### Confirmation\n\nA review."
        );
        assert_eq!(
            sections["context and problem statement"],
            "We need storage."
        );
    }

    #[test]
    fn test_number_regex_pattern() {
        let filename = "0042-some-decision.md";
        let caps = NUMBER_REGEX.captures(filename).unwrap();

        assert_eq!(caps.get(1).unwrap().as_str(), "0042");
    }

    #[test]
    fn test_number_regex_no_match() {
        assert!(NUMBER_REGEX.captures("not-an-adr.md").is_none());
        assert!(NUMBER_REGEX.captures("01-short.md").is_none());
        assert!(NUMBER_REGEX.captures("00001-too-long.md").is_none());
    }

    // ========== MADR 4.0.0 Frontmatter Tests ==========

    #[test]
    fn test_parse_madr_frontmatter() {
        let content = r#"---
number: 1
title: Use MADR Format
date: 2024-09-15
status: accepted
decision-makers:
  - Alice
  - Bob
consulted:
  - Carol
informed:
  - Dave
  - Eve
---

## Context and Problem Statement

We need a standard format for ADRs.

## Decision Outcome

Chosen option: "MADR 4.0.0", because it provides rich metadata.
"#;

        let parser = Parser::new();
        let adr = parser.parse(content).unwrap();

        assert_eq!(adr.number, 1);
        assert_eq!(adr.title, "Use MADR Format");
        assert_eq!(adr.status, AdrStatus::Accepted);
        assert_eq!(adr.decision_makers, vec!["Alice", "Bob"]);
        assert_eq!(adr.consulted, vec!["Carol"]);
        assert_eq!(adr.informed, vec!["Dave", "Eve"]);
    }

    #[test]
    fn test_parse_madr_frontmatter_partial_fields() {
        let content = r#"---
number: 2
title: Partial MADR
date: 2024-09-15
status: proposed
decision-makers:
  - Alice
---

## Context

Context.
"#;

        let parser = Parser::new();
        let adr = parser.parse(content).unwrap();

        assert_eq!(adr.decision_makers, vec!["Alice"]);
        assert!(adr.consulted.is_empty());
        assert!(adr.informed.is_empty());
    }

    #[test]
    fn test_parse_madr_frontmatter_empty_fields() {
        let content = r#"---
number: 3
title: No MADR Fields
date: 2024-09-15
status: accepted
---

## Context

Context.
"#;

        let parser = Parser::new();
        let adr = parser.parse(content).unwrap();

        assert!(adr.decision_makers.is_empty());
        assert!(adr.consulted.is_empty());
        assert!(adr.informed.is_empty());
    }

    #[test]
    fn test_parse_madr_with_links() {
        let content = r#"---
number: 4
title: MADR With Links
date: 2024-09-15
status: accepted
decision-makers:
  - Alice
links:
  - target: 1
    kind: supersedes
  - target: 2
    kind: amends
---

## Context

Context.
"#;

        let parser = Parser::new();
        let adr = parser.parse(content).unwrap();

        assert_eq!(adr.decision_makers, vec!["Alice"]);
        assert_eq!(adr.links.len(), 2);
        assert_eq!(adr.links[0].kind, LinkKind::Supersedes);
        assert_eq!(adr.links[1].kind, LinkKind::Amends);
    }

    // ========== Frontmatter Title Fallback (#186) ==========

    #[test]
    fn test_parse_frontmatter_title_from_body_h1() {
        let content = r#"---
number: 2
date: 2024-01-15
status: proposed
---

# My Decision Title

## Context

Context.

## Decision

Decision.

## Consequences

Consequences.
"#;

        let parser = Parser::new();
        let adr = parser.parse(content).unwrap();

        assert_eq!(adr.number, 2);
        assert_eq!(adr.title, "My Decision Title");
        assert_eq!(adr.status, AdrStatus::Proposed);
    }

    #[test]
    fn test_parse_frontmatter_title_from_body_h1_numbered() {
        let content = r#"---
number: 2
date: 2024-01-15
status: proposed
---

# 2. My Numbered Title

## Context

Context.
"#;

        let parser = Parser::new();
        let adr = parser.parse(content).unwrap();

        assert_eq!(adr.number, 2);
        assert_eq!(adr.title, "My Numbered Title");
    }

    #[test]
    fn test_parse_frontmatter_title_prefers_frontmatter() {
        let content = r#"---
number: 2
title: Frontmatter Title
date: 2024-01-15
status: proposed
---

# Body Title

## Context

Context.
"#;

        let parser = Parser::new();
        let adr = parser.parse(content).unwrap();

        assert_eq!(adr.title, "Frontmatter Title");
    }

    // ========== CRLF Line Endings (#326) ==========

    #[test]
    fn test_parse_crlf_frontmatter_matches_lf() {
        let lf = r#"---
number: 4
title: Use MADR format for ADRs
date: 2024-02-15
status: accepted
decision-makers:
  - Alice Smith
  - Bob Jones
consulted:
  - Carol White
informed:
  - David Brown
  - Eve Green
---

## Context

We need a richer metadata format.

## Decision

We will use MADR.

## Consequences

More structured metadata.
"#;
        let crlf = lf.replace('\n', "\r\n");

        let parser = Parser::new();
        let lf_adr = parser.parse(lf).unwrap();
        let crlf_adr = parser.parse(&crlf).unwrap();

        assert_eq!(crlf_adr.status, AdrStatus::Accepted);
        assert_eq!(crlf_adr.status, lf_adr.status);
        assert_eq!(crlf_adr.date, lf_adr.date);
        assert_eq!(
            crlf_adr.decision_makers,
            vec!["Alice Smith".to_string(), "Bob Jones".to_string()]
        );
        assert_eq!(crlf_adr.decision_makers, lf_adr.decision_makers);
        assert_eq!(crlf_adr.consulted, lf_adr.consulted);
        assert_eq!(crlf_adr.informed, lf_adr.informed);
        assert_eq!(crlf_adr.context, lf_adr.context);
        assert_eq!(crlf_adr.decision, lf_adr.decision);
        assert_eq!(crlf_adr.consequences, lf_adr.consequences);

        // No stray `\r` should leak into any parsed string field.
        assert!(!crlf_adr.title.contains('\r'));
        assert!(!crlf_adr.context.contains('\r'));
        assert!(!crlf_adr.decision.contains('\r'));
        assert!(!crlf_adr.consequences.contains('\r'));
        for person in crlf_adr
            .decision_makers
            .iter()
            .chain(crlf_adr.consulted.iter())
            .chain(crlf_adr.informed.iter())
        {
            assert!(!person.contains('\r'));
        }
    }

    #[test]
    fn test_parse_crlf_legacy_format() {
        let lf = r#"# 1. Use Rust

## Status

Accepted

## Context

We need a systems programming language.

## Decision

We will use Rust.

## Consequences

We get memory safety without garbage collection.
"#;
        let crlf = lf.replace('\n', "\r\n");

        let parser = Parser::new();
        let adr = parser.parse(&crlf).unwrap();

        assert_eq!(adr.number, 1);
        assert_eq!(adr.title, "Use Rust");
        assert_eq!(adr.status, AdrStatus::Accepted);
        assert!(adr.context.contains("systems programming"));
        assert!(adr.decision.contains("use Rust"));
        assert!(adr.consequences.contains("memory safety"));

        assert!(!adr.title.contains('\r'));
        assert!(!adr.context.contains('\r'));
        assert!(!adr.decision.contains('\r'));
        assert!(!adr.consequences.contains('\r'));
    }

    // ========== Legacy Date Line (#324) ==========

    #[test]
    fn test_parse_legacy_date_line_is_parsed() {
        let content = r#"# 1. Record architecture decisions

Date: 2024-01-15

## Status

Accepted

## Context

Context.

## Decision

Decision.

## Consequences

Consequences.
"#;

        let parser = Parser::new();
        let adr = parser.parse(content).unwrap();

        assert_eq!(adr.date.to_string(), "2024-01-15");
    }

    #[test]
    fn test_parse_legacy_no_date_line_falls_back_to_today() {
        let content = r#"# 1. Record architecture decisions

## Status

Accepted

## Context

Context.

## Decision

Decision.

## Consequences

Consequences.
"#;

        let parser = Parser::new();
        let adr = parser.parse(content).unwrap();

        assert_eq!(adr.date, today());
    }

    #[test]
    fn test_parse_legacy_unparseable_date_line_falls_back_to_today() {
        let content = r#"# 1. Record architecture decisions

Date: not-a-date

## Status

Accepted

## Context

Context.

## Decision

Decision.

## Consequences

Consequences.
"#;

        let parser = Parser::new();
        let adr = parser.parse(content).unwrap();

        assert_eq!(adr.date, today());
    }
}
