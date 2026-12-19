//! List ADRs command.

use adrs_core::{Adr, AdrFilter, Repository};
use anyhow::{Context, Result};
use std::path::Path;
use time::Date;

/// List ADRs with optional filtering.
pub fn list(
    root: &Path,
    status_filter: Option<String>,
    since: Option<String>,
    until: Option<String>,
    decider: Option<String>,
    tag: Option<String>,
    long_format: bool,
) -> Result<()> {
    let repo =
        Repository::open(root).context("ADR repository not found. Run 'adrs init' first.")?;

    let adrs = repo.list()?;

    let mut filter = AdrFilter::new();
    check_status_filter(status_filter.as_deref(), &adrs)?;
    filter.status = status_filter;
    filter.since = parse_date_filter(&since)?;
    filter.until = parse_date_filter(&until)?;
    filter.decider = decider;
    filter.tag = tag;

    for adr in adrs.iter().filter(|adr| filter.matches(adr)) {
        if long_format {
            print_long_format(adr);
        } else {
            print_short_format(adr);
        }
    }

    Ok(())
}

/// Refuse a status filter that names no status, so a typo is reported
/// instead of listing nothing.
pub(crate) fn check_status_filter(status: Option<&str>, adrs: &[Adr]) -> Result<()> {
    if let Some(status) = status
        && !adrs_core::is_known_status_filter(status, adrs)
    {
        anyhow::bail!(
            "Unknown status '{status}'. Valid values: proposed, accepted, deprecated, \
             superseded, rejected, or a custom status used in this repository"
        );
    }
    Ok(())
}

/// Parse a date string in YYYY-MM-DD format.
fn parse_date_filter(date_str: &Option<String>) -> Result<Option<Date>> {
    match date_str {
        Some(s) => {
            let date = Date::parse(s, &time::format_description::well_known::Iso8601::DATE)
                .with_context(|| format!("Invalid date format: '{}'. Use YYYY-MM-DD.", s))?;
            Ok(Some(date))
        }
        None => Ok(None),
    }
}

/// Print ADR in short format (just the path).
fn print_short_format(adr: &Adr) {
    if let Some(path) = &adr.path {
        println!("{}", path.display());
    } else {
        println!("{}", adr.filename());
    }
}

/// Print ADR in long format (number, status, date, title).
fn print_long_format(adr: &Adr) {
    let date = adr
        .date
        .format(&time::format_description::well_known::Iso8601::DATE)
        .unwrap_or_default();

    println!(
        "{:4}  {:12}  {}  {}",
        adr.number, adr.status, date, adr.title
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::Month;

    // Filter matching is tested in adrs-core (`filter.rs`).

    #[test]
    fn test_parse_date_filter_valid() {
        let result = parse_date_filter(&Some("2024-01-15".to_string())).unwrap();
        assert!(result.is_some());
        let date = result.unwrap();
        assert_eq!(date.year(), 2024);
        assert_eq!(date.month(), Month::January);
        assert_eq!(date.day(), 15);
    }

    #[test]
    fn test_parse_date_filter_none() {
        let result = parse_date_filter(&None).unwrap();
        assert!(result.is_none());
    }

    #[test]
    fn test_parse_date_filter_invalid() {
        let result = parse_date_filter(&Some("not-a-date".to_string()));
        assert!(result.is_err());
    }
}
