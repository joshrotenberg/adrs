//! Tag suggestions for an ADR, from keywords in its text.
//!
//! A keyword heuristic, not a classifier: each category is suggested when one
//! of its keywords appears in the title or a body section, with a confidence
//! equal to the share of its keywords that matched.

use crate::Adr;

/// A tag suggested for an ADR.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct TagSuggestion {
    /// The suggested tag.
    pub tag: String,
    /// Share of the category's keywords found in the ADR, from 0 to 1.
    pub confidence: f32,
    /// The keywords that matched, in the category's order.
    pub keywords: Vec<&'static str>,
}

/// Up to `max` tags for `adr`, most confident first, leaving out tags it
/// already has (compared case-insensitively).
///
/// The title and the Context, Decision and Consequences sections are read,
/// without HTML comments or unfilled `{...}` template placeholders.
pub fn suggest_tags(adr: &Adr, max: usize) -> Vec<TagSuggestion> {
    let text = tag_analysis_text(&format!(
        "{}\n{}\n{}\n{}",
        adr.title, adr.context, adr.decision, adr.consequences
    ));

    let mut suggestions: Vec<TagSuggestion> = CATEGORIES
        .iter()
        .filter_map(|(tag, keywords)| {
            let matched: Vec<&'static str> = keywords
                .iter()
                .filter(|kw| keyword_matches(&text, kw))
                .copied()
                .collect();
            if matched.is_empty() {
                return None;
            }
            Some(TagSuggestion {
                tag: tag.to_string(),
                confidence: (matched.len() as f32 / keywords.len() as f32).min(1.0),
                keywords: matched,
            })
        })
        .collect();

    suggestions.sort_by(|a, b| b.confidence.total_cmp(&a.confidence));
    suggestions.retain(|s| !adr.tags.iter().any(|t| t.eq_ignore_ascii_case(&s.tag)));
    suggestions.truncate(max);
    suggestions
}

/// Each tag and the keywords that suggest it.
const CATEGORIES: &[(&str, &[&str])] = &[
    (
        "security",
        &[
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
        &[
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
        &[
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
        &[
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
        &[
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
        &[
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
        &[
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
        &[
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
        &[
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
        &[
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

#[cfg(test)]
mod tests {
    use super::*;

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
    fn test_suggest_tags_ranks_and_skips_existing() {
        let mut adr = Adr::new(1, "Cache sessions in Redis");
        adr.context = "Session lookups hit the database on every request.".into();
        adr.decision = "Store sessions in Redis as a cache.".into();
        adr.tags = vec!["Performance".into()];

        let tags = suggest_tags(&adr, 5);
        let names: Vec<&str> = tags.iter().map(|t| t.tag.as_str()).collect();
        assert!(names.contains(&"database"), "{names:?}");
        assert!(!names.contains(&"performance"), "{names:?}");
        assert!(tags.windows(2).all(|w| w[0].confidence >= w[1].confidence));
        let database = tags.iter().find(|t| t.tag == "database").unwrap();
        assert_eq!(database.keywords, ["database", "redis"]);

        assert_eq!(suggest_tags(&adr, 1).len(), 1);
    }
}
