//! Repository access shared by the MCP tools.

use super::error::ToolResult;
use adrs_core::{AdrStatus, LinkKind, Repository};
use anyhow::Result;
use std::path::{Path, PathBuf};

/// Shared state for ADR MCP tools.
#[derive(Debug, Clone)]
pub(super) struct AdrState {
    pub(super) root: PathBuf,
    /// Whether write tools, `init_repository` among them, are left out.
    pub(super) read_only: bool,
}

impl AdrState {
    pub(super) fn new(root: PathBuf, read_only: bool) -> Self {
        Self { root, read_only }
    }

    pub(super) fn open_repo(&self) -> Result<Repository, String> {
        match Repository::open(&self.root) {
            Ok(repo) if !repo.adr_path().is_dir() => {
                let dir = repo.adr_path();
                Err(if dir.exists() {
                    format!(
                        "The configured ADR directory {} is not a directory. Fix the \
                         configuration that names it.",
                        dir.display()
                    )
                } else {
                    format!(
                        "The configured ADR directory {} does not exist. Create it, or fix \
                         the configuration that names it.",
                        dir.display()
                    )
                })
            }
            Ok(repo) => Ok(repo),
            Err(adrs_core::Error::AdrDirNotFound) => {
                // A config above the root is the repository this directory
                // belongs to, and init_repository would create a nested one.
                match adrs_core::discover(&self.root) {
                    Err(e) if !matches!(e, adrs_core::Error::AdrDirNotFound) => {
                        return Err(format!(
                            "The ADR configuration could not be loaded: {e}. Fix it rather \
                             than calling init_repository, which would create a separate \
                             repository."
                        ));
                    }
                    Ok(found) if found.root != self.root => {
                        return Err(format!(
                            "{} belongs to the ADR repository at {}, but this server is bound \
                             to {}. Restart the server at the repository root (adrs mcp serve \
                             -C <root>) rather than calling init_repository, which would \
                             create a separate repository.",
                            self.root.display(),
                            found.root.display(),
                            self.root.display()
                        ));
                    }
                    _ => {}
                }
                if self.read_only {
                    return Err(format!(
                        "No ADR repository in {}. This server is read-only, so it cannot \
                         create one.",
                        self.root.display()
                    ));
                }
                if self.root.exists() && !self.root.is_dir() {
                    return Err(format!(
                        "{} is not a directory. Start the server in the directory that \
                         holds, or should hold, the ADR repository.",
                        self.root.display()
                    ));
                }
                if !self.root.exists() {
                    return Err(format!(
                        "No ADR repository in {}: the directory does not exist. Ask the \
                         user whether to start recording decisions here; if they agree, \
                         create the directory and call init_repository.",
                        self.root.display()
                    ));
                }
                Err(format!(
                    "No ADR repository in {}. Ask the user whether to start recording \
                     decisions here; if they agree, call init_repository.",
                    self.root.display()
                ))
            }
            Err(e) => Err(e.to_string()),
        }
    }
}

/// Whether an ADR's decision is a settled record that should be superseded
/// rather than rewritten: accepted, superseded, deprecated or rejected.
/// Proposed ADRs and unknown custom statuses are still drafts.
pub(super) fn decision_is_settled(status: &AdrStatus) -> bool {
    matches!(
        status,
        AdrStatus::Accepted | AdrStatus::Superseded | AdrStatus::Deprecated | AdrStatus::Rejected
    )
}

/// Refuse a status change that would edit an ADR whose number is shared.
///
/// Leaving `Superseded` removes the reverse link from each ADR this one is
/// superseded by, so each of those that exists must be unique too.
pub(super) fn check_status_targets(
    repo: &Repository,
    adr: &adrs_core::Adr,
    status: &AdrStatus,
) -> ToolResult<()> {
    if matches!(status, AdrStatus::Superseded) {
        return Ok(());
    }
    for link in &adr.links {
        // A missing target is fine: set_status skips it.
        if matches!(link.kind, LinkKind::SupersededBy) && number_is_shared(repo, link.target)? {
            get_unique(repo, link.target)?;
        }
    }
    Ok(())
}

/// The ADR with `number`, refusing a number that more than one file uses.
///
/// Edits by number would otherwise change whichever file is listed first.
pub(super) fn get_unique(repo: &Repository, number: u32) -> ToolResult<adrs_core::Adr> {
    let (mut matches, unparsed) = number_holders(repo, number)?;
    if matches.len() + unparsed.len() > 1 {
        let paths: Vec<String> = matches
            .iter()
            .filter_map(|adr| adr.path.as_ref())
            .chain(&unparsed)
            .map(|path| path.display().to_string())
            .collect();
        return Err(format!(
            "ADR number {number} is used by more than one file: {}. \
             Renumber or fix one of them (adrs renumber) before editing it.",
            paths.join(", ")
        )
        .into());
    }
    matches
        .pop()
        .ok_or_else(|| adrs_core::Error::AdrNotFound(number.to_string()).into())
}

/// The parsed ADRs numbered `number`, and the files named for it that do not
/// parse. A file that fails to parse is still a claim on the number.
fn number_holders(
    repo: &Repository,
    number: u32,
) -> ToolResult<(Vec<adrs_core::Adr>, Vec<std::path::PathBuf>)> {
    let (adrs, errors) = repo.list_with_errors()?;
    let prefix = format!("{number:04}-");
    let matches = adrs
        .into_iter()
        .filter(|adr| adr.number == number)
        .collect();
    let unparsed = errors
        .into_iter()
        .map(|(path, _)| path)
        .filter(|path| {
            path.file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with(&prefix))
        })
        .collect();
    Ok((matches, unparsed))
}

/// Whether more than one file claims `number`.
pub(super) fn number_is_shared(repo: &Repository, number: u32) -> ToolResult<bool> {
    let (matches, unparsed) = number_holders(repo, number)?;
    Ok(matches.len() + unparsed.len() > 1)
}

/// An error's message followed by the messages of its sources, so a tool
/// result keeps the detail that `to_string` alone drops.
pub(super) fn error_text<E: std::error::Error>(error: E) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        let cause_text = cause.to_string();
        if !text.contains(&cause_text) {
            text.push_str(": ");
            text.push_str(&cause_text);
        }
        source = cause.source();
    }
    text
}

/// `path` relative to the repository `root`, with `/` separators, for JSON
/// output. A path outside the root is returned whole.
pub(super) fn relative_path(root: &Path, path: &Path) -> String {
    let relative = path
        .strip_prefix(root)
        .ok()
        .map(Path::to_path_buf)
        .or_else(|| {
            let root = root.canonicalize().ok()?;
            let path = path.canonicalize().ok()?;
            path.strip_prefix(&root).ok().map(Path::to_path_buf)
        });
    match relative {
        Some(relative) => relative
            .components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/"),
        None => path.display().to_string(),
    }
}
