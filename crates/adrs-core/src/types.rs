//! Core types for representing ADRs.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use time::Date;

/// An Architecture Decision Record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Adr {
    /// The ADR number (e.g., 1, 2, 3).
    pub number: u32,

    /// The title of the decision.
    #[serde(default)]
    pub title: String,

    /// The date the decision was made.
    #[serde(with = "date_format")]
    pub date: Date,

    /// The current status of the decision.
    pub status: AdrStatus,

    /// Links to other ADRs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<AdrLink>,

    /// People who made the decision (MADR 4.0.0).
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        rename = "decision-makers",
        deserialize_with = "string_or_vec::deserialize"
    )]
    pub decision_makers: Vec<String>,

    /// People consulted for input (MADR 4.0.0).
    /// Two-way communication - their opinions are sought.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "string_or_vec::deserialize"
    )]
    pub consulted: Vec<String>,

    /// People kept informed (MADR 4.0.0).
    /// One-way communication - they are kept up-to-date.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "string_or_vec::deserialize"
    )]
    pub informed: Vec<String>,

    /// Tags for categorization.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "string_or_vec::deserialize"
    )]
    pub tags: Vec<String>,

    /// The context section (why this decision was needed).
    #[serde(skip)]
    pub context: String,

    /// The decision section (what was decided).
    #[serde(skip)]
    pub decision: String,

    /// The consequences section (what happens as a result).
    #[serde(skip)]
    pub consequences: String,

    /// Path to the ADR file (not serialized to frontmatter).
    #[serde(skip)]
    pub path: Option<PathBuf>,
}

impl Adr {
    /// Create a new ADR with the given number and title.
    pub fn new(number: u32, title: impl Into<String>) -> Self {
        Self {
            number,
            title: title.into(),
            date: crate::parse::today(),
            status: AdrStatus::Proposed,
            links: Vec::new(),
            decision_makers: Vec::new(),
            consulted: Vec::new(),
            informed: Vec::new(),
            tags: Vec::new(),
            context: String::new(),
            decision: String::new(),
            consequences: String::new(),
            path: None,
        }
    }

    /// Returns the formatted filename for this ADR.
    ///
    /// If the title's slug is empty (a punctuation-only or emoji-only
    /// title), falls back to `untitled` so the filename never ends up with
    /// a bare trailing dash like `0005-.md`. The `{:04}-` number prefix is
    /// always present, since `Repository::renumber` parses filenames by
    /// stripping it.
    pub fn filename(&self) -> String {
        let slug = slug(&self.title);
        let slug = if slug.is_empty() { "untitled" } else { &slug };
        format!("{:04}-{}.md", self.number, slug)
    }

    /// Returns the filename to use when linking to this ADR.
    ///
    /// Prefers the actual on-disk file name over one re-derived from the
    /// title. The two can diverge when the file was created under an older
    /// slug scheme or renamed by hand, and a re-derived name points at a
    /// file that doesn't exist. Falls back to [`Adr::filename`] when the
    /// ADR has no path (not yet written to disk).
    pub fn link_filename(&self) -> String {
        self.path
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|f| f.to_str())
            .map(str::to_string)
            .unwrap_or_else(|| self.filename())
    }

    /// Returns the full title with number prefix (e.g., "1. Use Rust").
    pub fn full_title(&self) -> String {
        format!("{}. {}", self.number, self.title)
    }

    /// Add a link to another ADR.
    pub fn add_link(&mut self, link: AdrLink) {
        self.links.push(link);
    }

    /// Set the status and optionally record what this supersedes.
    pub fn set_status(&mut self, status: AdrStatus) {
        self.status = status;
    }

    /// Set the decision makers (MADR 4.0.0).
    pub fn set_decision_makers(&mut self, makers: Vec<String>) {
        self.decision_makers = makers;
    }

    /// Add a decision maker (MADR 4.0.0).
    pub fn add_decision_maker(&mut self, maker: impl Into<String>) {
        self.decision_makers.push(maker.into());
    }

    /// Set the consulted people (MADR 4.0.0).
    pub fn set_consulted(&mut self, consulted: Vec<String>) {
        self.consulted = consulted;
    }

    /// Add a consulted person (MADR 4.0.0).
    pub fn add_consulted(&mut self, person: impl Into<String>) {
        self.consulted.push(person.into());
    }

    /// Set the informed people (MADR 4.0.0).
    pub fn set_informed(&mut self, informed: Vec<String>) {
        self.informed = informed;
    }

    /// Add an informed person (MADR 4.0.0).
    pub fn add_informed(&mut self, person: impl Into<String>) {
        self.informed.push(person.into());
    }

    /// Set the tags for categorization.
    pub fn set_tags(&mut self, tags: Vec<String>) {
        self.tags = tags;
    }

    /// Add a tag for categorization.
    pub fn add_tag(&mut self, tag: impl Into<String>) {
        self.tags.push(tag.into());
    }
}

/// The status of an ADR.
///
/// Deserializing goes through [`FromStr`](std::str::FromStr), so status
/// names are case-insensitive.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum AdrStatus {
    /// The decision is proposed but not yet accepted.
    #[default]
    Proposed,

    /// The decision has been accepted.
    Accepted,

    /// The decision has been deprecated.
    Deprecated,

    /// The decision has been superseded by another.
    Superseded,

    /// The decision was considered and not adopted.
    Rejected,

    /// Custom status (for compatibility with other tools).
    #[serde(untagged)]
    Custom(String),
}

impl AdrStatus {
    /// The machine spelling used in frontmatter and JSON output: the
    /// built-in statuses in lowercase (`accepted`), a custom status as
    /// written. [`Display`](std::fmt::Display) gives the capitalized label
    /// used in rendered Markdown.
    ///
    /// ```
    /// use adrs_core::AdrStatus;
    /// assert_eq!(AdrStatus::Accepted.as_str(), "accepted");
    /// assert_eq!(AdrStatus::Accepted.to_string(), "Accepted");
    /// assert_eq!(AdrStatus::Custom("On hold".into()).as_str(), "On hold");
    /// ```
    pub fn as_str(&self) -> &str {
        match self {
            Self::Proposed => "proposed",
            Self::Accepted => "accepted",
            Self::Deprecated => "deprecated",
            Self::Superseded => "superseded",
            Self::Rejected => "rejected",
            Self::Custom(s) => s,
        }
    }
}

impl std::fmt::Display for AdrStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Proposed => write!(f, "Proposed"),
            Self::Accepted => write!(f, "Accepted"),
            Self::Deprecated => write!(f, "Deprecated"),
            Self::Superseded => write!(f, "Superseded"),
            Self::Rejected => write!(f, "Rejected"),
            Self::Custom(s) => write!(f, "{s}"),
        }
    }
}

impl std::str::FromStr for AdrStatus {
    type Err = std::convert::Infallible;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(match s.to_lowercase().as_str() {
            "proposed" => Self::Proposed,
            "accepted" => Self::Accepted,
            "deprecated" => Self::Deprecated,
            // Support both correct spelling and adr-tools typo
            "superseded" | "superceded" => Self::Superseded,
            "rejected" => Self::Rejected,
            _ => Self::Custom(s.to_string()),
        })
    }
}

impl<'de> Deserialize<'de> for AdrStatus {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Ok(s.parse().unwrap_or_else(|never| match never {}))
    }
}

/// A link between ADRs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct AdrLink {
    /// The target ADR number.
    pub target: u32,

    /// The kind of link.
    pub kind: LinkKind,

    /// Optional description of the link.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

impl AdrLink {
    /// Create a new link to another ADR.
    pub fn new(target: u32, kind: LinkKind) -> Self {
        Self {
            target,
            kind,
            description: None,
        }
    }

    /// Create a new link with a description.
    pub fn with_description(target: u32, kind: LinkKind, description: impl Into<String>) -> Self {
        Self {
            target,
            kind,
            description: Some(description.into()),
        }
    }
}

/// The kind of link between ADRs.
///
/// Serialized (frontmatter, JSON) with its machine spelling from
/// [`LinkKind::as_str`]: `supersedes`, `superseded-by`, `amends`,
/// `amended-by`, `relates-to`. [`Display`](std::fmt::Display) gives the human
/// label used in rendered Markdown (`Superseded by`).
///
/// Deserializing goes through [`FromStr`](std::str::FromStr), which reads
/// every spelling older versions and other tools write: the joined forms
/// `supersededby` / `amendedby` / `relatesto`, the labels, snake case, any
/// letter case, and the adr-tools `superceded` typo (#489).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum LinkKind {
    /// This ADR supersedes the target.
    Supersedes,

    /// This ADR is superseded by the target.
    SupersededBy,

    /// This ADR amends the target.
    Amends,

    /// This ADR is amended by the target.
    AmendedBy,

    /// This ADR relates to the target.
    RelatesTo,

    /// Custom link type (for extensibility).
    Custom(String),
}

impl Serialize for LinkKind {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for LinkKind {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Ok(s.parse().unwrap_or_else(|never| match never {}))
    }
}

impl LinkKind {
    /// The machine spelling used in frontmatter, MCP tool input and JSON
    /// output: `supersedes`, `superseded-by`, `amends`, `amended-by`,
    /// `relates-to`, or a custom kind's own text.
    ///
    /// ```
    /// use adrs_core::LinkKind;
    /// assert_eq!(LinkKind::SupersededBy.as_str(), "superseded-by");
    /// assert_eq!(LinkKind::SupersededBy.to_string(), "Superseded by");
    /// ```
    pub fn as_str(&self) -> &str {
        match self {
            Self::Supersedes => "supersedes",
            Self::SupersededBy => "superseded-by",
            Self::Amends => "amends",
            Self::AmendedBy => "amended-by",
            Self::RelatesTo => "relates-to",
            Self::Custom(s) => s,
        }
    }

    /// Whether two kinds name the same relationship, however each is spelled.
    ///
    /// Frontmatter written by hand or by older versions can hold `Amends`,
    /// `relates-to` or `Relates to`, which deserialize as [`LinkKind::Custom`]
    /// rather than the built-in variant.
    pub(crate) fn same_kind(&self, other: &Self) -> bool {
        match (self.canonical(), other.canonical()) {
            (Self::Custom(a), Self::Custom(b)) => {
                a.trim().to_lowercase() == b.trim().to_lowercase()
            }
            (a, b) => a == b,
        }
    }

    /// The built-in variant a custom spelling stands for, if any.
    fn canonical(&self) -> Self {
        let Self::Custom(name) = self else {
            return self.clone();
        };
        name.parse().unwrap_or_else(|never| match never {})
    }
}

impl std::fmt::Display for LinkKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Supersedes => write!(f, "Supersedes"),
            Self::SupersededBy => write!(f, "Superseded by"),
            Self::Amends => write!(f, "Amends"),
            Self::AmendedBy => write!(f, "Amended by"),
            Self::RelatesTo => write!(f, "Relates to"),
            Self::Custom(s) => write!(f, "{s}"),
        }
    }
}

impl std::str::FromStr for LinkKind {
    type Err = std::convert::Infallible;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        // Compare with separators removed, so `superseded-by`,
        // `superseded_by`, `Superseded by` and `supersededby` all match.
        let key: String = s
            .chars()
            .filter(|c| !matches!(c, ' ' | '-' | '_'))
            .flat_map(char::to_lowercase)
            .collect();
        Ok(match key.as_str() {
            // Support both correct spelling and adr-tools typo
            "supersedes" | "supercedes" => Self::Supersedes,
            "supersededby" | "supercededby" => Self::SupersededBy,
            "amends" => Self::Amends,
            "amendedby" => Self::AmendedBy,
            "relatesto" => Self::RelatesTo,
            _ => Self::Custom(s.to_string()),
        })
    }
}

impl LinkKind {
    /// Get the reverse link kind.
    ///
    /// For predefined link types, returns the opposite direction.
    /// For custom types, returns the same type (symmetric relation).
    ///
    /// # Examples
    /// ```
    /// use adrs_core::LinkKind;
    /// assert_eq!(LinkKind::Supersedes.reverse(), LinkKind::SupersededBy);
    /// assert_eq!(LinkKind::AmendedBy.reverse(), LinkKind::Amends);
    /// assert_eq!(LinkKind::RelatesTo.reverse(), LinkKind::RelatesTo);
    /// ```
    pub fn reverse(&self) -> Self {
        match self {
            Self::Supersedes => Self::SupersededBy,
            Self::SupersededBy => Self::Supersedes,
            Self::Amends => Self::AmendedBy,
            Self::AmendedBy => Self::Amends,
            Self::RelatesTo => Self::RelatesTo,
            Self::Custom(s) => Self::Custom(s.clone()),
        }
    }
}

/// Convert a title to a filename-safe slug.
///
/// Unicode alphanumeric characters are preserved (with Unicode-aware
/// lowercasing); everything else becomes a dash. Consecutive dashes are
/// collapsed, and leading/trailing dashes are removed. The title's own
/// script is kept (e.g. "café" -> "café", "日本語" -> "日本語") rather
/// than transliterated to ASCII: one-size-fits-all transliteration
/// produces unreadable results for Japanese, where kanji romanize via
/// Chinese pinyin readings (#370). For ASCII titles the result is
/// identical to what every previous version produced.
///
/// A title with no alphanumeric content at all (punctuation-only,
/// emoji-only) produces an empty string. Callers that need a non-empty
/// filename component must apply their own fallback; see `Adr::filename`.
fn slug(title: &str) -> String {
    title
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

/// Flexible deserialization for fields that accept either a single string or a list.
///
/// In MADR frontmatter, fields like `decision-makers` can be written as either:
/// ```yaml
/// decision-makers: alice        # single string
/// decision-makers:              # list
///   - alice
///   - bob
/// ```
/// This module handles both forms, always deserializing into `Vec<String>`.
mod string_or_vec {
    use serde::{Deserialize, Deserializer};

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum StringOrVec {
            String(String),
            Vec(Vec<String>),
        }

        // Accept a missing/null value (a `field:` line with nothing after it)
        // as an empty list, in addition to a bare string or a YAML sequence.
        match Option::<StringOrVec>::deserialize(deserializer)? {
            None => Ok(Vec::new()),
            Some(StringOrVec::String(s)) => Ok(vec![s]),
            Some(StringOrVec::Vec(v)) => Ok(v),
        }
    }
}

/// Custom date serialization format (YYYY-MM-DD).
mod date_format {
    use serde::{self, Deserialize, Deserializer, Serializer};
    use time::Date;
    use time::format_description::well_known::Iso8601;

    pub fn serialize<S>(date: &Date, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let s = date
            .format(&Iso8601::DATE)
            .map_err(serde::ser::Error::custom)?;
        serializer.serialize_str(&s)
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Date, D::Error>
    where
        D: Deserializer<'de>,
    {
        let s = String::deserialize(deserializer)?;
        Date::parse(&s, &Iso8601::DATE).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use test_case::test_case;
    use time::Month;

    // ========== Slug Tests ==========

    #[test]
    fn test_slug_basic() {
        assert_eq!(slug("Use Rust"), "use-rust");
        assert_eq!(slug("Use React for Frontend"), "use-react-for-frontend");
    }

    #[test_case("API v2.0 Design" => "api-v2-0-design"; "version numbers")]
    #[test_case("  Multiple   Spaces  " => "multiple-spaces"; "multiple spaces")]
    #[test_case("CamelCase" => "camelcase"; "camel case")]
    #[test_case("kebab-case" => "kebab-case"; "already kebab")]
    #[test_case("snake_case" => "snake-case"; "snake to kebab")]
    #[test_case("MixedCase-and_stuff" => "mixedcase-and-stuff"; "mixed")]
    #[test_case("" => ""; "empty string")]
    #[test_case("---" => ""; "only dashes")]
    #[test_case("Hello, World!" => "hello-world"; "punctuation")]
    #[test_case("C++ vs Rust" => "c-vs-rust"; "special chars")]
    #[test_case("100% Complete" => "100-complete"; "percentage")]
    #[test_case("Über Design" => "über-design"; "unicode umlaut is preserved")]
    #[test_case("日本語" => "日本語"; "japanese characters are preserved (issue #370)")]
    #[test_case("café" => "café"; "accented characters are preserved")]
    #[test_case("魚" => "魚"; "issue #367 reporter's case keeps its character")]
    #[test_case("Использовать Redis" => "использовать-redis"; "cyrillic is preserved and lowercased")]
    #[test_case("Café déjà vu" => "café-déjà-vu"; "accented latin is preserved and lowercased")]
    #[test_case("日本語のタイトル" => "日本語のタイトル"; "issue #370 reporter's script stays japanese")]
    #[test_case("Redis と 日本語" => "redis-と-日本語"; "mixed scripts in one title")]
    #[test_case("한국어 제목" => "한국어-제목"; "korean hangul is preserved")]
    #[test_case("Straße" => "straße"; "german sharp s is preserved")]
    #[test_case("Σύστημα Αρχείων" => "σύστημα-αρχείων"; "greek is preserved and lowercased")]
    #[test_case("قرار معماري" => "قرار-معماري"; "arabic rtl is preserved")]
    #[test_case("החלטה אדריכלית" => "החלטה-אדריכלית"; "hebrew rtl is preserved")]
    #[test_case("ＡＢＣ１２３" => "ａｂｃ１２３"; "fullwidth forms lowercase within their block")]
    #[test_case("v2.0 の設計" => "v2-0-の設計"; "ascii and japanese mix with punctuation")]
    #[test_case("İstanbul" => "i-stanbul"; "dotted capital i lowercases to i plus combining mark, which separates")]
    #[test_case("cafe\u{301}" => "cafe"; "decomposed accent (nfd) is a combining mark and drops; nfc keeps the accent")]
    #[test_case("a/b\\c:d*e?f\"g<h>i|j" => "a-b-c-d-e-f-g-h-i-j"; "windows-reserved characters all become separators")]
    #[test_case("???" => ""; "punctuation-only title still slugs to nothing")]
    #[test_case("🚀🚀🚀" => ""; "emoji-only title slugs to nothing")]
    #[test_case("👨‍👩‍👧" => ""; "zwj emoji sequence slugs to nothing")]
    fn test_slug_cases(input: &str) -> String {
        slug(input)
    }

    #[test]
    fn test_slug_separator_runs_collapse() {
        // An em dash flanked by spaces produces a run of dashes that the
        // pipeline's dash-collapsing must reduce to a single separator.
        let result = slug("Naïve — approach");
        assert_eq!(result, "naïve-approach");
        assert!(!result.contains("--"));
    }

    /// Alphabet for the property tests below.
    ///
    /// ASCII plus the character classes that have actually produced bugs in
    /// this crate: three-byte CJK (#370, #379), characters whose lowercase
    /// changes byte length (`\u{0130}`, `\u{00df}`, `\u{fb00}`, `\u{212a}`),
    /// combining marks, multi-byte whitespace, sigma (whose lowercase is
    /// context-sensitive), and a four-byte astral character.
    ///
    /// Generators restricted to `[a-zA-Z]` cannot produce any of the panics
    /// this crate has shipped, so they are worth almost nothing here.
    pub(super) const PROP_ALPHABET: &str = "[a-zA-Z0-9 あい日本語İßﬀḰ̈　 Σς🦀]{1,50}";

    proptest! {
        #[test]
        fn test_slug_never_starts_or_ends_with_dash(s in PROP_ALPHABET) {
            let result = slug(&s);
            if !result.is_empty() {
                prop_assert!(!result.starts_with('-'), "Slug starts with dash: {}", result);
                prop_assert!(!result.ends_with('-'), "Slug ends with dash: {}", result);
            }
        }

        #[test]
        fn test_slug_no_consecutive_dashes(s in "\\PC{1,100}") {
            let result = slug(&s);
            prop_assert!(!result.contains("--"), "Slug has consecutive dashes: {}", result);
        }

        #[test]
        fn test_slug_only_lowercase_alphanumeric_and_dashes(s in "\\PC{1,100}") {
            let result = slug(&s);
            for c in result.chars() {
                prop_assert!(
                    c == '-' || c.is_alphanumeric(),
                    "Invalid character in slug: {} (from {})", c, result
                );
            }
            // Lowercasing is exhaustive: re-lowercasing the slug changes
            // nothing. Uppercase characters with no lowercase mapping
            // (e.g. mathematical script letters like 𝒥) pass through
            // unchanged and satisfy this by definition.
            prop_assert_eq!(
                result.to_lowercase(), result,
                "Slug is not a fixed point of to_lowercase()"
            );
        }

        #[test]
        fn test_slug_ascii_input_gives_ascii_slug(s in "[ -~]{1,100}") {
            // Every existing repository's filenames depend on ASCII titles
            // producing the same ASCII slugs as previous versions.
            let result = slug(&s);
            prop_assert!(result.is_ascii(), "ASCII input produced non-ASCII slug: {}", result);
        }

        #[test]
        fn test_slug_idempotent(s in "\\PC{1,100}") {
            // Slugging a slug changes nothing, so a filename derived from a
            // slug can itself be safely re-slugged.
            let once = slug(&s);
            prop_assert_eq!(slug(&once), once);
        }

        #[test]
        fn test_slug_nonempty_when_input_has_alphanumeric(s in "\\PC{1,100}") {
            // The #367 guarantee, generalized: any title with at least one
            // alphanumeric character produces a non-empty slug, so the
            // `untitled` fallback only ever covers punctuation/emoji-only
            // titles.
            prop_assume!(s.chars().any(char::is_alphanumeric));
            let result = slug(&s);
            prop_assert!(!result.is_empty(), "Slug is empty for input with alphanumerics: {:?}", s);
        }

        #[test]
        fn test_filename_shape_for_arbitrary_titles(title in "\\PC{0,80}", n in 1u32..=99999) {
            // Whatever the title, the filename keeps the parseable
            // `{:04}-` prefix, the `.md` extension, no path separators,
            // and no trailing dash before the extension.
            let filename = Adr::new(n, title.as_str()).filename();
            prop_assert!(filename.starts_with(&format!("{:04}-", n)), "Bad prefix: {}", filename);
            prop_assert!(filename.ends_with(".md"), "Bad extension: {}", filename);
            prop_assert!(!filename.contains('/') && !filename.contains('\\'), "Path separator in filename: {}", filename);
            let stem = &filename[..filename.len() - 3];
            prop_assert!(!stem.ends_with('-'), "Trailing dash before extension: {}", filename);
        }
    }

    // ========== Adr Tests ==========

    #[test]
    fn test_adr_new() {
        let adr = Adr::new(1, "Use Rust");
        assert_eq!(adr.number, 1);
        assert_eq!(adr.title, "Use Rust");
        assert_eq!(adr.status, AdrStatus::Proposed);
        assert!(adr.links.is_empty());
        assert!(adr.context.is_empty());
        assert!(adr.decision.is_empty());
        assert!(adr.consequences.is_empty());
        assert!(adr.path.is_none());
    }

    #[test_case(1, "Use Rust" => "0001-use-rust.md"; "single digit")]
    #[test_case(42, "API Design Guidelines" => "0042-api-design-guidelines.md"; "two digits")]
    #[test_case(999, "Last Decision" => "0999-last-decision.md"; "three digits")]
    #[test_case(9999, "Max Normal" => "9999-max-normal.md"; "four digits")]
    #[test_case(10000, "Beyond Four Digits" => "10000-beyond-four-digits.md"; "five digits")]
    #[test_case(5, "魚" => "0005-魚.md"; "issue #367 case keeps its character")]
    #[test_case(3, "Использовать Redis" => "0003-использовать-redis.md"; "cyrillic title")]
    #[test_case(4, "Café déjà vu" => "0004-café-déjà-vu.md"; "accented latin title")]
    #[test_case(5, "日本語のタイトル" => "0005-日本語のタイトル.md"; "issue #370 japanese title preserved")]
    #[test_case(6, "قرار معماري" => "0006-قرار-معماري.md"; "arabic rtl title")]
    #[test_case(1, "???" => "0001-untitled.md"; "punctuation-only title falls back to untitled")]
    #[test_case(2, "!!! ... ---" => "0002-untitled.md"; "another punctuation-only title falls back")]
    #[test_case(3, "🚀" => "0003-untitled.md"; "emoji-only title falls back to untitled")]
    #[test_case(4, "👨‍👩‍👧" => "0004-untitled.md"; "zwj emoji sequence falls back to untitled")]
    fn test_adr_filename(number: u32, title: &str) -> String {
        Adr::new(number, title).filename()
    }

    #[test]
    fn test_adr_filename_fallback_never_leaves_trailing_dash() {
        // The number prefix ("{:04}-") must stay intact even when the slug
        // is empty, since `Repository::renumber` parses filenames with
        // `strip_prefix("{from:04}-")`.
        let filename = Adr::new(7, "???").filename();
        assert_eq!(filename, "0007-untitled.md");
        assert!(!filename.ends_with("-.md"));
        assert!(filename.starts_with("0007-"));
    }

    #[test]
    fn test_adr_full_title() {
        let adr = Adr::new(1, "Use Rust");
        assert_eq!(adr.full_title(), "1. Use Rust");

        let adr = Adr::new(42, "API Design");
        assert_eq!(adr.full_title(), "42. API Design");
    }

    #[test]
    fn test_adr_add_link() {
        let mut adr = Adr::new(1, "Use Rust");
        adr.add_link(AdrLink::new(2, LinkKind::Supersedes));

        assert_eq!(adr.links.len(), 1);
        assert_eq!(adr.links[0].target, 2);
        assert_eq!(adr.links[0].kind, LinkKind::Supersedes);
    }

    #[test]
    fn test_adr_set_status() {
        let mut adr = Adr::new(1, "Use Rust");
        assert_eq!(adr.status, AdrStatus::Proposed);

        adr.set_status(AdrStatus::Accepted);
        assert_eq!(adr.status, AdrStatus::Accepted);

        adr.set_status(AdrStatus::Superseded);
        assert_eq!(adr.status, AdrStatus::Superseded);
    }

    proptest! {
        #[test]
        fn test_adr_filename_always_ends_with_md(number in 1u32..100000, title in PROP_ALPHABET) {
            let adr = Adr::new(number, &title);
            prop_assert!(adr.filename().ends_with(".md"));
        }

        #[test]
        fn test_adr_filename_starts_with_padded_number(number in 1u32..10000, title in PROP_ALPHABET) {
            let adr = Adr::new(number, &title);
            let filename = adr.filename();
            let prefix: String = filename.chars().take(4).collect();
            prop_assert_eq!(prefix, format!("{:04}", number));
        }
    }

    // ========== AdrStatus Tests ==========

    #[test_case(AdrStatus::Proposed => "Proposed")]
    #[test_case(AdrStatus::Accepted => "Accepted")]
    #[test_case(AdrStatus::Deprecated => "Deprecated")]
    #[test_case(AdrStatus::Superseded => "Superseded")]
    #[test_case(AdrStatus::Custom("Draft".into()) => "Draft")]
    #[test_case(AdrStatus::Custom("In Review".into()) => "In Review")]
    fn test_status_display(status: AdrStatus) -> String {
        status.to_string()
    }

    #[test_case("proposed" => AdrStatus::Proposed; "lowercase proposed")]
    #[test_case("PROPOSED" => AdrStatus::Proposed; "uppercase proposed")]
    #[test_case("Proposed" => AdrStatus::Proposed; "mixed case proposed")]
    #[test_case("accepted" => AdrStatus::Accepted; "lowercase accepted")]
    #[test_case("ACCEPTED" => AdrStatus::Accepted; "uppercase accepted")]
    #[test_case("deprecated" => AdrStatus::Deprecated; "lowercase deprecated")]
    #[test_case("superseded" => AdrStatus::Superseded; "lowercase superseded")]
    #[test_case("draft" => AdrStatus::Custom("draft".into()); "custom draft")]
    #[test_case("in-review" => AdrStatus::Custom("in-review".into()); "custom in review")]
    fn test_status_parse(input: &str) -> AdrStatus {
        input.parse().unwrap()
    }

    #[test]
    fn test_status_default() {
        assert_eq!(AdrStatus::default(), AdrStatus::Proposed);
    }

    #[test]
    fn test_status_roundtrip_standard() {
        for status in [
            AdrStatus::Proposed,
            AdrStatus::Accepted,
            AdrStatus::Deprecated,
            AdrStatus::Superseded,
        ] {
            let s = status.to_string();
            let parsed: AdrStatus = s.parse().unwrap();
            assert_eq!(parsed, status);
        }
    }

    #[test_case("rejected"; "lowercase")]
    #[test_case("Rejected"; "capitalized")]
    #[test_case("REJECTED"; "uppercase")]
    fn test_status_rejected_has_one_spelling(input: &str) {
        let parsed: AdrStatus = input.parse().unwrap();
        assert_eq!(parsed, AdrStatus::Rejected);
        assert_eq!(parsed.to_string(), "Rejected");
    }

    #[test_case("\"accepted\"" => AdrStatus::Accepted; "lowercase builtin")]
    #[test_case("\"Accepted\"" => AdrStatus::Accepted; "capitalized builtin")]
    #[test_case("\"rejected\"" => AdrStatus::Rejected; "rejected")]
    #[test_case("\"Ébauche\"" => AdrStatus::Custom("Ébauche".into()); "other custom kept")]
    fn test_status_deserialize(json: &str) -> AdrStatus {
        serde_json::from_str(json).unwrap()
    }

    // ========== LinkKind Tests ==========

    #[test_case(LinkKind::Supersedes => "Supersedes")]
    #[test_case(LinkKind::SupersededBy => "Superseded by")]
    #[test_case(LinkKind::Amends => "Amends")]
    #[test_case(LinkKind::AmendedBy => "Amended by")]
    #[test_case(LinkKind::RelatesTo => "Relates to")]
    #[test_case(LinkKind::Custom("Extends".into()) => "Extends")]
    fn test_link_kind_display(kind: LinkKind) -> String {
        kind.to_string()
    }

    #[test_case("supersedes" => LinkKind::Supersedes; "lowercase supersedes")]
    #[test_case("Supersedes" => LinkKind::Supersedes; "mixed case supersedes")]
    #[test_case("superseded by" => LinkKind::SupersededBy; "superseded by space")]
    #[test_case("superseded-by" => LinkKind::SupersededBy; "superseded by dash")]
    #[test_case("amends" => LinkKind::Amends; "amends")]
    #[test_case("amended by" => LinkKind::AmendedBy; "amended by space")]
    #[test_case("amended-by" => LinkKind::AmendedBy; "amended by dash")]
    #[test_case("relates to" => LinkKind::RelatesTo; "relates to space")]
    #[test_case("relates-to" => LinkKind::RelatesTo; "relates to dash")]
    #[test_case("extends" => LinkKind::Custom("extends".into()); "custom extends")]
    fn test_link_kind_parse(input: &str) -> LinkKind {
        input.parse().unwrap()
    }

    // ========== AdrLink Tests ==========

    #[test]
    fn test_adr_link_new() {
        let link = AdrLink::new(5, LinkKind::Supersedes);
        assert_eq!(link.target, 5);
        assert_eq!(link.kind, LinkKind::Supersedes);
        assert!(link.description.is_none());
    }

    #[test]
    fn test_adr_link_with_description() {
        let link = AdrLink::with_description(3, LinkKind::Amends, "Clarifies the API design");
        assert_eq!(link.target, 3);
        assert_eq!(link.kind, LinkKind::Amends);
        assert_eq!(link.description, Some("Clarifies the API design".into()));
    }

    // ========== Serialization Tests ==========

    #[test]
    fn test_adr_yaml_roundtrip() {
        let mut adr = Adr::new(1, "Use Rust");
        adr.status = AdrStatus::Accepted;
        adr.date = time::Date::from_calendar_date(2024, Month::March, 15).unwrap();
        adr.add_link(AdrLink::new(2, LinkKind::Supersedes));

        let yaml = serde_norway::to_string(&adr).unwrap();
        let parsed: Adr = serde_norway::from_str(&yaml).unwrap();

        assert_eq!(parsed.number, adr.number);
        assert_eq!(parsed.title, adr.title);
        assert_eq!(parsed.status, adr.status);
        assert_eq!(parsed.date, adr.date);
        assert_eq!(parsed.links.len(), 1);
    }

    #[test]
    fn test_status_yaml_serialization() {
        assert_eq!(
            serde_norway::to_string(&AdrStatus::Accepted)
                .unwrap()
                .trim(),
            "accepted"
        );
        assert_eq!(
            serde_norway::to_string(&AdrStatus::Proposed)
                .unwrap()
                .trim(),
            "proposed"
        );
    }

    #[test]
    fn test_link_kind_yaml_serialization() {
        assert_eq!(
            serde_norway::to_string(&LinkKind::Supersedes)
                .unwrap()
                .trim(),
            "supersedes"
        );
        assert_eq!(
            serde_norway::to_string(&LinkKind::SupersededBy)
                .unwrap()
                .trim(),
            "superseded-by"
        );
    }

    #[test_case("superseded-by"; "kebab")]
    #[test_case("supersededby"; "joined, written before 0.15")]
    #[test_case("SupersededBy"; "variant name")]
    #[test_case("superseded_by"; "snake")]
    #[test_case("Superseded by"; "label")]
    #[test_case("superceded-by"; "adr-tools typo")]
    fn test_link_kind_reads_every_spelling(input: &str) {
        let kind: LinkKind = serde_norway::from_str(input).unwrap();
        assert_eq!(kind, LinkKind::SupersededBy);
        assert_eq!(
            serde_norway::to_string(&kind).unwrap().trim(),
            "superseded-by"
        );
    }

    #[test]
    fn test_link_kind_custom_keeps_its_text() {
        let kind: LinkKind = serde_norway::from_str("Extends").unwrap();
        assert_eq!(kind, LinkKind::Custom("Extends".into()));
        assert_eq!(serde_norway::to_string(&kind).unwrap().trim(), "Extends");
    }

    #[test]
    fn test_link_kind_reverse() {
        assert_eq!(LinkKind::Supersedes.reverse(), LinkKind::SupersededBy);
        assert_eq!(LinkKind::SupersededBy.reverse(), LinkKind::Supersedes);
        assert_eq!(LinkKind::Amends.reverse(), LinkKind::AmendedBy);
        assert_eq!(LinkKind::AmendedBy.reverse(), LinkKind::Amends);
        assert_eq!(LinkKind::RelatesTo.reverse(), LinkKind::RelatesTo);
        assert_eq!(
            LinkKind::Custom("Extends".into()).reverse(),
            LinkKind::Custom("Extends".into())
        );
    }

    // ========== MADR 4.0.0 Tests ==========

    #[test]
    fn test_adr_new_has_empty_madr_fields() {
        let adr = Adr::new(1, "Test");
        assert!(adr.decision_makers.is_empty());
        assert!(adr.consulted.is_empty());
        assert!(adr.informed.is_empty());
    }

    #[test]
    fn test_adr_add_decision_maker() {
        let mut adr = Adr::new(1, "Test");
        adr.add_decision_maker("Alice");
        adr.add_decision_maker("Bob");

        assert_eq!(adr.decision_makers, vec!["Alice", "Bob"]);
    }

    #[test]
    fn test_adr_set_decision_makers() {
        let mut adr = Adr::new(1, "Test");
        adr.set_decision_makers(vec!["Alice".into(), "Bob".into()]);

        assert_eq!(adr.decision_makers, vec!["Alice", "Bob"]);
    }

    #[test]
    fn test_adr_add_consulted() {
        let mut adr = Adr::new(1, "Test");
        adr.add_consulted("Carol");

        assert_eq!(adr.consulted, vec!["Carol"]);
    }

    #[test]
    fn test_adr_add_informed() {
        let mut adr = Adr::new(1, "Test");
        adr.add_informed("Dave");
        adr.add_informed("Eve");

        assert_eq!(adr.informed, vec!["Dave", "Eve"]);
    }

    #[test]
    fn test_adr_set_tags() {
        let mut adr = Adr::new(1, "Test");
        adr.set_tags(vec!["security".into(), "api".into()]);

        assert_eq!(adr.tags, vec!["security", "api"]);
    }

    #[test]
    fn test_adr_add_tag() {
        let mut adr = Adr::new(1, "Test");
        adr.add_tag("security");
        adr.add_tag("api");

        assert_eq!(adr.tags, vec!["security", "api"]);
    }

    #[test]
    fn test_madr_yaml_roundtrip() {
        let mut adr = Adr::new(1, "Use MADR Format");
        adr.status = AdrStatus::Accepted;
        adr.date = time::Date::from_calendar_date(2024, Month::September, 15).unwrap();
        adr.set_decision_makers(vec!["Alice".into(), "Bob".into()]);
        adr.set_consulted(vec!["Carol".into()]);
        adr.set_informed(vec!["Dave".into(), "Eve".into()]);

        let yaml = serde_norway::to_string(&adr).unwrap();
        let parsed: Adr = serde_norway::from_str(&yaml).unwrap();

        assert_eq!(parsed.decision_makers, vec!["Alice", "Bob"]);
        assert_eq!(parsed.consulted, vec!["Carol"]);
        assert_eq!(parsed.informed, vec!["Dave", "Eve"]);
    }

    #[test]
    fn test_madr_yaml_field_names() {
        let mut adr = Adr::new(1, "Test");
        adr.set_decision_makers(vec!["Alice".into()]);

        let yaml = serde_norway::to_string(&adr).unwrap();
        // Verify hyphenated field name in YAML
        assert!(
            yaml.contains("decision-makers:"),
            "YAML should use hyphenated field name"
        );
    }

    #[test]
    fn test_madr_empty_fields_not_serialized() {
        let adr = Adr::new(1, "Test");
        let yaml = serde_norway::to_string(&adr).unwrap();

        // Empty MADR fields should not appear in YAML
        assert!(
            !yaml.contains("decision-makers"),
            "Empty decision-makers should not be serialized"
        );
        assert!(
            !yaml.contains("consulted"),
            "Empty consulted should not be serialized"
        );
        assert!(
            !yaml.contains("informed"),
            "Empty informed should not be serialized"
        );
    }

    #[test]
    fn test_madr_parse_from_yaml() {
        let yaml = r#"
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
"#;
        let adr: Adr = serde_norway::from_str(yaml).unwrap();

        assert_eq!(adr.number, 1);
        assert_eq!(adr.title, "Use MADR Format");
        assert_eq!(adr.decision_makers, vec!["Alice", "Bob"]);
        assert_eq!(adr.consulted, vec!["Carol"]);
        assert_eq!(adr.informed, vec!["Dave"]);
    }

    // ========== String-or-Vec Deserialization Tests ==========

    #[test]
    fn test_decision_makers_as_string() {
        let yaml = r#"
number: 1
title: Test
date: 2024-09-15
status: accepted
decision-makers: alice
"#;
        let adr: Adr = serde_norway::from_str(yaml).unwrap();
        assert_eq!(adr.decision_makers, vec!["alice"]);
    }

    #[test]
    fn test_consulted_as_string() {
        let yaml = r#"
number: 1
title: Test
date: 2024-09-15
status: accepted
consulted: bob
"#;
        let adr: Adr = serde_norway::from_str(yaml).unwrap();
        assert_eq!(adr.consulted, vec!["bob"]);
    }

    #[test]
    fn test_informed_as_string() {
        let yaml = r#"
number: 1
title: Test
date: 2024-09-15
status: accepted
informed: carol
"#;
        let adr: Adr = serde_norway::from_str(yaml).unwrap();
        assert_eq!(adr.informed, vec!["carol"]);
    }

    #[test]
    fn test_tags_as_string() {
        let yaml = r#"
number: 1
title: Test
date: 2024-09-15
status: accepted
tags: architecture
"#;
        let adr: Adr = serde_norway::from_str(yaml).unwrap();
        assert_eq!(adr.tags, vec!["architecture"]);
    }

    #[test]
    fn test_string_or_vec_fields_still_accept_lists() {
        let yaml = r#"
number: 1
title: Test
date: 2024-09-15
status: accepted
decision-makers:
  - alice
  - bob
tags:
  - arch
  - security
"#;
        let adr: Adr = serde_norway::from_str(yaml).unwrap();
        assert_eq!(adr.decision_makers, vec!["alice", "bob"]);
        assert_eq!(adr.tags, vec!["arch", "security"]);
    }

    #[test]
    fn test_string_or_vec_fields_default_when_absent() {
        let yaml = r#"
number: 1
title: Test
date: 2024-09-15
status: accepted
"#;
        let adr: Adr = serde_norway::from_str(yaml).unwrap();
        assert!(adr.decision_makers.is_empty());
        assert!(adr.consulted.is_empty());
        assert!(adr.informed.is_empty());
        assert!(adr.tags.is_empty());
    }

    #[test]
    fn test_string_or_vec_fields_null_value() {
        // The MADR bare template historically emitted `field:` with no value
        // (YAML null). Those must deserialize to empty lists, not error (#264).
        let yaml = r#"
number: 1
title: Test
date: 2024-09-15
status: accepted
decision-makers:
consulted:
informed:
tags:
"#;
        let adr: Adr = serde_norway::from_str(yaml).unwrap();
        assert!(adr.decision_makers.is_empty());
        assert!(adr.consulted.is_empty());
        assert!(adr.informed.is_empty());
        assert!(adr.tags.is_empty());
    }
}

#[cfg(test)]
mod prop_alphabet_guard {
    use super::tests::PROP_ALPHABET;

    /// Guards the guard: if someone narrows `PROP_ALPHABET` back to ASCII, the
    /// property tests above keep passing while testing nothing that matters.
    #[test]
    fn generator_actually_emits_non_ascii() {
        use proptest::strategy::{Strategy, ValueTree};
        use proptest::test_runner::TestRunner;

        let mut runner = TestRunner::deterministic();
        let strategy = proptest::string::string_regex(PROP_ALPHABET).unwrap();
        let non_ascii = (0..300)
            .filter(|_| !strategy.new_tree(&mut runner).unwrap().current().is_ascii())
            .count();

        assert!(
            non_ascii > 150,
            "PROP_ALPHABET should mostly produce non-ASCII, got {non_ascii}/300"
        );
    }
}
