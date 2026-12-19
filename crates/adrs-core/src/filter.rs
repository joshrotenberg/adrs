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
    /// The tags, one per line.
    Tags,
    /// Decision makers, consulted and informed, one per line.
    People,
    /// The rest of the file, such as MADR's Considered Options. Only
    /// searched by [`Adr::search_with_body`].
    Body,
}

impl fmt::Display for SearchSection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Title => "Title",
            Self::Context => "Context",
            Self::Decision => "Decision",
            Self::Consequences => "Consequences",
            Self::Tags => "Tags",
            Self::People => "People",
            Self::Body => "Body",
        })
    }
}

/// One section of an ADR that holds a query word.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SectionMatch<'a> {
    /// Which section matched.
    pub section: SearchSection,
    /// The whole text of that section, for the caller to excerpt.
    pub text: std::borrow::Cow<'a, str>,
    /// The first query word found in it, as typed, to centre an excerpt on.
    pub word: &'a str,
}

impl Adr {
    /// Search the title, the context, decision and consequences sections,
    /// the tags and the people.
    ///
    /// The query is split into words, and the ADR matches when every word
    /// appears in at least one of those parts, so `kafka retention` finds an
    /// ADR with `Kafka` in its title and `retention` in its decision. Returns
    /// the parts that hold any word, in the order above, or nothing when the
    /// ADR does not match. A query with no words matches every title.
    ///
    /// ```
    /// use adrs_core::{Adr, SearchOptions, SearchSection};
    ///
    /// let mut adr = Adr::new(2, "Use PostgreSQL");
    /// adr.decision = "We will run version 16.".into();
    ///
    /// let hits = adr.search("postgresql 16", &SearchOptions::new());
    /// let sections: Vec<_> = hits.iter().map(|m| m.section).collect();
    /// assert_eq!(sections, [SearchSection::Title, SearchSection::Decision]);
    /// assert!(adr.search("postgresql 17", &SearchOptions::new()).is_empty());
    /// ```
    pub fn search<'a>(&'a self, query: &'a str, options: &SearchOptions) -> Vec<SectionMatch<'a>> {
        self.search_parts(query, options, None)
    }

    /// [`Adr::search`], also looking in `body`, the file's full text, for
    /// sections the parser does not keep (MADR's Considered Options, Pros and
    /// Cons, More Information). `body` is reported as
    /// [`SearchSection::Body`] only when it holds a word no other part does.
    pub fn search_with_body<'a>(
        &'a self,
        query: &'a str,
        options: &SearchOptions,
        body: &'a str,
    ) -> Vec<SectionMatch<'a>> {
        self.search_parts(query, options, Some(body))
    }

    fn search_parts<'a>(
        &'a self,
        query: &'a str,
        options: &SearchOptions,
        body: Option<&'a str>,
    ) -> Vec<SectionMatch<'a>> {
        use std::borrow::Cow;

        let mut words: Vec<&str> = query.split_whitespace().collect();
        if words.is_empty() {
            words.push("");
        }
        let fold = |text: &str| {
            if options.case_sensitive {
                text.to_string()
            } else {
                text.to_lowercase()
            }
        };
        let folded: Vec<String> = words.iter().map(|w| fold(w)).collect();

        let mut parts: Vec<(SearchSection, Cow<'a, str>)> =
            vec![(SearchSection::Title, Cow::Borrowed(self.title.as_str()))];
        if !options.title_only {
            parts.extend([
                (SearchSection::Context, Cow::Borrowed(self.context.as_str())),
                (
                    SearchSection::Decision,
                    Cow::Borrowed(self.decision.as_str()),
                ),
                (
                    SearchSection::Consequences,
                    Cow::Borrowed(self.consequences.as_str()),
                ),
                (SearchSection::Tags, Cow::Owned(self.tags.join("\n"))),
                (
                    SearchSection::People,
                    Cow::Owned(
                        [&self.decision_makers, &self.consulted, &self.informed]
                            .into_iter()
                            .flatten()
                            .map(String::as_str)
                            .collect::<Vec<_>>()
                            .join("\n"),
                    ),
                ),
            ]);
        }

        // For each part, which words it holds.
        let holds = |text: &str| -> Vec<bool> {
            let text = fold(text);
            folded.iter().map(|w| text.contains(w.as_str())).collect()
        };
        let mut found = vec![false; words.len()];
        let mut matches = Vec::new();
        for (section, text) in parts {
            let held = holds(&text);
            if let Some(first) = held.iter().position(|&h| h) {
                for (f, h) in found.iter_mut().zip(&held) {
                    *f |= *h;
                }
                matches.push(SectionMatch {
                    section,
                    text,
                    word: words[first],
                });
            }
        }
        if let (Some(body), false) = (body, options.title_only) {
            let held = holds(body);
            if let Some(first) = held.iter().zip(&found).position(|(&h, &f)| h && !f) {
                for (f, h) in found.iter_mut().zip(&held) {
                    *f |= *h;
                }
                matches.push(SectionMatch {
                    section: SearchSection::Body,
                    text: Cow::Borrowed(body),
                    word: words[first],
                });
            }
        }

        if found.iter().all(|&f| f) {
            matches
        } else {
            Vec::new()
        }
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
        let found: Vec<_> = hits.iter().map(|m| (m.section, &*m.text, m.word)).collect();
        assert_eq!(
            found,
            [
                (SearchSection::Title, "Cache sessions in Redis", "REDIS"),
                (SearchSection::Decision, "Use Redis.", "REDIS"),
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

    #[test]
    fn every_word_must_appear_somewhere() {
        let adr = adr();
        let sections = |q: &str| -> Vec<SearchSection> {
            adr.search(q, &SearchOptions::new())
                .iter()
                .map(|m| m.section)
                .collect()
        };
        // Words spread over title and consequences.
        assert_eq!(
            sections("redis  server"),
            [
                SearchSection::Title,
                SearchSection::Decision,
                SearchSection::Consequences
            ]
        );
        assert!(sections("redis kafka").is_empty());
        // Metadata is searched.
        assert_eq!(sections("caching"), [SearchSection::Tags]);
        assert_eq!(sections("lima"), [SearchSection::People]);
        // An empty query keeps the old behaviour: every title matches.
        assert_eq!(
            sections(""),
            [
                SearchSection::Title,
                SearchSection::Context,
                SearchSection::Decision,
                SearchSection::Consequences,
                SearchSection::Tags,
                SearchSection::People
            ]
        );
    }

    #[test]
    fn body_is_reported_only_for_words_found_nowhere_else() {
        let adr = adr();
        let body = "# Cache sessions in Redis\n\n## Considered Options\n\n* Memcached\n";
        let options = SearchOptions::new();
        let sections = |q: &str| -> Vec<SearchSection> {
            adr.search_with_body(q, &options, body)
                .iter()
                .map(|m| m.section)
                .collect()
        };
        assert_eq!(
            sections("redis"),
            [SearchSection::Title, SearchSection::Decision]
        );
        assert_eq!(sections("memcached"), [SearchSection::Body]);
        assert_eq!(
            sections("redis memcached"),
            [
                SearchSection::Title,
                SearchSection::Decision,
                SearchSection::Body
            ]
        );
        assert!(adr.search("memcached", &options).is_empty());
    }
}
