//! Tests for `adrs plugin` and for the plugin files shipped in `plugin/`.

mod common;

use assert_fs::prelude::*;
use common::adrs;
use predicates::prelude::*;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read_json(relative: &str) -> Value {
    let path = repo_root().join(relative);
    serde_json::from_str(&fs::read_to_string(&path).unwrap())
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// An initialized repository with one accepted and one proposed ADR.
fn repo(ng: bool) -> assert_fs::TempDir {
    let temp = assert_fs::TempDir::new().unwrap();
    let mut init = adrs();
    if ng {
        init.arg("--ng");
    }
    init.current_dir(temp.path()).arg("init").assert().success();
    adrs()
        .current_dir(temp.path())
        .args(["new", "--no-edit", "Use Postgres"])
        .assert()
        .success();
    temp
}

// ============================================================================
// install / uninstall
// ============================================================================

#[test]
fn install_dry_run_prints_each_agents_commands() {
    adrs()
        .args(["plugin", "install", "--agent", "claude", "--dry-run"])
        .args(["--scope", "project"])
        .assert()
        .success()
        .stdout(
            "claude plugin marketplace add joshrotenberg/adrs --scope project\n\
             claude plugin install adrs@adrs --scope project\n",
        );
    adrs()
        .args(["plugin", "install", "--agent", "codex", "--dry-run"])
        .args(["--source", "./local"])
        .assert()
        .success()
        .stdout("codex plugin marketplace add ./local\ncodex plugin add adrs@adrs\n");
}

#[test]
fn uninstall_dry_run_prints_each_agents_commands() {
    adrs()
        .args(["plugin", "uninstall", "--agent", "claude", "--dry-run"])
        .assert()
        .success()
        .stdout(
            "claude plugin uninstall adrs@adrs --scope user\n\
             claude plugin marketplace remove adrs\n",
        );
    adrs()
        .args(["plugin", "uninstall", "--agent", "codex", "--dry-run"])
        .assert()
        .success()
        .stdout("codex plugin remove adrs@adrs\ncodex plugin marketplace remove adrs\n");
}

#[test]
fn install_fails_clearly_when_the_agent_is_missing() {
    let empty = assert_fs::TempDir::new().unwrap();
    adrs()
        .env("PATH", empty.path())
        .args(["plugin", "install", "--agent", "claude"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("Claude Code not found on PATH"));
    adrs()
        .env("PATH", empty.path())
        .args(["plugin", "install"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("No supported agent found on PATH"));
}

#[test]
fn status_reports_missing_agents() {
    let empty = assert_fs::TempDir::new().unwrap();
    adrs()
        .env("PATH", empty.path())
        .args(["plugin", "status"])
        .assert()
        .success()
        .stdout(predicate::str::contains("adrs on PATH: no"))
        .stdout(predicate::str::contains("Claude Code: not found on PATH"))
        .stdout(predicate::str::contains("Codex: not found on PATH"));
}

// ============================================================================
// hooks
// ============================================================================

#[test]
fn session_start_is_silent_without_a_repository() {
    let temp = assert_fs::TempDir::new().unwrap();
    adrs()
        .current_dir(temp.path())
        .args(["plugin", "hook", "session-start"])
        .write_stdin("{}")
        .assert()
        .success()
        .stdout("")
        .stderr("");
}

#[test]
fn session_start_lists_accepted_and_proposed() {
    for ng in [false, true] {
        let temp = repo(ng);
        adrs()
            .current_dir(temp.path())
            .args(["new", "--no-edit", "--status", "deprecated", "Old idea"])
            .assert()
            .success();
        let nested = temp.child("src/deep");
        nested.create_dir_all().unwrap();

        adrs()
            .current_dir(nested.path())
            .args(["plugin", "hook", "session-start"])
            .write_stdin(r#"{"hook_event_name":"SessionStart"}"#)
            .assert()
            .success()
            .stdout(predicate::str::contains("`doc/adr` (3 so far)"))
            .stdout(predicate::str::contains(
                "Accepted (1):\n- 1. Record architecture decisions",
            ))
            .stdout(predicate::str::contains(
                "Proposed, not yet decided (1):\n- 2. Use Postgres",
            ))
            .stdout(predicate::str::contains("Old idea").not());
    }
}

#[test]
fn session_start_caps_long_lists() {
    let temp = repo(false);
    for i in 0..31 {
        adrs()
            .current_dir(temp.path())
            .args(["new", "--no-edit", &format!("Decision {i}")])
            .assert()
            .success();
    }
    let output = adrs()
        .current_dir(temp.path())
        .args(["plugin", "hook", "session-start"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let output = String::from_utf8(output).unwrap();
    assert!(output.contains("- ... and 2 older"), "{output}");
    assert!(output.len() < 8000, "{}", output.len());
}

#[test]
fn post_edit_ignores_files_that_are_not_adrs() {
    let temp = repo(false);
    temp.child("README.md").write_str("# Hi\n").unwrap();
    temp.child("doc/adr/notes.txt").write_str("x").unwrap();

    for payload in [
        json!({}),
        json!({"tool_input": {"file_path": "README.md"}}),
        json!({"tool_input": {"file_path": "doc/adr/notes.txt"}}),
        json!({"tool_input": {"file_path": "doc/adr/missing.md"}}),
        json!({"tool_input": {"command": "ls"}}),
    ] {
        adrs()
            .current_dir(temp.path())
            .args(["plugin", "hook", "post-edit"])
            .write_stdin(payload.to_string())
            .assert()
            .success()
            .stdout("")
            .stderr("");
    }
    adrs()
        .current_dir(temp.path())
        .args(["plugin", "hook", "post-edit"])
        .write_stdin("not json")
        .assert()
        .success()
        .stderr("");
}

#[test]
fn post_edit_passes_a_clean_adr_and_reports_a_broken_one() {
    for ng in [false, true] {
        let temp = repo(ng);
        let file = temp.child("doc/adr/0001-record-architecture-decisions.md");
        let payload = json!({"tool_name": "Edit", "tool_input": {"file_path": file.path()}});
        let hook = || {
            let mut cmd = adrs();
            // Run from outside the repository: the edited file locates it.
            cmd.current_dir(std::env::temp_dir())
                .args(["plugin", "hook", "post-edit"])
                .write_stdin(payload.to_string());
            cmd
        };
        hook().assert().success().stderr("");

        // Drop everything from the Decision section on: lint errors.
        let content = fs::read_to_string(file.path()).unwrap();
        let cut = content.find("## Decision").unwrap();
        fs::write(file.path(), &content[..cut]).unwrap();

        hook()
            .assert()
            .code(2)
            .stdout("")
            .stderr(predicate::str::contains("adrs found problems in"))
            .stderr(predicate::str::contains("error: [ADR"));
    }
}

// ============================================================================
// stop hook (opt-in nudge)
// ============================================================================

fn git(dir: &Path, args: &[&str]) {
    let status = std::process::Command::new("git")
        .current_dir(dir)
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .expect("git is required for the stop hook tests");
    assert!(status.success(), "git {args:?}");
}

/// A committed git work tree holding an ADR repository, and a session in it.
struct Session {
    temp: assert_fs::TempDir,
    state: assert_fs::TempDir,
    /// The value of `ADRS_PLUGIN_NUDGE`, if set.
    nudge: Option<&'static str>,
}

impl Session {
    fn new(nudge: bool) -> Self {
        Self::with_env(nudge.then_some("1"))
    }

    fn with_env(nudge: Option<&'static str>) -> Self {
        let temp = repo(false);
        temp.child("Cargo.toml").write_str("[package]\n").unwrap();
        temp.child("src/main.rs")
            .write_str("fn main() {}\n")
            .unwrap();
        git(temp.path(), &["init", "-q"]);
        git(temp.path(), &["add", "-A"]);
        git(temp.path(), &["commit", "-q", "-m", "init"]);
        Self {
            temp,
            state: assert_fs::TempDir::new().unwrap(),
            nudge,
        }
    }

    fn hook(&self, event: &str, payload: serde_json::Value) -> assert_cmd::assert::Assert {
        let mut cmd = adrs();
        cmd.current_dir(self.temp.path())
            .env("ADRS_PLUGIN_STATE_DIR", self.state.path())
            .args(["plugin", "hook", event])
            .write_stdin(payload.to_string());
        match self.nudge {
            Some(value) => cmd.env("ADRS_PLUGIN_NUDGE", value),
            None => cmd.env_remove("ADRS_PLUGIN_NUDGE"),
        };
        cmd.assert()
    }

    fn start(&self) {
        self.hook("session-start", json!({"session_id": "s-1"}))
            .success();
    }

    fn stop(&self) -> assert_cmd::assert::Assert {
        self.hook("stop", json!({"session_id": "s-1"}))
    }

    /// The reason the stop hook gave for continuing, if it gave one.
    fn nudge_reason(&self) -> Option<String> {
        let out = self.stop().success().stderr("").get_output().stdout.clone();
        if out.is_empty() {
            return None;
        }
        let value: Value = serde_json::from_slice(&out).expect("stop hook prints JSON");
        assert_eq!(value["decision"], "block");
        Some(value["reason"].as_str().unwrap().to_string())
    }
}

#[test]
fn stop_is_off_unless_enabled() {
    let session = Session::new(false);
    session.start();
    session
        .temp
        .child("Cargo.toml")
        .write_str("[package]\n[dependencies]\n")
        .unwrap();
    assert_eq!(session.nudge_reason(), None);
    assert_eq!(fs::read_dir(session.state.path()).unwrap().count(), 0);
}

#[test]
fn stop_can_be_turned_on_in_config_and_off_by_the_variable() {
    for (env, expected) in [(None, true), (Some("0"), false), (Some("1"), true)] {
        let session = Session::with_env(env);
        fs::remove_file(session.temp.path().join(".adr-dir")).unwrap();
        session
            .temp
            .child("adrs.toml")
            .write_str("adr_dir = \"doc/adr\"\n\n[plugin]\nnudge = true\n")
            .unwrap();
        session.start();
        session
            .temp
            .child("Cargo.toml")
            .write_str("[package]\n[dependencies]\n")
            .unwrap();
        assert_eq!(session.nudge_reason().is_some(), expected, "env {env:?}");
    }
}

#[test]
fn stop_nudges_once_when_architecture_changed_without_an_adr() {
    let session = Session::new(true);
    session.start();
    assert_eq!(session.nudge_reason(), None, "nothing changed yet");

    session
        .temp
        .child("Cargo.toml")
        .write_str("[package]\n[dependencies]\n")
        .unwrap();
    session
        .temp
        .child(".github/workflows/ci.yml")
        .write_str("on: push\n")
        .unwrap();
    session
        .temp
        .child("src/main.rs")
        .write_str("fn main() { }\n")
        .unwrap();

    let reason = session.nudge_reason().expect("a nudge");
    assert!(
        reason.contains("- Cargo.toml (dependencies or build)"),
        "{reason}"
    );
    assert!(
        reason.contains("- .github/workflows/ci.yml (CI)"),
        "{reason}"
    );
    assert!(!reason.contains("src/main.rs"), "{reason}");
    assert!(reason.contains("ask whether they want an ADR"), "{reason}");

    assert_eq!(session.nudge_reason(), None, "only once per session");
}

#[test]
fn stop_counts_changes_committed_during_the_session() {
    let session = Session::new(true);
    session.start();
    session
        .temp
        .child("Dockerfile")
        .write_str("FROM scratch\n")
        .unwrap();
    git(session.temp.path(), &["add", "-A"]);
    git(session.temp.path(), &["commit", "-q", "-m", "add image"]);

    let reason = session.nudge_reason().expect("a nudge");
    assert!(
        reason.contains("- Dockerfile (deployment or infrastructure)"),
        "{reason}"
    );
}

#[test]
fn stop_ignores_changes_that_predate_the_session() {
    let session = Session::new(true);
    session
        .temp
        .child("Cargo.toml")
        .write_str("[package]\n[dependencies]\n")
        .unwrap();
    session
        .temp
        .child("Dockerfile")
        .write_str("FROM scratch\n")
        .unwrap();
    session.start();
    session
        .temp
        .child("src/main.rs")
        .write_str("fn main() { }\n")
        .unwrap();
    assert_eq!(session.nudge_reason(), None);
}

#[test]
fn stop_is_silent_when_an_adr_was_written() {
    let session = Session::new(true);
    session.start();
    session
        .temp
        .child("Cargo.toml")
        .write_str("[package]\n[dependencies]\n")
        .unwrap();
    adrs()
        .current_dir(session.temp.path())
        .args(["new", "--no-edit", "Adopt serde"])
        .assert()
        .success();
    assert_eq!(session.nudge_reason(), None);
}

#[test]
fn stop_is_silent_for_ordinary_changes() {
    let session = Session::new(true);
    session.start();
    session
        .temp
        .child("src/main.rs")
        .write_str("fn main() { }\n")
        .unwrap();
    session
        .temp
        .child("Cargo.lock")
        .write_str("# lock\n")
        .unwrap();
    assert_eq!(session.nudge_reason(), None);
}

#[test]
fn stop_never_loops_and_needs_a_session_id() {
    let session = Session::new(true);
    session.start();
    session
        .temp
        .child("Cargo.toml")
        .write_str("[package]\n[dependencies]\n")
        .unwrap();

    session
        .hook(
            "stop",
            json!({"session_id": "s-1", "stop_hook_active": true}),
        )
        .success()
        .stdout("");
    session.hook("stop", json!({})).success().stdout("");
    assert!(
        session.nudge_reason().is_some(),
        "the nudge was not used up"
    );
}

#[test]
fn stop_without_a_recorded_start_compares_against_head() {
    let session = Session::new(true);
    session
        .temp
        .child("Cargo.toml")
        .write_str("[package]\n[dependencies]\n")
        .unwrap();
    assert!(session.nudge_reason().is_some());
}

#[test]
fn stop_is_silent_outside_git() {
    let temp = repo(false);
    temp.child("Cargo.toml").write_str("[package]\n").unwrap();
    let state = assert_fs::TempDir::new().unwrap();
    adrs()
        .current_dir(temp.path())
        .env("ADRS_PLUGIN_NUDGE", "1")
        .env("ADRS_PLUGIN_STATE_DIR", state.path())
        // Keep git from finding a repository above the temp directory.
        .env("GIT_CEILING_DIRECTORIES", temp.path().parent().unwrap())
        .args(["plugin", "hook", "stop"])
        .write_stdin(json!({"session_id": "s-1"}).to_string())
        .assert()
        .success()
        .stdout("")
        .stderr("");
}

// ============================================================================
// plugin files
// ============================================================================

#[test]
fn marketplace_points_at_the_plugin_directory() {
    let marketplace = read_json(".claude-plugin/marketplace.json");
    assert_eq!(marketplace["name"], "adrs");
    let plugin = &marketplace["plugins"][0];
    assert_eq!(plugin["name"], "adrs");
    assert_eq!(plugin["source"], "./plugin");

    let manifest = read_json("plugin/.claude-plugin/plugin.json");
    assert_eq!(manifest["name"], "adrs");
}

// The `mcp` subcommand only exists in builds with the `mcp` feature.
#[cfg(feature = "mcp")]
#[test]
fn plugin_mcp_config_runs_a_real_subcommand() {
    let server = &read_json("plugin/.mcp.json")["mcpServers"]["adrs"];
    assert_eq!(server["command"], "adrs");
    let args: Vec<&str> = server["args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_str().unwrap())
        .collect();
    adrs().args(&args).arg("--help").assert().success();
}

#[test]
fn every_plugin_hook_command_runs() {
    let hooks = read_json("plugin/hooks/hooks.json");
    let empty = assert_fs::TempDir::new().unwrap();
    let mut seen = 0;
    for (_event, groups) in hooks["hooks"].as_object().unwrap() {
        for group in groups.as_array().unwrap() {
            for hook in group["hooks"].as_array().unwrap() {
                assert_eq!(hook["type"], "command");
                let command = hook["command"].as_str().unwrap();
                let args = command
                    .strip_prefix("adrs ")
                    .unwrap_or_else(|| panic!("hook must run adrs: {command}"));
                adrs()
                    .current_dir(empty.path())
                    .args(args.split(' '))
                    .write_stdin("{}")
                    .assert()
                    .success();
                seen += 1;
            }
        }
    }
    assert_eq!(seen, 3);
}

#[test]
fn skill_has_a_name_and_a_description_that_fits_the_listing() {
    let skill = fs::read_to_string(repo_root().join("plugin/skills/adrs/SKILL.md"))
        .unwrap()
        .replace("\r\n", "\n");
    let frontmatter = skill
        .strip_prefix("---\n")
        .and_then(|rest| rest.split_once("\n---\n"))
        .expect("SKILL.md starts with YAML frontmatter")
        .0;
    assert!(frontmatter.contains("name: adrs\n"));
    let description = frontmatter
        .lines()
        .find_map(|line| line.strip_prefix("description: "))
        .expect("description on one line");
    // Agents truncate skill descriptions in their listing.
    assert!(description.len() <= 1024, "{}", description.len());
    assert!(skill.lines().count() < 500);
}
