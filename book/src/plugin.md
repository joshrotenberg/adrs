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

Both hooks are `adrs` subcommands, so they need no shell and behave the same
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

## Without the plugin

The MCP server works on its own. See [MCP Server](./mcp.md) to configure it
directly in an agent or in Claude Desktop.
