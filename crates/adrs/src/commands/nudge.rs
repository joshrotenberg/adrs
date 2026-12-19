//! The plugin's opt-in Stop hook: when an agent is about to finish and the
//! session changed files that usually carry an architectural decision, but no
//! ADR, ask the agent once to raise it with the user.
//!
//! Off unless `[plugin] nudge = true` is in the config or
//! `ADRS_PLUGIN_NUDGE` is set; the variable wins when both are. Needs git: what "this session
//! changed" means is worked out from the state of the work tree when the
//! session started, which the session-start hook records.

use super::plugin::HookOutcome;
use adrs_core::Repository;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Set to `1`, `true`, `yes` or `on` to turn the nudge on, or to `0`,
/// `false`, `no` or `off` to turn it off whatever the config says.
pub const ENV_NUDGE: &str = "ADRS_PLUGIN_NUDGE";
/// Overrides where per-session state is kept (default: the temp directory).
pub const ENV_STATE_DIR: &str = "ADRS_PLUGIN_STATE_DIR";

/// Most files named in the nudge.
const FILE_LIMIT: usize = 8;
/// State files older than this are removed when a new one is written.
const STATE_MAX_AGE: std::time::Duration = std::time::Duration::from_secs(14 * 24 * 60 * 60);

/// Whether the nudge is on for `repo`: `ADRS_PLUGIN_NUDGE` when it is set to
/// a recognised value, otherwise the config's `[plugin] nudge`.
pub fn enabled(repo: &Repository) -> bool {
    env_setting().unwrap_or(repo.config().plugin.nudge)
}

/// The nudge setting `ADRS_PLUGIN_NUDGE` gives, if it gives one.
fn env_setting() -> Option<bool> {
    let value = std::env::var(ENV_NUDGE).ok()?;
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" | "" => Some(false),
        _ => None,
    }
}

/// What the work tree looked like when the session started.
#[derive(Debug, Default, Serialize, Deserialize)]
struct State {
    /// Commit checked out at session start, if there was one.
    head: Option<String>,
    /// Files already changed or untracked at session start.
    dirty: BTreeSet<String>,
    /// The nudge was already given in this session.
    nudged: bool,
}

fn state_path(payload: &serde_json::Value) -> Option<PathBuf> {
    let session = payload.get("session_id")?.as_str()?;
    let name: String = session
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .take(128)
        .collect();
    if name.is_empty() {
        return None;
    }
    let dir = std::env::var_os(ENV_STATE_DIR)
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("adrs-plugin"));
    Some(dir.join(format!("{name}.json")))
}

fn load_state(path: &Path) -> Option<State> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

fn save_state(path: &Path, state: &State) -> Option<()> {
    let dir = path.parent()?;
    std::fs::create_dir_all(dir).ok()?;
    // Sessions end without telling us, so clear out what old ones left.
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|modified| modified.elapsed().ok())
            .is_some_and(|age| age > STATE_MAX_AGE);
        if old && entry.path().extension().is_some_and(|e| e == "json") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    std::fs::write(path, serde_json::to_string(state).ok()?).ok()
}

/// Run git in `dir` and return its stdout lines, or `None` if it failed.
fn git(dir: &Path, args: &[&str]) -> Option<Vec<String>> {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "core.quotePath=false"])
        .args(args)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter(|line| !line.is_empty())
            .map(str::to_string)
            .collect(),
    )
}

fn toplevel(dir: &Path) -> Option<PathBuf> {
    let line = git(dir, &["rev-parse", "--show-toplevel"])?.pop()?;
    Some(PathBuf::from(line))
}

fn head(top: &Path) -> Option<String> {
    git(top, &["rev-parse", "--verify", "--quiet", "HEAD"])?.pop()
}

/// Files that differ from `base` (or are staged, when there is no commit
/// yet), plus untracked files. Paths are relative to the work tree root.
fn changed_since(top: &Path, base: Option<&str>) -> BTreeSet<String> {
    let tracked = match base {
        Some(base) => git(top, &["diff", "--name-only", base]),
        None => git(top, &["diff", "--name-only", "--cached"]),
    };
    let untracked = git(top, &["ls-files", "--others", "--exclude-standard"]);
    tracked.into_iter().chain(untracked).flatten().collect()
}

/// Record the work tree at session start, so the Stop hook can tell what the
/// session changed. Does nothing unless the nudge is on.
pub fn record_session_start(repo: &Repository, payload: &serde_json::Value) -> Option<()> {
    if !enabled(repo) {
        return None;
    }
    let path = state_path(payload)?;
    let top = toplevel(repo.root())?;
    let head = head(&top);
    let dirty = changed_since(&top, head.as_deref());
    save_state(
        &path,
        &State {
            head,
            dirty,
            nudged: false,
        },
    )
}

/// Why a changed file suggests an architectural decision, if it does.
fn signal(path: &str) -> Option<&'static str> {
    let lower = path.to_ascii_lowercase();
    let name = lower.rsplit('/').next().unwrap_or(&lower);
    let in_dir =
        |dir: &str| lower.starts_with(&format!("{dir}/")) || lower.contains(&format!("/{dir}/"));

    const MANIFESTS: [&str; 16] = [
        "cargo.toml",
        "package.json",
        "pyproject.toml",
        "setup.py",
        "pipfile",
        "go.mod",
        "gemfile",
        "pom.xml",
        "build.gradle",
        "build.gradle.kts",
        "composer.json",
        "mix.exs",
        "package.swift",
        "deno.json",
        "build.sbt",
        "cmakelists.txt",
    ];
    if MANIFESTS.contains(&name)
        || (name.starts_with("requirements") && name.ends_with(".txt"))
        || name.ends_with(".csproj")
        || name.ends_with(".gemspec")
    {
        return Some("dependencies or build");
    }
    if in_dir(".github/workflows")
        || in_dir(".circleci")
        || matches!(
            name,
            ".gitlab-ci.yml" | "jenkinsfile" | "azure-pipelines.yml"
        )
    {
        return Some("CI");
    }
    if name.starts_with("dockerfile")
        || name.starts_with("docker-compose")
        || matches!(name, "compose.yml" | "compose.yaml")
        || name.ends_with(".tf")
        || in_dir("helm")
        || in_dir("k8s")
        || in_dir("kubernetes")
    {
        return Some("deployment or infrastructure");
    }
    if in_dir("migrations") {
        return Some("database schema");
    }
    None
}

/// The Stop hook. Asks the agent, at most once per session, to raise an ADR
/// with the user when the session changed files that usually carry an
/// architectural decision and touched no ADR.
pub fn stop(repo: &Repository, payload: &serde_json::Value) -> Option<HookOutcome> {
    if !enabled(repo) {
        return None;
    }
    // The agent is already continuing because of a Stop hook: never loop.
    if payload.get("stop_hook_active").and_then(|v| v.as_bool()) == Some(true) {
        return None;
    }
    let path = state_path(payload)?;
    let top = toplevel(repo.root())?;
    let mut state = load_state(&path).unwrap_or_else(|| State {
        head: head(&top),
        ..Default::default()
    });
    if state.nudged {
        return None;
    }

    let changed: Vec<String> = changed_since(&top, state.head.as_deref())
        .into_iter()
        .filter(|file| !state.dirty.contains(file))
        .collect();

    // An ADR was written or edited in this session: the decision is on record.
    let top_real = top.canonicalize().ok()?;
    let adr_dir = repo.adr_path().canonicalize().ok()?;
    // git prints `/` separators; join piece by piece so the comparison also
    // holds for Windows verbatim paths, where `/` is not a separator.
    let in_work_tree = |file: &str| {
        file.split('/')
            .fold(top_real.clone(), |path, part| path.join(part))
    };
    if changed
        .iter()
        .any(|file| in_work_tree(file).starts_with(&adr_dir))
    {
        return None;
    }

    let signals: Vec<(&String, &str)> = changed
        .iter()
        .filter_map(|file| Some((file, signal(file)?)))
        .collect();
    if signals.is_empty() {
        return None;
    }

    let mut reason = String::from(
        "Before you finish: this session changed files that often carry an architectural \
         decision, and no ADR was created or updated.\n",
    );
    for (file, why) in signals.iter().take(FILE_LIMIT) {
        reason.push_str(&format!("- {file} ({why})\n"));
    }
    if signals.len() > FILE_LIMIT {
        reason.push_str(&format!("- ... and {} more\n", signals.len() - FILE_LIMIT));
    }
    reason.push_str(
        "If any of these reflects a decision that is expensive to reverse (a new or replaced \
         dependency, a change of build, CI, deployment or schema approach), tell the user in a \
         sentence and ask whether they want an ADR for it, as the adrs skill describes. Do not \
         write one without their agreement. If it is routine (a version bump, a small fix) or \
         the user has already declined, finish without raising it. This reminder is given once \
         per session.",
    );

    state.nudged = true;
    save_state(&path, &state)?;

    Some(HookOutcome {
        stdout: format!(
            "{}\n",
            serde_json::json!({"decision": "block", "reason": reason})
        ),
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::signal;

    #[test]
    fn signal_recognizes_architectural_files() {
        for (path, expected) in [
            ("Cargo.toml", Some("dependencies or build")),
            ("crates/adrs/Cargo.toml", Some("dependencies or build")),
            ("web/package.json", Some("dependencies or build")),
            ("requirements-dev.txt", Some("dependencies or build")),
            ("src/App.csproj", Some("dependencies or build")),
            (".github/workflows/ci.yml", Some("CI")),
            (".gitlab-ci.yml", Some("CI")),
            ("Dockerfile", Some("deployment or infrastructure")),
            (
                "deploy/Dockerfile.prod",
                Some("deployment or infrastructure"),
            ),
            ("infra/main.tf", Some("deployment or infrastructure")),
            ("db/migrations/0002_add_users.sql", Some("database schema")),
            // Lock files, sources and docs are not signals.
            ("Cargo.lock", None),
            ("package-lock.json", None),
            ("src/main.rs", None),
            ("README.md", None),
            (".github/dependabot.yml", None),
            ("docs/migrations.md", None),
        ] {
            assert_eq!(signal(path), expected, "{path}");
        }
    }
}
