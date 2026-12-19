//! Search ADRs command.

use crate::snippet::extract_snippet;
use adrs_core::{Adr, AdrFilter, Repository, SearchOptions, SearchSection, SectionMatch};
use anyhow::{Context, Result};
use std::path::Path;

/// Search ADRs for matching content.
pub fn search(
    root: &Path,
    query: &str,
    title_only: bool,
    status_filter: Option<String>,
    case_sensitive: bool,
) -> Result<()> {
    let repo =
        Repository::open(root).context("ADR repository not found. Run 'adrs init' first.")?;

    let adrs = repo.list()?;

    let mut filter = AdrFilter::new();
    super::list::check_status_filter(status_filter.as_deref(), &adrs)?;
    filter.status = status_filter;
    let options = SearchOptions::new()
        .title_only(title_only)
        .case_sensitive(case_sensitive);
    let mut found_any = false;

    for adr in adrs.iter().filter(|adr| filter.matches(adr)) {
        let body = repo.read_content(adr)?;
        let matches = adr.search_with_body(query, &options, &body);
        if !matches.is_empty() {
            found_any = true;
            print_result(adr, &matches, case_sensitive);
        }
    }

    if !found_any {
        println!("No matches found for '{}'", query);
    }

    Ok(())
}

/// Print a search result: the ADR, then a snippet per matching body section.
fn print_result(adr: &Adr, matches: &[SectionMatch<'_>], case_sensitive: bool) {
    println!("{}. {}", adr.number, adr.title);

    for m in matches {
        if m.section != SearchSection::Title {
            println!("   {}: {}", m.section, snippet(m, case_sensitive));
        }
    }

    println!();
}

/// An excerpt of a matching section, centred on the word it matched.
fn snippet(m: &SectionMatch<'_>, case_sensitive: bool) -> String {
    let word = if case_sensitive {
        m.word.to_string()
    } else {
        m.word.to_lowercase()
    };
    extract_snippet(&m.text, &word, case_sensitive)
}
