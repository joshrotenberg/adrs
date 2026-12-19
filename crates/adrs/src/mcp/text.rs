//! Text analysis for placeholder detection and tag suggestions.

/// Headings of the sections that still hold `{...}` template placeholders.
///
/// Frontmatter, fenced code and HTML comments are skipped, and so is any
/// `{...}` that appears in `supplied`, the text the caller provided.
pub(super) fn placeholder_sections(content: &str, supplied: &[&str]) -> Vec<String> {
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
pub(super) fn tag_analysis_text(text: &str) -> String {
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
pub(super) fn keyword_matches(text: &str, keyword: &str) -> bool {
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

    #[test]
    fn test_placeholder_sections_skips_inline_code() {
        let content = "## Example\n\nUse `GET /users/{id}`.\n\n## Options\n\n* {option}\n";
        assert_eq!(placeholder_sections(content, &[]), ["Options"]);
    }

    #[test]
    fn test_placeholder_sections_tracks_fence_length() {
        let content = "## Context\n\n````md\n```\n{inside}\n````\n\n## Options\n\n* {option}\n";
        assert_eq!(placeholder_sections(content, &[]), ["Options"]);
    }
}
