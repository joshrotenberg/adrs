//! Changing an ADR's title: [`Repository::retitle`].

use crate::fsutil::{FileWrite, commit, write_all_atomic};
use crate::{Adr, Error, Repository, Result};
use regex::Regex;
use std::fs;
use std::path::PathBuf;

/// Describes what [`Repository::retitle`] changed.
#[derive(Debug, Default, Clone)]
#[non_exhaustive]
pub struct RetitleResult {
    /// The ADR's number.
    pub number: u32,
    /// The title before the change.
    pub old_title: String,
    /// The title after the change.
    pub new_title: String,
    /// The file's path after the change: renamed when the title's slug changed.
    pub path: PathBuf,
    /// The old and new paths, when the file was renamed.
    pub renamed_file: Option<(PathBuf, PathBuf)>,
    /// True when the frontmatter `title` field was rewritten (NextGen mode).
    pub frontmatter_updated: bool,
    /// True when the H1 heading was rewritten. A heading that is neither
    /// `# N. Old title` nor `# Old title`, as a custom template may write,
    /// is left alone.
    pub h1_updated: bool,
    /// Other ADRs whose markdown links to this one were rewritten: the target
    /// to the new file name, and link text of the form `N. Old title` to
    /// `N. New title`.
    pub updated_references: Vec<PathBuf>,
    /// Files outside the ADR directory that still mention the old file name.
    /// Informational only -- never rewritten.
    pub prose_warnings: Vec<PathBuf>,
}

impl Repository {
    /// Change the title of ADR `number`.
    ///
    /// Rewrites the title in the ADR's frontmatter and H1 heading, renames the
    /// file when the title's slug changes, and rewrites markdown links to it in
    /// other ADRs. Every check runs and every new file content is computed
    /// before anything is written; the writes and the rename are then applied
    /// together, and a failure puts everything back.
    ///
    /// Refused when the title is empty or spans lines, when `number` is not
    /// found or is held by more than one ADR, and when another file already
    /// has the new file name.
    pub fn retitle(&self, number: u32, new_title: &str) -> Result<RetitleResult> {
        let new_title = new_title.trim();
        if new_title.is_empty() || new_title.contains(['\n', '\r']) {
            return Err(Error::InvalidFormat {
                path: PathBuf::new(),
                reason: "the title must be a single, non-empty line".into(),
            });
        }

        let all = self.list()?;
        let holders: Vec<&Adr> = all.iter().filter(|a| a.number == number).collect();
        let adr = match holders.as_slice() {
            [] => return Err(Error::AdrNotFound(number.to_string())),
            [one] => (*one).clone(),
            _ => {
                return Err(Error::InvalidNumber(format!(
                    "ADR number {number} is used by more than one file; renumber one first"
                )));
            }
        };
        let old_path = adr.path.clone().ok_or_else(|| Error::InvalidFormat {
            path: PathBuf::new(),
            reason: format!("ADR {number} has no on-disk path"),
        })?;
        let old_title = adr.title.clone();

        let original = fs::read_to_string(&old_path)?;
        let (content, frontmatter_updated) = rewrite_frontmatter_title(&original, new_title);
        let (content, h1_updated) = rewrite_h1_title(&content, number, &old_title, new_title);

        let old_filename = adr.link_filename();
        let mut renamed = adr.clone();
        renamed.title = new_title.to_string();
        let new_filename = renamed.filename();
        let new_path = self.adr_path().join(&new_filename);
        let rename = new_filename != old_filename;
        if rename && fs::symlink_metadata(&new_path).is_ok() {
            return Err(Error::InvalidFormat {
                path: new_path.clone(),
                reason: "a file with the new title's name already exists".into(),
            });
        }

        let old_text = format!("{number}. {old_title}");
        let new_text = format!("{number}. {new_title}");
        let mut updated_references = Vec::new();
        let mut pending: Vec<(PathBuf, String)> = Vec::new();
        for other in all.iter().filter(|a| a.path.as_ref() != Some(&old_path)) {
            let Some(path) = other.path.clone() else {
                continue;
            };
            let text = fs::read_to_string(&path)?;
            if let Some(rewritten) =
                rewrite_links(&text, &old_filename, &new_filename, &old_text, &new_text)
            {
                updated_references.push(path.clone());
                pending.push((path, rewritten));
            }
        }

        if rename {
            let old_is_link =
                fs::symlink_metadata(&old_path).is_ok_and(|meta| meta.file_type().is_symlink());
            if old_is_link {
                fs::rename(&old_path, &new_path)?;
                let mut writes = vec![(new_path.clone(), content)];
                writes.extend(pending);
                if let Err(e) = write_all_atomic(&writes) {
                    let _ = fs::rename(&new_path, &old_path);
                    return Err(e.into());
                }
            } else {
                let mut writes = vec![FileWrite {
                    path: new_path.clone(),
                    content,
                    permissions_from: Some(old_path.clone()),
                }];
                writes.extend(pending.into_iter().map(FileWrite::from));
                commit(&writes, std::slice::from_ref(&old_path))?;
            }
        } else {
            let mut writes = vec![(old_path.clone(), content)];
            writes.extend(pending);
            write_all_atomic(&writes)?;
        }

        let prose_warnings = if rename {
            self.scan_prose_references(&old_filename)
        } else {
            Vec::new()
        };
        let path = if rename {
            new_path.clone()
        } else {
            old_path.clone()
        };
        Ok(RetitleResult {
            number,
            old_title,
            new_title: new_title.to_string(),
            path,
            renamed_file: rename.then_some((old_path, new_path)),
            frontmatter_updated,
            h1_updated,
            updated_references,
            prose_warnings,
        })
    }
}

/// Split off the line ending style, so rewrites work on `\n` only.
fn normalize(content: &str) -> (String, bool) {
    let crlf = content.contains("\r\n");
    (content.replace("\r\n", "\n"), crlf)
}

fn restore(content: String, crlf: bool) -> String {
    if crlf {
        content.replace('\n', "\r\n")
    } else {
        content
    }
}

/// Replace the `title:` line of a YAML frontmatter block with `new_title`,
/// written as a JSON string (valid YAML, and what the templates render).
fn rewrite_frontmatter_title(content: &str, new_title: &str) -> (String, bool) {
    let (text, crlf) = normalize(content);
    let Some(rest) = text.strip_prefix("---\n") else {
        return (content.to_string(), false);
    };
    let Some(end) = rest.find("\n---") else {
        return (content.to_string(), false);
    };
    let (front, body) = rest.split_at(end);
    let quoted = serde_json::to_string(new_title).expect("a string serializes");
    let mut changed = false;
    let front: Vec<String> = front
        .split('\n')
        .map(|line| {
            if !changed && line.starts_with("title:") {
                changed = true;
                format!("title: {quoted}")
            } else {
                line.to_string()
            }
        })
        .collect();
    if !changed {
        return (content.to_string(), false);
    }
    let out = restore(format!("---\n{}{}", front.join("\n"), body), crlf);
    let updated = out != content;
    (out, updated)
}

/// Rewrite the first H1: `# N. Old title` or `# Old title` becomes the same
/// shape with `new_title`. Any other heading is left alone.
fn rewrite_h1_title(
    content: &str,
    number: u32,
    old_title: &str,
    new_title: &str,
) -> (String, bool) {
    let (text, crlf) = normalize(content);
    let numbered = format!("# {number}. ");
    let mut in_frontmatter = text.starts_with("---\n");
    let mut changed = false;
    let mut done = false;
    let lines: Vec<String> = text
        .split('\n')
        .enumerate()
        .map(|(i, line)| {
            if in_frontmatter {
                if i > 0 && line == "---" {
                    in_frontmatter = false;
                }
                return line.to_string();
            }
            if done || !line.starts_with("# ") {
                return line.to_string();
            }
            done = true;
            if let Some(rest) = line.strip_prefix(&numbered)
                && rest.trim() == old_title
            {
                changed = true;
                return format!("{numbered}{new_title}");
            }
            if line[2..].trim() == old_title {
                changed = true;
                return format!("# {new_title}");
            }
            line.to_string()
        })
        .collect();
    if !changed {
        return (content.to_string(), false);
    }
    (restore(lines.join("\n"), crlf), true)
}

/// Rewrite markdown links `[text](old_filename)`: the target becomes
/// `new_filename`, and `text` equal to `old_text` becomes `new_text`.
/// Returns `None` when nothing links to the old file.
fn rewrite_links(
    content: &str,
    old_filename: &str,
    new_filename: &str,
    old_text: &str,
    new_text: &str,
) -> Option<String> {
    if !content.contains(old_filename) {
        return None;
    }
    let (text, crlf) = normalize(content);
    let re = Regex::new(&format!(r"\[([^\]]*)\]\({}\)", regex::escape(old_filename)))
        .expect("valid regex");
    let mut changed = false;
    let out = re.replace_all(&text, |caps: &regex::Captures| {
        let label = &caps[1];
        let label = if label == old_text { new_text } else { label };
        let replacement = format!("[{label}]({new_filename})");
        if replacement != caps[0] {
            changed = true;
        }
        replacement
    });
    changed.then(|| restore(out.into_owned(), crlf))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{LinkKind, NewAdr};
    use tempfile::TempDir;

    fn repo(ng: bool) -> (TempDir, Repository) {
        let tmp = TempDir::new().unwrap();
        let repo = Repository::init(tmp.path(), None, ng).unwrap();
        (tmp, repo)
    }

    #[test]
    fn retitle_renames_file_and_rewrites_heading_and_links() {
        let (_tmp, repo) = repo(false);
        repo.create_new(&NewAdr::new("Use MySQL")).unwrap();
        repo.create_new(&NewAdr::new("Use Redis").link(2, LinkKind::Amends, LinkKind::AmendedBy))
            .unwrap();

        let result = repo.retitle(2, "Use PostgreSQL").unwrap();
        assert!(result.h1_updated);
        assert!(!result.frontmatter_updated);
        let (old, new) = result.renamed_file.clone().unwrap();
        assert!(old.ends_with("0002-use-mysql.md"));
        assert!(new.ends_with("0002-use-postgresql.md"));
        assert!(!old.exists());

        let own = fs::read_to_string(&new).unwrap();
        assert!(own.contains("# 2. Use PostgreSQL"), "{own}");
        assert_eq!(repo.get(2).unwrap().title, "Use PostgreSQL");

        let other = fs::read_to_string(repo.get(3).unwrap().path.unwrap()).unwrap();
        assert!(
            other.contains("[2. Use PostgreSQL](0002-use-postgresql.md)"),
            "{other}"
        );
        assert!(!other.contains("0002-use-mysql.md"), "{other}");
        assert_eq!(result.updated_references.len(), 1);
        assert!(
            repo.list()
                .unwrap()
                .iter()
                .all(|a| a.number != 2 || a.title == "Use PostgreSQL")
        );
    }

    #[test]
    fn retitle_rewrites_frontmatter_title() {
        let (_tmp, repo) = repo(true);
        repo.create_new(&NewAdr::new("Use MySQL")).unwrap();
        let result = repo.retitle(2, "Use \"Postgres\": the DB").unwrap();
        assert!(result.frontmatter_updated);
        let own = fs::read_to_string(&result.path).unwrap();
        assert!(
            own.contains(r#"title: "Use \"Postgres\": the DB""#),
            "{own}"
        );
        assert_eq!(repo.get(2).unwrap().title, "Use \"Postgres\": the DB");
    }

    #[test]
    fn retitle_rewrites_madr_bare_heading() {
        let tmp = TempDir::new().unwrap();
        let repo = Repository::init(tmp.path(), None, true)
            .unwrap()
            .with_template_format(crate::TemplateFormat::Madr);
        repo.create_new(&NewAdr::new("Use MySQL")).unwrap();
        let result = repo.retitle(2, "Use SQLite").unwrap();
        let own = fs::read_to_string(&result.path).unwrap();
        assert!(own.contains("\n# Use SQLite\n"), "{own}");
        assert!(result.h1_updated);
    }

    #[test]
    fn retitle_same_slug_keeps_file() {
        let (_tmp, repo) = repo(false);
        repo.create_new(&NewAdr::new("Use MySQL")).unwrap();
        let result = repo.retitle(2, "Use mysql").unwrap();
        assert!(result.renamed_file.is_none());
        assert!(result.path.ends_with("0002-use-mysql.md"));
        assert_eq!(repo.get(2).unwrap().title, "Use mysql");
    }

    #[test]
    fn retitle_refuses_bad_input_and_writes_nothing() {
        let (tmp, repo) = repo(false);
        repo.create_new(&NewAdr::new("Use MySQL")).unwrap();
        repo.create_new(&NewAdr::new("Use Redis")).unwrap();
        let before: Vec<_> = fs::read_dir(tmp.path().join("doc/adr"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();

        assert!(repo.retitle(2, "  ").is_err());
        assert!(repo.retitle(2, "Two\nlines").is_err());
        assert!(matches!(
            repo.retitle(9, "Nope"),
            Err(Error::AdrNotFound(_))
        ));
        // Another file already has the new name.
        fs::write(tmp.path().join("doc/adr/0002-taken.md"), "not an adr").unwrap();
        assert!(repo.retitle(2, "Taken").is_err());
        fs::remove_file(tmp.path().join("doc/adr/0002-taken.md")).unwrap();

        let after: Vec<_> = fs::read_dir(tmp.path().join("doc/adr"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        assert_eq!(before.len(), after.len());
        assert_eq!(repo.get(2).unwrap().title, "Use MySQL");
    }

    #[test]
    fn retitle_keeps_crlf() {
        let (_tmp, repo) = repo(false);
        let (_, path) = repo.create_new(&NewAdr::new("Use MySQL")).unwrap();
        let crlf = fs::read_to_string(&path).unwrap().replace('\n', "\r\n");
        fs::write(&path, crlf).unwrap();
        let result = repo.retitle(2, "Use SQLite").unwrap();
        let own = fs::read_to_string(&result.path).unwrap();
        assert!(own.contains("# 2. Use SQLite\r\n"), "{own:?}");
        assert!(!own.replace("\r\n", "").contains('\n'));
    }
}
