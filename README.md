# adrs

[![Crates.io Version](https://img.shields.io/crates/v/adrs)](https://crates.io/crates/adrs)
[![crates.io](https://img.shields.io/crates/d/adrs.svg)](https://crates.io/crates/adrs)
[![docs.rs](https://img.shields.io/docsrs/adrs-core)](https://docs.rs/adrs-core)
[![CI](https://github.com/joshrotenberg/adrs/workflows/CI/badge.svg)](https://github.com/joshrotenberg/adrs/actions?query=workflow%3ACI)
[![dependency status](https://deps.rs/repo/github/joshrotenberg/adrs/status.svg)](https://deps.rs/repo/github/joshrotenberg/adrs)

A command-line tool for creating and managing [Architecture Decision Records](https://adr.github.io) (ADRs).

## Features

- **adr-tools compatible** - works with existing ADR repositories
- **Multiple formats** - supports Nygard (classic) and [MADR 4.0.0](https://adr.github.io/madr/) formats
- **Template variants** - full, minimal, bare, and bare-minimal templates
- **Tags support** - categorize ADRs with tags (NextGen mode)
- **Full-text search** - search ADR titles and content
- **Repository health checks** - `doctor` command with configurable rules (`[doctor]` in adrs.toml) and a pre-commit hook
- **Config discovery** - automatically finds ADR directory from subdirectories
- **Import/Export** - JSON-ADR format with federation support
- **MCP server** - AI agent integration via Model Context Protocol
- **Cross-platform** - macOS, Linux, and Windows binaries

## Installation

### Homebrew (macOS/Linux)

```sh
brew install adrs
```

### Cargo

```sh
cargo install adrs
```

### Docker

```sh
docker run --rm -v $(pwd):/workspace -w /workspace ghcr.io/joshrotenberg/adrs init
```

### Binary releases

Download from [GitHub Releases](https://github.com/joshrotenberg/adrs/releases).

## Quick Start

```sh
# Initialize a new ADR repository
adrs init

# Create your first decision
adrs new "Use PostgreSQL for persistence"

# List all ADRs
adrs list

# Check repository health
adrs doctor
```

## Usage

```
adrs [OPTIONS] <COMMAND>

Commands:
  init         Initialize a new ADR repository
  new          Create a new ADR
  edit         Edit an existing ADR
  list         List all ADRs
  search       Search ADRs for matching content
  link         Link two ADRs together
  status       Change an ADR's status
  renumber     Repair a duplicate or misassigned ADR number
  config       Show configuration
  doctor       Check repository health
  generate     Generate documentation (toc, graph, book)
  export       Export ADRs to different formats
  import       Import ADRs from different formats
  template     Manage ADR templates
  completions  Generate shell completions
  mcp          Start MCP server for AI agent integration (included by default)
  plugin       Set adrs up as a plugin for coding agents (Claude Code, Codex)
  cheatsheet   Show quick reference for common workflows

Options:
      --ng         Enable NextGen mode with YAML frontmatter
  -C, --cwd <DIR>  Run from a different directory
  -h, --help       Print help
  -V, --version    Print version
```

## Examples

### Create ADRs with different formats

```sh
# Classic Nygard format (default)
adrs new "Use REST API"

# MADR 4.0.0 format
adrs new --format madr "Use GraphQL"

# Minimal template
adrs new --variant minimal "Quick decision"

# With tags (NextGen mode)
adrs --ng new --tags security,api "Use JWT for authentication"
```

### Search and filter

```sh
# Full-text search
adrs search postgres

# Filter by status
adrs list --status accepted

# Filter by tag (NextGen mode)
adrs --ng list --tag security
```

### Supersede and link decisions

```sh
# Supersede an existing ADR
adrs new --supersedes 2 "Use MySQL instead"

# Link related ADRs (auto-derives reverse link)
adrs link 3 Amends 1
```

### Generate documentation

```sh
# Table of contents
adrs generate toc > doc/adr/README.md

# Graphviz dependency graph
adrs generate graph | dot -Tsvg > doc/adr/graph.svg

# mdbook
adrs generate book && cd book && mdbook serve
```

### Import/Export

```sh
# Export to JSON-ADR format
adrs export json > decisions.json

# Import from another repository
adrs import json decisions.json --renumber
```

## Agent Plugin (Claude Code, Codex)

`adrs` ships an optional plugin that sets a coding agent up to use ADRs: the MCP server, a skill on when and how to record decisions, and hooks that summarize the repository's ADRs at session start and lint an ADR after the agent edits it.

```sh
# Install for every supported agent found on PATH
adrs plugin install

# Or straight from the agent
/plugin install adrs --marketplace joshrotenberg/adrs
```

See the [Agent Plugin](https://joshrotenberg.com/adrs/plugin.html) page for scopes, hooks and removal.

## MCP Server (AI Integration)

`adrs` includes an MCP (Model Context Protocol) server for AI agent integration (enabled by default).

Add to Claude Desktop config (`claude_desktop_config.json`):

```json
{
  "mcpServers": {
    "adrs": {
      "command": "adrs",
      "args": ["mcp", "serve"],
      "cwd": "/path/to/your/project"
    }
  }
}
```

The MCP server provides tools for reading, creating, and managing ADRs. Start it with `adrs mcp serve --read-only` to expose only the read tools.

## Library

`adrs` is built on the `adrs-core` library, which can be used independently:

```toml
[dependencies]
adrs-core = "0.14"
```

```rust
use adrs_core::Repository;

let repo = Repository::open(".")?;
for adr in repo.list()? {
    println!("{}: {}", adr.number, adr.title);
}
```

See [library documentation](https://docs.rs/adrs-core) for more details.

## Documentation

Full documentation: [joshrotenberg.com/adrs](https://joshrotenberg.com/adrs/)

## Contributing

Contributions welcome! See [issues](https://github.com/joshrotenberg/adrs/issues) or open a new one.

## License

MIT or Apache-2.0
