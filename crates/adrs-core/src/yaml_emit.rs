//! Block-style YAML emission for frontmatter rewrites.
//!
//! `serde_norway::to_string` writes a block sequence at the same indent as
//! the mapping key that holds it:
//!
//! ```yaml
//! tags:
//! - demo
//! ```
//!
//! The built-in templates, and formatters such as Prettier, indent it:
//!
//! ```yaml
//! tags:
//!   - demo
//! ```
//!
//! [`emit_mapping`] writes the second style, so a frontmatter update leaves
//! lists the way the templates wrote them (#525). It walks the collection
//! structure itself and hands every leaf (scalars, empty collections, tagged
//! values) to `serde_norway`, so quoting and block scalars are unchanged.

use crate::Result;
use serde_norway::{Mapping, Value};

/// Spaces added per nesting level.
const STEP: usize = 2;

/// Serialize `map` as a block mapping, indenting nested sequences.
///
/// The output parses back to the same value as `serde_norway::to_string`
/// would give; only the indentation of nested collections differs.
pub(crate) fn emit_mapping(map: &Mapping) -> Result<String> {
    let mut out = String::new();
    write_mapping(&mut out, map, 0)?;
    // The frontmatter is user data: never write text that reads back as
    // something else. If the indented form does not parse to the same value
    // (an empty mapping, or a scalar this writer does not shift correctly),
    // use serde_norway's own output.
    let value = Value::Mapping(map.clone());
    match serde_norway::from_str::<Value>(&out) {
        Ok(back) if back == value => Ok(out),
        _ => Ok(serde_norway::to_string(&value)?),
    }
}

fn write_mapping(out: &mut String, map: &Mapping, indent: usize) -> Result<()> {
    for (key, value) in map {
        let nested = match value {
            Value::Mapping(inner) => !inner.is_empty(),
            Value::Sequence(inner) => !inner.is_empty(),
            _ => false,
        };
        let key_line = if nested { key_line(key)? } else { None };
        let Some(key_line) = key_line else {
            // Leaf value, or a key that needs the `? key` form: one whole
            // entry from serde_norway, shifted to this level.
            let mut entry = Mapping::new();
            entry.insert(key.clone(), value.clone());
            let text = serde_norway::to_string(&Value::Mapping(entry))?;
            push_indented(out, &text, indent);
            continue;
        };
        push_indented(out, &key_line, indent);
        match value {
            Value::Mapping(inner) => write_mapping(out, inner, indent + STEP)?,
            Value::Sequence(inner) => write_sequence(out, inner, indent + STEP)?,
            _ => unreachable!("nested is only set for mappings and sequences"),
        }
    }
    Ok(())
}

fn write_sequence(out: &mut String, seq: &[Value], indent: usize) -> Result<()> {
    for item in seq {
        let mut nested = String::new();
        match item {
            Value::Mapping(inner) if !inner.is_empty() => {
                write_mapping(&mut nested, inner, indent + STEP)?;
            }
            Value::Sequence(inner) if !inner.is_empty() => {
                write_sequence(&mut nested, inner, indent + STEP)?;
            }
            _ => {
                let text = serde_norway::to_string(&Value::Sequence(vec![item.clone()]))?;
                push_indented(out, &text, indent);
                continue;
            }
        }
        // The nested block starts with `indent + STEP` spaces; the last two
        // become the `- ` marker, so its first entry sits on the marker line.
        out.extend(std::iter::repeat_n(' ', indent));
        out.push_str("- ");
        out.push_str(&nested[indent + STEP..]);
    }
    Ok(())
}

/// `key:\n` for a key that fits on one line, as `serde_norway` quotes it.
/// `None` for a key it writes in the multi-line `? key` form.
fn key_line(key: &Value) -> Result<Option<String>> {
    let mut probe = Mapping::new();
    probe.insert(key.clone(), Value::Null);
    let text = serde_norway::to_string(&Value::Mapping(probe))?;
    let Some(head) = text.strip_suffix(" null\n") else {
        return Ok(None);
    };
    if head.contains('\n') || head.starts_with("? ") {
        return Ok(None);
    }
    Ok(Some(format!("{head}\n")))
}

/// Whether YAML reads `c` as a line break. A block scalar may hold any of
/// these unescaped, and the line after each one carries indentation.
fn is_yaml_break(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{85}' | '\u{2028}' | '\u{2029}')
}

/// Append `text`, prefixing each non-empty line with `indent` spaces.
fn push_indented(out: &mut String, text: &str, indent: usize) {
    let mut at_line_start = true;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if is_yaml_break(c) {
            out.push(c);
            // CRLF is one break.
            if c == '\r' && chars.peek() == Some(&'\n') {
                out.push('\n');
                chars.next();
            }
            at_line_start = true;
            continue;
        }
        if at_line_start {
            out.extend(std::iter::repeat_n(' ', indent));
            at_line_start = false;
        }
        out.push(c);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn emit(yaml: &str) -> String {
        let Value::Mapping(map) = serde_norway::from_str::<Value>(yaml).unwrap() else {
            panic!("test input must be a mapping");
        };
        let out = emit_mapping(&map).unwrap();
        let back: Value = serde_norway::from_str(&out).unwrap();
        assert_eq!(back, Value::Mapping(map), "emitted YAML must parse back");
        out
    }

    #[test]
    fn sequences_in_mappings_are_indented() {
        let out =
            emit("status: accepted\ntags:\n- a\n- b\nlinks:\n- target: 2\n  kind: supersedes\n");
        assert_eq!(
            out,
            "status: accepted\ntags:\n  - a\n  - b\nlinks:\n  - target: 2\n    kind: supersedes\n"
        );
    }

    #[test]
    fn scalars_match_serde_norway() {
        let yaml = "number: 2\ntitle: 'Use: Postgres'\ndate: 2024-06-01\nflag: true\nnothing: null\nquoted: '- not a list'\n";
        let Value::Mapping(map) = serde_norway::from_str::<Value>(yaml).unwrap() else {
            unreachable!()
        };
        assert_eq!(
            emit(yaml),
            serde_norway::to_string(&Value::Mapping(map)).unwrap()
        );
    }

    #[test]
    fn nested_collections_indent_at_every_level() {
        let out = emit("a:\n  b:\n  - c:\n    - d\n    - e\n    f: g\n  - - h\n    - i\n");
        assert_eq!(
            out,
            "a:\n  b:\n    - c:\n        - d\n        - e\n      f: g\n    - - h\n      - i\n"
        );
    }

    #[test]
    fn block_scalars_keep_their_content() {
        // A block scalar whose text looks like a key and a flush-left list.
        let out = emit(
            "consulted: |-\n  team:\n  - alice\n\n  - bob\nnested:\n- |-\n  x:\n  - y\n- k: |\n    line one\n    line two\n",
        );
        assert!(out.starts_with("consulted: |-\n  team:\n  - alice\n\n  - bob\n"));
        assert!(out.contains("nested:\n  - |-\n    x:\n    - y\n"));
        assert!(out.contains("  - k: |\n      line one\n      line two\n"));
    }

    #[test]
    fn empty_collections_stay_inline() {
        assert_eq!(emit("tags: []\nextra: {}\n"), "tags: []\nextra: {}\n");
    }

    #[test]
    fn tagged_and_multiline_keys_fall_back_to_serde_norway() {
        emit("custom: !thing\n- a\n- b\n");
        emit("? |-\n  two\n  lines\n: - a\n  - b\n");
        emit("? [x, y]\n: - a\n");
    }

    #[test]
    fn empty_root_mapping_round_trips() {
        assert_eq!(emit_mapping(&Mapping::new()).unwrap(), "{}\n");
    }

    /// Build `{outer: [{note: text}], top: text}` and require an exact
    /// round trip through the emitter.
    fn assert_string_round_trips(text: &str) {
        let mut inner = Mapping::new();
        inner.insert(Value::String("note".into()), Value::String(text.into()));
        let mut map = Mapping::new();
        map.insert(
            Value::String("outer".into()),
            Value::Sequence(vec![Value::Mapping(inner), Value::String(text.into())]),
        );
        map.insert(Value::String("top".into()), Value::String(text.into()));
        let out = emit_mapping(&map).unwrap();
        let back: Value = serde_norway::from_str(&out).unwrap();
        assert_eq!(back, Value::Mapping(map), "{text:?} changed:\n{out}");
        assert!(
            out.starts_with("outer:\n  - note:"),
            "{text:?} fell back to the flush-left form:\n{out}"
        );
    }

    #[test]
    fn nested_strings_with_unusual_line_breaks_round_trip() {
        for text in [
            "one\nsecond\u{2028}  third\n",
            "one\nsecond\u{2029}  third\n",
            "one\nsecond\u{85}  third\n",
            "one\r\n  two\r\n",
            "one\r  two\n",
            "  leading spaces\nthen more\n",
            "trailing\n\n\n",
            "\n\nleading blank lines",
            "tab\tand: colon\n- dash",
            "",
            " ",
            "- item",
            "key: value",
            "# comment",
        ] {
            assert_string_round_trips(text);
        }
    }
}
