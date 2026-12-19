# Agent Plugin

`adrs` ships an optional plugin for coding agents. It is for people who want
an agent to consult the repository's decisions before changing the
architecture, and to record new decisions as it works. Nothing changes for
anyone who does not install it.

Supported agents: [Claude Code](https://claude.com/claude-code) and the
[OpenAI Codex CLI](https://github.com/openai/codex).

## What the plugin contains

| Part | What it does |
|------|--------------|
| MCP server | Runs `adrs mcp serve`, so the agent reads and writes ADRs through the [MCP tools](./mcp.md) |
| Skill | Tells the agent when a decision deserves an ADR, how to agree it with you first, how to write one, and to supersede accepted ADRs rather than edit them |
| Session-start hook | When a session starts in a repository that has ADRs, gives the agent a short list of the accepted and proposed ones |
| Post-edit hook | After the agent writes or edits a file in the ADR directory, lints that file and hands any errors and warnings back to the agent |
| Stop hook (opt-in) | When the agent is about to finish after changing dependencies, CI, deployment or schema files without touching an ADR, asks it once to raise an ADR with you |

The plugin lives in the [`plugin/`](https://github.com/joshrotenberg/adrs/tree/main/plugin)
directory of the `adrs` repository, which is also the marketplace it is
installed from.

## Requirements

- `adrs` on your `PATH`. The plugin does not bundle the binary: the MCP server
  and the hooks run `adrs` by name. See [Installation](./installation.md).
- The agent's own command line program (`claude` or `codex`).

## Install

```sh
adrs plugin install
```

This installs the plugin into every supported agent found on `PATH`, using the
agent's own plugin commands. Restart the agent, or start a new session,
afterwards.

| Option | Description |
|--------|-------------|
| `--agent <claude\|codex\|all>` | Agent to install into. Default `all`: every agent found on `PATH` |
| `--scope <user\|project>` | Where Claude Code records the plugin. Default `user` |
| `--source <SOURCE>` | Marketplace to install from: `owner/repo`, a git URL, or a local path. Default `joshrotenberg/adrs` |
| `--dry-run` | Print the agent commands instead of running them |

`--dry-run` shows exactly what would run:

```sh
$ adrs plugin install --agent claude --scope project --dry-run
claude plugin marketplace add joshrotenberg/adrs --scope project
claude plugin install adrs@adrs --scope project
```

You can run those commands yourself instead, or install from inside the
agent:

```text
/plugin install adrs --marketplace joshrotenberg/adrs
```

### Scopes

- `user` (default): the plugin is available to you in every project.
- `project`: Claude Code records the plugin in the project's
  `.claude/settings.json`. Commit that file to recommend the plugin to
  everyone who works on the repository; each person still installs it once.

`--scope` applies to Claude Code. Codex installs plugins for the user.

### Codex and hooks

Codex does not run a plugin's hooks until you have reviewed them. It asks the
next time it starts after the install.

## Check and remove

```sh
adrs plugin status       # is adrs on PATH, and which agents have the plugin
adrs plugin uninstall    # remove the plugin and its marketplace entry
```

`uninstall` takes the same `--agent`, `--scope` and `--dry-run` options as
`install`.

## The hooks

The hooks are `adrs` subcommands, so they need no shell and behave the same
on every platform. They never fail a session: outside an ADR repository, or on
input they do not understand, they print nothing and exit successfully.

### Session start

`adrs plugin hook session-start` prints the ADR directory, how many ADRs there
are, and the accepted and proposed ADRs by number and title, newest first and
at most 30 of each. The agent receives this as context. In a directory with no
ADR repository it prints nothing.

### Post edit

`adrs plugin hook post-edit` runs after the agent's file-writing tools. It
reads the edited file's path from the hook input and does nothing unless the
file is a Markdown file directly inside the ADR directory. It then runs the
same per-file checks as [`adrs doctor`](./commands/doctor.md), honoring
`[doctor]` ignore rules. If there are errors or warnings it prints them and
exits with code 2, which tells the agent to read them.

### Stop (opt-in)

`adrs plugin hook stop` runs when the agent is about to finish a turn. It is
off by default. Turn it on for a repository in its config:

```toml
[plugin]
nudge = true
```

or by setting `ADRS_PLUGIN_NUDGE=1` in the agent's environment. The variable,
when set, wins over the config, so `ADRS_PLUGIN_NUDGE=0` turns the nudge off
for one person even where the repository turns it on. For one project in
Claude Code, put the variable in `.claude/settings.json`:

```json
{
  "env": { "ADRS_PLUGIN_NUDGE": "1" }
}
```

When it is on, the hook asks the agent to continue, once per session, if all
of these hold:

- the directory is in a git work tree and has an ADR repository;
- since the session started, a file changed that usually carries an
  architectural decision (see the table below);
- no file in the ADR directory was added or changed in the session.

The agent is told which files changed and asked to tell you and ask whether
you want an ADR. It is told not to write one without your agreement, and to
finish quietly if the change is routine or you have already declined.

| Kind | Files |
|------|-------|
| Dependencies or build | `Cargo.toml`, `package.json`, `pyproject.toml`, `setup.py`, `Pipfile`, `requirements*.txt`, `go.mod`, `Gemfile`, `*.gemspec`, `pom.xml`, `build.gradle(.kts)`, `build.sbt`, `*.csproj`, `composer.json`, `mix.exs`, `Package.swift`, `deno.json`, `CMakeLists.txt` |
| CI | `.github/workflows/`, `.circleci/`, `.gitlab-ci.yml`, `Jenkinsfile`, `azure-pipelines.yml` |
| Deployment or infrastructure | `Dockerfile*`, `docker-compose*`, `compose.yml`, `compose.yaml`, `*.tf`, `helm/`, `k8s/`, `kubernetes/` |
| Database schema | `migrations/` |

Lock files are not counted. The check is by file name only: a version bump in
`Cargo.toml` triggers it the same way a new dependency does, which is why it
is opt-in and limited to once per session.

"Since the session started" is worked out with git. The session-start hook
records the checked-out commit and the files that were already changed; the
stop hook compares against that, so commits made during the session count and
changes that were there before it do not. A file that was already changed
when the session started is not counted even if the agent changes it again.
The record is a small file in the system temp directory (override with
`ADRS_PLUGIN_STATE_DIR`); records older than 14 days are removed.

## Without the plugin

The MCP server works on its own. See [MCP Server](./mcp.md) to configure it
directly in an agent or in Claude Desktop.
