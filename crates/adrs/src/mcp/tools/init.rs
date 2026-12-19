//! The `init_repository` tool.

use crate::mcp::params::InitRepositoryParams;
use crate::mcp::state::AdrState;
use crate::mcp::state::error_text;
use adrs_core::{Config, Repository};
use anyhow::Result;
use serde::Serialize;
use std::path::{Path, PathBuf};

impl AdrState {
    pub(crate) fn init_repository_impl(
        &self,
        params: InitRepositoryParams,
    ) -> Result<String, String> {
        let root = self.root.as_path();

        // Never create arbitrary parent directories: the bound root must already
        // exist as a directory.
        if !root.exists() {
            return Err(format!(
                "Repository root does not exist: {}. Create the directory before initializing.",
                root.display()
            ));
        }
        if !root.is_dir() {
            return Err(format!(
                "Repository root is not a directory: {}",
                root.display()
            ));
        }

        // Validate the ADR directory: it must stay within the bound root.
        let adr_dir = match params.adr_dir.as_deref() {
            Some(dir) if dir.trim().is_empty() => {
                return Err("adr_dir must not be empty.".to_string());
            }
            Some(dir) => {
                let path = PathBuf::from(dir);
                // Reject absolute paths on any platform. `Path::is_absolute` is
                // platform-specific (on Windows a POSIX-style "/etc" is not
                // absolute without a drive prefix), so also reject a leading
                // path separator regardless of the host OS.
                let starts_with_separator = dir.starts_with('/') || dir.starts_with('\\');
                if path.is_absolute() || starts_with_separator {
                    return Err(format!(
                        "adr_dir must be a relative path within the repository root, got absolute path: {dir}"
                    ));
                }
                if path
                    .components()
                    .any(|c| matches!(c, std::path::Component::ParentDir))
                {
                    return Err(format!(
                        "adr_dir must not escape the repository root: {dir}"
                    ));
                }
                Some(path)
            }
            // Resolve an omitted `adr_dir` from the config already at the root,
            // the way the CLI's `resolve_init_target` does. Without this the
            // value falls through as `None`, `Repository::init` substitutes the
            // `doc/adr` default, that fails its reuse check against a repository
            // configured elsewhere, and init takes the branch that deletes the
            // existing config and writes a fresh one pointing at `doc/adr` --
            // orphaning the ADRs and discarding every setting the file carried.
            //
            // `Config::load` reads only the bound root (no upward walk), so a
            // config in a parent directory cannot pull initialization outside it.
            // An unreadable or absent config still yields `None`, which is the
            // correct "fresh repository" behavior.
            None => Config::load(root).ok().map(|config| config.adr_dir),
        };

        // Refuse to re-point a repository that is already initialized. Passing
        // a different `adr_dir` would otherwise replace the config, leaving
        // the existing ADRs behind in a directory nothing refers to.
        let existing = Config::load(root).ok();
        if let (Some(existing), Some(requested)) = (&existing, &adr_dir) {
            let normalize = |path: &Path| -> PathBuf {
                path.components()
                    .filter(|c| !matches!(c, std::path::Component::CurDir))
                    .collect()
            };
            if normalize(&existing.adr_dir) != normalize(requested) {
                return Err(format!(
                    "Repository is already initialized with ADR directory '{}'; refusing to \
                     re-point it to '{}'. Omit adr_dir to keep the existing directory.",
                    existing.adr_dir.display(),
                    requested.display()
                ));
            }
        }

        let repo = Repository::init(root, adr_dir, params.nextgen).map_err(error_text)?;
        let config = repo.config();

        let mut warnings = Vec::new();
        // `nextgen` defaults to false, so only an explicit request for NextGen
        // can be told apart from "not specified".
        if existing.is_some() && params.nextgen && !config.is_next_gen() {
            warnings.push(
                "Repository is already initialized in compatible mode; the existing \
                 configuration was kept and nextgen=true was ignored."
                    .to_string(),
            );
        }

        // Report the file that is actually present after init (reuse may leave
        // `.adrs.toml` or `.adr-dir` even when `nextgen` was set).
        let config_path = [
            adrs_core::CONFIG_FILE,
            adrs_core::HIDDEN_CONFIG_FILE,
            adrs_core::LEGACY_CONFIG_FILE,
        ]
        .into_iter()
        .map(|name| root.join(name))
        .find(|path| path.is_file())
        .unwrap_or_else(|| root.join(adrs_core::LEGACY_CONFIG_FILE));

        // The initial ADR (lowest number) present after initialization, if any.
        let adr_path = repo.adr_path();
        let initial_adr_path = repo
            .list()
            .ok()
            .and_then(|adrs| adrs.into_iter().min_by_key(|a| a.number))
            .map(|adr| adr_path.join(adr.filename()).display().to_string());

        #[derive(Serialize)]
        struct InitResult {
            mode: String,
            root: String,
            config_path: String,
            adr_directory: String,
            adr_directory_path: String,
            initial_adr_path: Option<String>,
            warnings: Vec<String>,
        }

        let result = InitResult {
            mode: if config.is_next_gen() {
                "nextgen".to_string()
            } else {
                "compatible".to_string()
            },
            root: root.display().to_string(),
            config_path: config_path.display().to_string(),
            adr_directory: config.adr_dir.display().to_string(),
            adr_directory_path: adr_path.display().to_string(),
            initial_adr_path,
            warnings,
        };

        serde_json::to_string_pretty(&result).map_err(error_text)
    }
}
