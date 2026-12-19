//! Filtering and text search over ADRs, shared by the CLI and the MCP server.
//!
//! Both front ends used to carry their own copies of these rules, and they
//! drifted (#442). Front ends parse their own input (dates, flags) and format
//! their own output; the matching itself lives here.

use crate::{Adr, AdrStatus};
use std::fmt;
use time::Date;

/// Which ADRs to keep. Every criterion that is set must match.
///
/// ```
/// use adrs_core::{Adr, AdrFilter, AdrStatus};
///
/// let mut adr = Adr::new(2, "Use PostgreSQL");
/// adr.status = AdrStatus::Accepted;
///
/// assert!(AdrFilter::new().status("ACCEPTED").matches(&adr));
/// assert!(!AdrFilter::new().status("proposed").matches(&adr));
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct AdrFilter {
    /// Status, matched with [`status_matches`].
    pub status: Option<String>,
    /// Tag, matched case-insensitively against each tag.
    pub tag: Option<String>,
    /// Earliest date, inclusive.
    pub since: Option<Date>,
    /// Latest date, inclusive.
    pub until: Option<Date>,
    /// Decision maker, matched as a case-insensitive substring.
    pub decider: Option<String>,
}

impl AdrFilter {
    /// A filter that keeps every ADR.
    pub fn new() -> Self {
        Self::default()
    }

    /// Keep ADRs with this status (see [`status_matches`]).
    pub fn status(mut self, status: impl Into<String>) -> Self {
        self.status = Some(status.into());
        self
    }

    /// Keep ADRs carrying this tag, ignoring case.
    pub fn tag(mut self, tag: impl Into<String>) -> Self {
        self.tag = Some(tag.into());
        self
    }

    /// Keep ADRs dated on or after `date`.
    pub fn since(mut self, date: Date) -> Self {
        self.since = Some(date);
        self
    }

    /// Keep ADRs dated on or before `date`.
    pub fn until(mut self, date: Date) -> Self {
        self.until = Some(date);
        self
    }

    /// Keep ADRs with a decision maker whose name contains `name`, ignoring case.
    pub fn decider(mut self, name: impl Into<String>) -> Self {
        self.decider = Some(name.into());
        self
    }

    /// Whether `adr` passes every criterion that is set.
    pub fn matches(&self, adr: &Adr) -> bool {
        if let Some(status) = &self.status
            && !status_matches(&adr.status, status)
        {
            return false;
        }
        if let Some(tag) = &self.tag {
            let tag = tag.to_lowercase();
            if !adr.tags.iter().any(|t| t.to_lowercase() == tag) {
                return false;
            }
        }
        if let Some(since) = self.since
            && adr.date < since
        {
            return false;
        }
        if let Some(until) = self.until
            && adr.date > until
        {
            return false;
        }
        if let Some(decider) = &self.decider {
            let decider = decider.to_lowercase();
            if !adr
                .decision_makers
                .iter()
                .any(|dm| dm.to_lowercase().contains(&decider))
            {
                return false;
            }
        }
        true
    }
}

/// Whether `status` matches a status filter typed by a person or an agent.
///
/// The filter is read the way a status is (so `superceded` means
/// `superseded`) and compared by name, ignoring case and surrounding space.
/// A custom status matches by its text.
///
/// ```
/// use adrs_core::{AdrStatus, status_matches};
///
/// assert!(status_matches(&AdrStatus::Superseded, "Superceded"));
/// assert!(status_matches(&AdrStatus::Custom("Draft".into()), "draft"));
/// assert!(!status_matches(&AdrStatus::Accepted, "proposed"));
/// ```
pub fn status_matches(status: &AdrStatus, filter: &str) -> bool {
    let filter: AdrStatus = filter.trim().parse().unwrap_or(AdrStatus::Proposed);
    status.to_string().trim().to_lowercase() == filter.to_string().trim().to_lowercase()
}

/// Whether a status filter names a status: a built-in one (`rejected`
/// included), or one that an ADR in `adrs` uses. A filter that is neither is
/// almost always a typo, and front ends refuse it rather than list nothing.
///
/// ```
/// use adrs_core::{Adr, AdrStatus, is_known_status_filter};
///
/// let mut adr = Adr::new(2, "Use PostgreSQL");
/// adr.status = AdrStatus::Custom("On hold".into());
/// let adrs = [adr];
///
/// assert!(is_known_status_filter("Superceded", &adrs));
/// assert!(is_known_status_filter("on hold", &adrs));
/// assert!(!is_known_status_filter("acepted", &adrs));
/// ```
pub fn is_known_status_filter(filter: &str, adrs: &[Adr]) -> bool {
    let builtin = match filter.trim().parse::<AdrStatus>() {
        Ok(AdrStatus::Custom(s)) => s.eq_ignore_ascii_case("rejected"),
        _ => true,
    };
    builtin || adrs.iter().any(|adr| status_matches(&adr.status, filter))
}

/// How [`Adr::search`] matches a query.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct SearchOptions {
    /// Search the title only.
    pub title_only: bool,
    /// Match case exactly.
    pub case_sensitive: bool,
}

impl SearchOptions {
    /// Case-insensitive search of the title and body sections.
    pub fn new() -> Self {
        Self::default()
    }

    /// Search the title only.
    pub fn title_only(mut self, yes: bool) -> Self {
        self.title_only = yes;
        self
    }

    /// Match case exactly.
    pub fn case_sensitive(mut self, yes: bool) -> Self {
        self.case_sensitive = yes;
        self
    }
}

/// A part of an ADR that [`Adr::search`] looks in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SearchSection {
    /// The title.
    Title,
    /// The context section.
    Context,
    /// The decision section.
    Decision,
    /// The consequences section.
    Consequences,
}

impl fmt::Display for SearchSection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Title => "Title",
            Self::Context => "Context",
            Self::Decision => "Decision",
            Self::Consequences => "Consequences",
        })
    }
}

/// One section of an ADR that holds the query.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SectionMatch<'a> {
    /// Which section matched.
    pub section: SearchSection,
    /// The whole text of that section, for the caller to excerpt.
    pub text: &'a str,
}

impl Adr {
    /// The sections of this ADR that contain `query` as a substring, in the
    /// order title, context, decision, consequences. Empty when none does.
    ///
    /// ```
    /// use adrs_core::{Adr, SearchOptions, SearchSection};
    ///
    /// let mut adr = Adr::new(2, "Use PostgreSQL");
    /// adr.decision = "We will use PostgreSQL 16.".into();
    ///
    /// let hits = adr.search("postgresql", &SearchOptions::new());
    /// let sections: Vec<_> = hits.iter().map(|m| m.section).collect();
    /// assert_eq!(sections, [SearchSection::Title, SearchSection::Decision]);
    /// ```
    pub fn search(&self, query: &str, options: &SearchOptions) -> Vec<SectionMatch<'_>> {
        let query = if options.case_sensitive {
            query.to_string()
        } else {
            query.to_lowercase()
        };
        let contains = |text: &str| {
            if options.case_sensitive {
                text.contains(&query)
            } else {
                text.to_lowercase().contains(&query)
            }
        };

        let mut sections = vec![(SearchSection::Title, self.title.as_str())];
        if !options.title_only {
            sections.extend([
                (SearchSection::Context, self.context.as_str()),
                (SearchSection::Decision, self.decision.as_str()),
                (SearchSection::Consequences, self.consequences.as_str()),
            ]);
        }
        sections
            .into_iter()
            .filter(|(_, text)| contains(text))
            .map(|(section, text)| SectionMatch { section, text })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use test_case::test_case;
    use time::Month;

    fn adr() -> Adr {
        let mut adr = Adr::new(3, "Cache sessions in Redis");
        adr.status = AdrStatus::Accepted;
        adr.date = Date::from_calendar_date(2026, Month::March, 10).unwrap();
        adr.tags = vec!["Caching".into(), "infra".into()];
        adr.decision_makers = vec!["Ana Lima".into()];
        adr.context = "Sessions are slow.".into();
        adr.decision = "Use Redis.".into();
        adr.consequences = "Another server to run.".into();
        adr
    }

    fn date(day: u8) -> Date {
        Date::from_calendar_date(2026, Month::March, day).unwrap()
    }

    #[test_case(AdrStatus::Accepted, "accepted" => true)]
    #[test_case(AdrStatus::Accepted, " Accepted " => true)]
    #[test_case(AdrStatus::Accepted, "proposed" => false)]
    #[test_case(AdrStatus::Superseded, "superceded" => true; "adr-tools spelling")]
    #[test_case(AdrStatus::Custom("Rejected".into()), "rejected" => true)]
    #[test_case(AdrStatus::Custom("On hold".into()), "on HOLD" => true)]
    #[test_case(AdrStatus::Custom("accepted".into()), "Accepted" => true; "custom spelled as built-in")]
    #[test_case(AdrStatus::Custom("Draft".into()), "drafts" => false)]
    fn status_filter(status: AdrStatus, filter: &str) -> bool {
        status_matches(&status, filter)
    }

    #[test]
    fn empty_filter_keeps_everything() {
        assert!(AdrFilter::new().matches(&adr()));
    }

    #[test]
    fn each_criterion_must_match() {
        let adr = adr();
        assert!(AdrFilter::new().tag("caching").matches(&adr));
        assert!(!AdrFilter::new().tag("cach").matches(&adr));
        assert!(
            AdrFilter::new()
                .since(date(10))
                .until(date(10))
                .matches(&adr)
        );
        assert!(!AdrFilter::new().since(date(11)).matches(&adr));
        assert!(!AdrFilter::new().until(date(9)).matches(&adr));
        assert!(AdrFilter::new().decider("lima").matches(&adr));
        assert!(!AdrFilter::new().decider("bob").matches(&adr));
        assert!(
            !AdrFilter::new()
                .status("accepted")
                .tag("missing")
                .matches(&adr)
        );
    }

    #[test]
    fn search_reports_matching_sections_in_order() {
        let adr = adr();
        let hits = adr.search("REDIS", &SearchOptions::new());
        assert_eq!(
            hits,
            [
                SectionMatch {
                    section: SearchSection::Title,
                    text: "Cache sessions in Redis"
                },
                SectionMatch {
                    section: SearchSection::Decision,
                    text: "Use Redis."
                },
            ]
        );
        assert!(
            adr.search("REDIS", &SearchOptions::new().case_sensitive(true))
                .is_empty()
        );
        let title_only = adr.search("redis", &SearchOptions::new().title_only(true));
        assert_eq!(title_only.len(), 1);
        assert_eq!(SearchSection::Consequences.to_string(), "Consequences");
    }
}
