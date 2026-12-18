//! Agent plugin commands: install the plugin into a coding agent, and the
//! hook entry points the plugin's `hooks/hooks.json` calls.

use adrs_core::{AdrStatus, ConfigSource, IssueSeverity, Repository, discover, lint_adr_filtered};
use anyhow::{Context, Result, bail};
use clap::ValueEnum;
use std::io::{IsTerminal, Read};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Marketplace the plugin is published from: this project's GitHub repository.
pub const DEFAULT_SOURCE: &str = "joshrotenberg/adrs";
/// Name of the marketplace (`.claude-plugin/marketplace.json`).
const MARKETPLACE: &str = "adrs";
/// `plugin@marketplace` id of the plugin.
const PLUGIN_ID: &str = "adrs@adrs";

/// Most ADRs listed per group in the session-start context.
const SESSION_LIST_LIMIT: usize = 30;

/// Coding agent to install the plugin into.
#[derive(Copy, Clone, Debug, PartialEq, Eq, ValueEnum)]
pub enum PluginAgent {
    /// Claude Code (`claude`)
    Claude,
    /// OpenAI Codex CLI (`codex`)
    Codex,
    /// Every supported agent found on PATH
    All,
}

/// Where Claude Code records the plugin.
#[derive(Copy, Clone, Debug, PartialEq, Eq, ValueEnum)]
pub enum PluginScope {
    /// For you, in every project
    User,
    /// For this project, in `.claude/settings.json`
    Project,
}

impl PluginScope {
    fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Project => "project",
        }
    }
}

/// One supported agent and the name of its command line program.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Agent {
    Claude,
    Codex,
}

impl Agent {
    const ALL: [Agent; 2] = [Agent::Claude, Agent::Codex];

    fn program(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "Codex",
        }
    }
}

/// A command to run in an agent's CLI.
#[derive(Debug, PartialEq, Eq)]
struct Step {
    args: Vec<String>,
    /// A failure of this step does not fail the whole command.
    optional: bool,
}

fn step(args: &[&str], optional: bool) -> Step {
    Step {
        args: args.iter().map(|a| a.to_string()).collect(),
        optional,
    }
}

/// The agent CLI commands that install the plugin.
fn install_steps(agent: Agent, scope: PluginScope, source: &str) -> Vec<Step> {
    match agent {
        Agent::Claude => vec![
            step(
                &[
                    "plugin",
                    "marketplace",
                    "add",
                    source,
                    "--scope",
                    scope.as_str(),
                ],
                // Adding a marketplace that is already known is not an error
                // worth stopping for; the install step reports a real one.
                true,
            ),
            step(
                &["plugin", "install", PLUGIN_ID, "--scope", scope.as_str()],
                false,
            ),
        ],
        Agent::Codex => vec![
            step(&["plugin", "marketplace", "add", source], true),
            step(&["plugin", "add", PLUGIN_ID], false),
        ],
    }
}

/// The agent CLI commands that remove the plugin and its marketplace.
fn uninstall_steps(agent: Agent, scope: PluginScope) -> Vec<Step> {
    match agent {
        Agent::Claude => vec![
            step(
                &["plugin", "uninstall", PLUGIN_ID, "--scope", scope.as_str()],
                false,
            ),
            step(&["plugin", "marketplace", "remove", MARKETPLACE], true),
        ],
        Agent::Codex => vec![
            step(&["plugin", "remove", PLUGIN_ID], false),
            step(&["plugin", "marketplace", "remove", MARKETPLACE], true),
        ],
    }
}

/// Find `program` on PATH, the way a shell would.
fn find_on_path(program: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let extensions: Vec<String> = if cfg!(windows) {
        std::env::var("PATHEXT")
            .unwrap_or_else(|_| ".EXE;.CMD;.BAT".to_string())
            .split(';')
            .filter(|e| !e.is_empty())
            .map(str::to_string)
            .collect()
    } else {
        vec![String::new()]
    };
    std::env::split_paths(&path).find_map(|dir| {
        extensions
            .iter()
            .map(|ext| dir.join(format!("{program}{ext}")))
            .find(|candidate| candidate.is_file())
    })
}

/// Resolve the requested agents to the ones to act on, with their programs.
///
/// `All` keeps the agents found on PATH. A named agent must be on PATH unless
/// this is a dry run, where its bare program name is shown instead.
fn resolve_agents(requested: PluginAgent, dry_run: bool) -> Result<Vec<(Agent, PathBuf)>> {
    let wanted: &[Agent] = match requested {
        PluginAgent::Claude => &[Agent::Claude],
        PluginAgent::Codex => &[Agent::Codex],
        PluginAgent::All => &Agent::ALL,
    };
    let mut found = Vec::new();
    for &agent in wanted {
        match find_on_path(agent.program()) {
            Some(path) => found.push((agent, path)),
            None if requested == PluginAgent::All => {
                eprintln!(
                    "note: {} not found on PATH ('{}'); skipping",
                    agent.label(),
                    agent.program()
                );
            }
            None if dry_run => found.push((agent, PathBuf::from(agent.program()))),
            None => bail!(
                "{} not found on PATH ('{}'). Install it first, or pick another --agent.",
                agent.label(),
                agent.program()
            ),
        }
    }
    if found.is_empty() {
        bail!(
            "No supported agent found on PATH (looked for 'claude' and 'codex'). \
             Install one, then run this command again."
        );
    }
    Ok(found)
}

fn run_steps(agent: Agent, program: &Path, steps: &[Step], dry_run: bool) -> Result<()> {
    for step in steps {
        let shown = format!("{} {}", agent.program(), step.args.join(" "));
        if dry_run {
            println!("{shown}");
            continue;
        }
        println!("> {shown}");
        let status = Command::new(program)
            .args(&step.args)
            .status()
            .with_context(|| format!("Failed to run '{shown}'"))?;
        if !status.success() {
            if step.optional {
                eprintln!("note: '{shown}' did not succeed; continuing");
            } else {
                bail!("'{shown}' failed ({status})");
            }
        }
    }
    Ok(())
}

/// Install the plugin into the requested agents.
pub fn install(agent: PluginAgent, scope: PluginScope, source: &str, dry_run: bool) -> Result<()> {
    let agents = resolve_agents(agent, dry_run)?;

    // The plugin's MCP server and hooks run `adrs` by name.
    if find_on_path("adrs").is_none() {
        eprintln!(
            "warning: 'adrs' is not on PATH. The plugin's MCP server and hooks run 'adrs' by \
             name and will not start until it is."
        );
    }

    #[cfg(not(feature = "mcp"))]
    eprintln!(
        "warning: this adrs was built without the 'mcp' feature, so the plugin's MCP server \
         cannot start. The skill and hooks still work."
    );

    for (agent, program) in &agents {
        if *agent == Agent::Codex && scope == PluginScope::Project {
            eprintln!("note: --scope applies to Claude Code only; Codex installs for the user");
        }
        run_steps(
            *agent,
            program,
            &install_steps(*agent, scope, source),
            dry_run,
        )?;
        if !dry_run {
            println!("Installed the adrs plugin for {}.", agent.label());
            if *agent == Agent::Codex {
                println!("Codex asks you to review the plugin's hooks the next time it starts.");
            }
        }
    }
    Ok(())
}

/// Remove the plugin from the requested agents.
pub fn uninstall(agent: PluginAgent, scope: PluginScope, dry_run: bool) -> Result<()> {
    for (agent, program) in &resolve_agents(agent, dry_run)? {
        run_steps(*agent, program, &uninstall_steps(*agent, scope), dry_run)?;
        if !dry_run {
            println!("Removed the adrs plugin from {}.", agent.label());
        }
    }
    Ok(())
}

/// Report what the plugin needs and whether each agent has it installed.
pub fn status() -> Result<()> {
    match find_on_path("adrs") {
        Some(path) => println!("adrs on PATH: {}", path.display()),
        None => println!("adrs on PATH: no (the plugin's MCP server and hooks need it)"),
    }
    for agent in Agent::ALL {
        let Some(program) = find_on_path(agent.program()) else {
            println!("{}: not found on PATH", agent.label());
            continue;
        };
        let installed = Command::new(&program)
            .args(["plugin", "list"])
            .output()
            .ok()
            .filter(|out| out.status.success())
            .map(|out| String::from_utf8_lossy(&out.stdout).contains(PLUGIN_ID));
        let state = match installed {
            Some(true) => "plugin installed",
            Some(false) => "plugin not installed",
            None => "could not list plugins",
        };
        println!("{}: {state}", agent.label());
    }
    Ok(())
}

/// Hook events the plugin handles.
#[derive(Copy, Clone, Debug, PartialEq, Eq, ValueEnum)]
pub enum HookEvent {
    /// Print a summary of the repository's ADRs as session context
    SessionStart,
    /// Lint an ADR file an agent just wrote or edited
    PostEdit,
    /// Suggest an ADR when the session changed architecture but recorded none (opt-in)
    Stop,
}

/// What a hook hands back to the agent.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct HookOutcome {
    /// Printed on stdout.
    pub stdout: String,
    /// Printed on stderr.
    pub stderr: String,
    /// Process exit code. 2 tells the agent to read stderr.
    pub code: i32,
}

/// Run a hook. Reads the agent's JSON payload from stdin when there is one.
///
/// A hook must never break an agent session, so every failure here is silent:
/// no repository, unreadable input and internal errors all exit 0 with no
/// output.
pub fn hook(event: HookEvent, start_dir: &Path) -> HookOutcome {
    let mut input = String::new();
    if !std::io::stdin().is_terminal() {
        let _ = std::io::stdin().read_to_string(&mut input);
    }
    let payload: serde_json::Value = serde_json::from_str(&input).unwrap_or_default();
    match event {
        HookEvent::SessionStart => {
            if let Some(repo) = open_repo(start_dir) {
                super::nudge::record_session_start(&repo, &payload);
            }
            session_start(start_dir)
        }
        HookEvent::PostEdit => post_edit(start_dir, &payload),
        HookEvent::Stop => {
            open_repo(start_dir).and_then(|repo| super::nudge::stop(&repo, &payload))
        }
    }
    .unwrap_or_default()
}

/// Open the repository that governs `start_dir`, if there is one.
fn open_repo(start_dir: &Path) -> Option<Repository> {
    let discovered = discover(start_dir).ok()?;
    if matches!(discovered.source, ConfigSource::Default)
        && !discovered.root.join(&discovered.config.adr_dir).is_dir()
    {
        return None;
    }
    Repository::open(&discovered.root).ok()
}

fn session_start(start_dir: &Path) -> Option<HookOutcome> {
    let repo = open_repo(start_dir)?;
    let mut adrs = repo.list().ok()?;
    if adrs.is_empty() {
        return None;
    }
    adrs.sort_by_key(|adr| std::cmp::Reverse(adr.number));

    let mut out = format!(
        "This repository records architecture decisions as ADRs in `{}` ({} so far).\n\
         Before proposing or making an architectural change, check the ADRs below and read \
         the relevant ones in full. Do not contradict an accepted ADR silently: tell the user, \
         and supersede it with a new ADR if they change the decision. Use the adrs skill and \
         the adrs MCP tools (or the `adrs` CLI) to read, create and update ADRs.\n",
        repo.config().adr_dir.display(),
        adrs.len()
    );

    let mut group = |heading: &str, wanted: &AdrStatus| {
        let matching: Vec<_> = adrs.iter().filter(|adr| &adr.status == wanted).collect();
        if matching.is_empty() {
            return;
        }
        out.push_str(&format!("\n{heading} ({}):\n", matching.len()));
        for adr in matching.iter().take(SESSION_LIST_LIMIT) {
            let title: String = adr.title.chars().take(120).collect();
            out.push_str(&format!("- {}. {}\n", adr.number, title));
        }
        if matching.len() > SESSION_LIST_LIMIT {
            out.push_str(&format!(
                "- ... and {} older; list them with the adrs tools\n",
                matching.len() - SESSION_LIST_LIMIT
            ));
        }
    };
    group("Accepted", &AdrStatus::Accepted);
    group("Proposed, not yet decided", &AdrStatus::Proposed);

    Some(HookOutcome {
        stdout: out,
        ..Default::default()
    })
}

/// The file an edit tool call wrote, from the hook payload.
fn edited_file(payload: &serde_json::Value, start_dir: &Path) -> Option<PathBuf> {
    let input = payload.get("tool_input")?;
    let path = ["file_path", "path"]
        .iter()
        .find_map(|key| input.get(key)?.as_str())?;
    let path = PathBuf::from(path);
    Some(if path.is_absolute() {
        path
    } else {
        start_dir.join(path)
    })
}

fn post_edit(start_dir: &Path, payload: &serde_json::Value) -> Option<HookOutcome> {
    let file = edited_file(payload, start_dir)?.canonicalize().ok()?;
    if file.extension().and_then(|e| e.to_str()) != Some("md") {
        return None;
    }
    let repo = open_repo(file.parent()?)?;
    let adr_dir = repo.adr_path().canonicalize().ok()?;
    if file.parent()? != adr_dir {
        return None;
    }

    let (adrs, errors) = repo.list_with_errors().ok()?;
    let same_file = |path: &Path| path.canonicalize().is_ok_and(|p| p == file);

    let mut problems = Vec::new();
    if let Some((_, error)) = errors.iter().find(|(path, _)| same_file(path)) {
        problems.push(format!("error: {error}"));
    } else {
        let adr = adrs
            .iter()
            .find(|adr| adr.path.as_deref().is_some_and(same_file))?;
        let report = lint_adr_filtered(&repo, adr).ok()?;
        for issue in &report.issues {
            let prefix = match issue.severity {
                IssueSeverity::Error => "error",
                IssueSeverity::Warning => "warning",
                IssueSeverity::Info => continue,
            };
            let line = issue
                .line
                .map(|l| format!(" (line {l})"))
                .unwrap_or_default();
            problems.push(format!(
                "{prefix}: [{}] {}{line}",
                issue.rule_id, issue.message
            ));
        }
    }
    if problems.is_empty() {
        return None;
    }

    Some(HookOutcome {
        stderr: format!(
            "adrs found problems in {}:\n{}\nFix them, then check again with 'adrs doctor'.\n",
            file.display(),
            problems.join("\n")
        ),
        code: 2,
        ..Default::default()
    })
}

// The hooks read configuration from the environment, so they are tested
// through the binary in `tests/plugin.rs`, where the environment is isolated.
#[cfg(test)]
mod tests {
    use super::*;

    fn args(steps: &[Step]) -> Vec<String> {
        steps.iter().map(|s| s.args.join(" ")).collect()
    }

    #[test]
    fn install_steps_per_agent() {
        assert_eq!(
            args(&install_steps(Agent::Claude, PluginScope::Project, "o/r")),
            [
                "plugin marketplace add o/r --scope project",
                "plugin install adrs@adrs --scope project"
            ]
        );
        assert_eq!(
            args(&install_steps(Agent::Codex, PluginScope::User, "o/r")),
            ["plugin marketplace add o/r", "plugin add adrs@adrs"]
        );
    }

    #[test]
    fn uninstall_steps_per_agent() {
        assert_eq!(
            args(&uninstall_steps(Agent::Claude, PluginScope::User)),
            [
                "plugin uninstall adrs@adrs --scope user",
                "plugin marketplace remove adrs"
            ]
        );
        assert_eq!(
            args(&uninstall_steps(Agent::Codex, PluginScope::User)),
            ["plugin remove adrs@adrs", "plugin marketplace remove adrs"]
        );
    }
}
