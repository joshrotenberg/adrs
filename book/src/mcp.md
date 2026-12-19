# MCP Server

`adrs` includes an MCP (Model Context Protocol) server for AI agent integration. This allows AI assistants like Claude to read, search, create, and manage ADRs directly.

## Installation

The MCP server is included by default since v0.6.1. A plain `cargo install adrs` includes it.

For HTTP transport support (independent server mode):

```sh
cargo install adrs --features mcp-http
```

## Configuration

### Claude Desktop

Add to your `claude_desktop_config.json`:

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

### HTTP Mode

For independent server operation:

```sh
adrs mcp serve --http 127.0.0.1:3000
```

Then configure Claude with:

```json
{
  "mcpServers": {
    "adrs": {
      "url": "http://127.0.0.1:3000/mcp"
    }
  }
}
```

### Read-only mode

```sh
adrs mcp serve --read-only
```

With `--read-only` the server registers only the 12 read and analysis tools.
The 7 write tools (`init_repository`, `create_adr`, `update_status`,
`link_adrs`, `update_content`, `update_tags`, `bulk_update_status`) are not
listed and cannot be called. Use it when an agent should consult decisions but
not change them. Resources and the `check_against_adrs` prompt are still
served; the `record_decision` prompt, which ends in a write, is not.

### What clients see

- **Instructions**: the initialize result carries short workflow guidance:
  check the repository first, search before recording, supersede rather than
  edit an accepted ADR. In read-only mode it also says that the write tools
  are absent.
- **Annotations**: every tool has a title and `readOnlyHint`,
  `destructiveHint`, `idempotentHint` and `openWorldHint` (always `false`;
  the tools touch only the local repository). `update_status`,
  `bulk_update_status`, `update_content` and `update_tags` are marked
  destructive because they overwrite existing text; `create_adr`,
  `link_adrs` and `init_repository` only add.
- **Enums**: `status` on `update_status` and `bulk_update_status`,
  `link_type`, and `create_adr`'s `format` and `variant` list their allowed
  values in the input schema. The server still accepts them in any case.
  Status filters on `list_adrs` and `search_adrs` stay free text, since they
  also match custom statuses.
- **Resources**: `adr://index` lists every ADR with its number, title,
  status and URI, and the `adr://{number}` template serves one ADR's markdown
  file as it is on disk. Clients that support resources can attach an ADR to
  the conversation (for example with an @-mention) without a tool call. ADR
  numbers complete through `completion/complete`.
- **Prompts**: `record_decision` (argument `decision`) walks through
  recording a new ADR: check it is not already recorded, gather context from
  the user, create it once they agree. `check_against_adrs` (argument
  `change`) reviews a proposed change against the accepted ADRs. Many clients
  offer prompts as slash commands.
- **Output schemas**: every tool except `export_adrs` publishes an
  `outputSchema`, and every successful result carries the same JSON as
  `structuredContent` alongside the text. `export_adrs` returns a JSON-ADR
  document, which names its own schema in `$schema`.

### Output format

Since 0.15, tool results are compact JSON (one line, no indentation). Built-in
statuses are lowercase (`accepted`), the same as in frontmatter and filters;
custom statuses are returned as written. Link kinds use their kebab-case names
(`superseded-by`). File paths are relative to the repository root, with `/`
separators. `list_adrs`, `search_adrs` and `run_doctor` return at most 50
items unless `limit` says otherwise, along with `total` (the count before
paging) and `next_offset` (the `offset` for the next page, or `null` on the
last page).

## Empty-state bootstrap

Agents typically register the MCP server with a static command and working
directory, then start it on demand. That directory may not be an ADR repository
yet.

The server starts even when its bound directory is not initialized. Before
initialization:

- repository-dependent tools return a structured "repository not initialized"
  error and the server stays alive; and
- the `init_repository` tool is available to create the repository in place.

Call `init_repository` (optionally with `nextgen: true` and/or a custom
`adr_dir`) to bootstrap the repository, then use the other tools in the same
session without restarting the server. Initialization operates only on the
bound root. Like CLI `adrs init`, it is idempotent: an existing matching
config (`adrs.toml`, `.adrs.toml`, or `.adr-dir`) is left in place.

## Available Tools

The MCP server provides 19 tools organized by function:

### Read Operations

| Tool | Description |
|------|-------------|
| `list_adrs` | List all ADRs with optional status/tag/date/decider filters |
| `get_adr` | Get full content of an ADR by number |
| `search_adrs` | Search ADR titles and content with optional status filter and case sensitivity |
| `get_adr_sections` | Get ADR with parsed sections (context, decision, consequences) |
| `get_related_adrs` | Get all ADRs linked to/from a specific ADR |
| `get_repository_info` | Get repository mode, ADR count, and configuration |
| `run_doctor` | Check repository health: broken links, parse errors, duplicate numbers, plus config warnings |
| `export_adrs` | Export ADRs to JSON-ADR format with optional filtering |
| `list_templates` | List built-in templates and the configured defaults, or show one template's text |

### Write Operations

| Tool | Description |
|------|-------------|
| `init_repository` | Initialize an ADR repository at the server's bound directory (compatible or NextGen mode) |
| `create_adr` | Create a new ADR (uses the repository's configured default status; proposed if not configured) |
| `update_status` | Change an ADR's status |
| `link_adrs` | Create bidirectional links between ADRs |
| `update_content` | Update ADR sections (context, decision, consequences, and the MADR sections) |
| `update_tags` | Add or replace tags (NextGen mode only) |
| `bulk_update_status` | Update multiple ADR statuses at once |

### Analysis Tools

| Tool | Description |
|------|-------------|
| `validate_adr` | Check ADR structure and report issues |
| `compare_adrs` | Compare two ADRs and show differences |
| `suggest_tags` | Suggest tags with a keyword heuristic |

## Tool Details

### list_adrs

List all ADRs with optional filtering.

**Parameters:**
- `status` (optional): Filter by status (proposed, accepted, deprecated, superseded)
- `tag` (optional): Filter by tag (NextGen mode)
- `since` (optional): Filter ADRs on or after this date (YYYY-MM-DD, inclusive)
- `until` (optional): Filter ADRs on or before this date (YYYY-MM-DD, inclusive)
- `decider` (optional): Filter by decider name -- case-insensitive substring match against decision_makers
- `offset` (optional): Skip this many results (default 0)
- `limit` (optional): Return at most this many results (default 50)

**Example response** (indented here for reading):
```json
{
  "total": 1,
  "next_offset": null,
  "adrs": [
    {
      "number": 1,
      "title": "Use PostgreSQL for persistence",
      "status": "accepted",
      "date": "2026-01-15",
      "tags": ["database", "infrastructure"]
    }
  ]
}
```

### get_adr

Get the full content of a specific ADR.

**Parameters:**
- `number` (required): The ADR number

**Returns:** Complete ADR including title, status, content, and links.

### search_adrs

Search ADRs for matching text.

**Parameters:**
- `query` (required): Search text
- `title_only` (optional): Only search titles (default: false)
- `status` (optional): Filter results by ADR status
- `case_sensitive` (optional): Perform case-sensitive search (default: false)
- `offset` (optional): Skip this many results (default 0)
- `limit` (optional): Return at most this many results (default 50)

The query is split into words, and an ADR matches when every word appears
somewhere in its title, body sections, tags or people. MADR sections the
parser does not keep (Considered Options, Pros and Cons) are searched too and
reported as `Body`.

**Returns:** `total`, `next_offset`, and a `results` array of matching ADRs with match snippets showing which section matched and context around the match.

### init_repository

Initialize an ADR repository at the directory the server is bound to (its
current working directory, or the path given with `-C`). This lets a client
bootstrap a first-run repository without an interactive `adrs init` step. See
[Empty-state bootstrap](#empty-state-bootstrap) above.

The tool operates only on the bound root. It does not create parent
directories, does not accept a per-call path, and is idempotent like CLI
`adrs init`: an existing matching config (`adrs.toml`, `.adrs.toml`, or
`.adr-dir`) is left in place. `nextgen` does not convert a reused
`.adr-dir` or `.adrs.toml` into `adrs.toml`.

On a repository that is already initialized, an `adr_dir` that differs from
the configured one is refused, so existing ADRs are never left behind. A
`nextgen: true` request against a compatible repository keeps the existing
configuration and reports it in `warnings`.

**Parameters:**
- `nextgen` (optional): Initialize in NextGen mode (`adrs.toml`, YAML
  frontmatter). Defaults to `false` (compatible mode, `.adr-dir`). Equivalent
  to `adrs --ng init`. When reuse applies, this flag does not choose or
  convert the existing file.
- `adr_dir` (optional): ADR directory relative to the root (default `doc/adr`).
  Must be relative and stay within the root.

**Returns:** The `mode`, the absolute `root`, and, relative to it,
`config_path`, `adr_directory`, `initial_adr_path`, plus `warnings`. `config_path` is the file that
exists after the call: a reused `adrs.toml`, `.adrs.toml`, or `.adr-dir` if
one was already present and matched, otherwise the file this init wrote.

### create_adr

Create a new ADR. Uses the repository's configured default status (proposed
if not configured); the created ADR still requires human review before
acceptance.

**Parameters:**
- `title` (required): ADR title
- `context` (optional): Context section content
- `decision` (optional): Decision section content
- `consequences` (optional): Consequences section content
- `supersedes` (optional): ADR number this supersedes
- `status` (optional): `proposed`, `accepted`, `deprecated` or `rejected`, instead of the configured default, as with `adrs new --status`. `superseded` is refused: set `supersedes` on the ADR that replaces it instead.
- `link` (optional): `{target, link_type}` with `link_type` one of `amends`, `amended-by` or `relates-to`, as with `adrs new --link`. The reverse link is written on the target. A missing target is refused before anything is written.
- `format` (optional): Template format -- `nygard` or `madr` for MADR 4.0.0 format. Defaults to `[templates].format`, then `nygard`.
- `variant` (optional): Template variant -- `full`, `minimal`, `bare`, or `bare-minimal`. Defaults to `[templates].variant`, then `full`.
- `template` (optional): Path to a custom Jinja2 template file within the repository root, absolute or relative. Paths escaping the root, including through symlinks, are rejected. Overrides format, variant, and configuration.
- `decision_makers` (optional): List of people who made the decision (most useful with MADR format)
- `consulted` (optional): List of people consulted for input (most useful with MADR format)
- `informed` (optional): List of people kept informed (most useful with MADR format)

  `decision_makers`, `consulted` and `informed` need NextGen mode; in compatible mode the call is refused.
- `tags` (optional): Tags for categorization. Need NextGen mode: in compatible mode the call is refused and no ADR is written, as with `adrs new --tags`.
- `decision_drivers` (optional, MADR): List of decision drivers for `## Decision Drivers`
- `considered_options` (optional, MADR): List of options, each `{title, description?, pros?, neutral?, cons?}`. The titles fill `## Considered Options`; options with a description or arguments get a `###` subsection under `## Pros and Cons of the Options`, with arguments written as `Good, because ...`, `Neutral, because ...` and `Bad, because ...`.
- `confirmation` (optional, MADR): Text for `### Confirmation` under Decision Outcome
- `more_information` (optional, MADR): Text for `## More Information`

The MADR parameters need the built-in MADR template (`format: "madr"`, no
custom template). The `minimal` and `bare-minimal` variants accept only option
titles. Supplying every section leaves no template placeholder text; the
response's `warnings` lists any section that still has some.

Template selection follows the CLI: an explicit `template` takes precedence.
Otherwise, `[templates].custom` is used when neither `format` nor `variant`
is explicitly supplied. Supplying either selects a built-in template, with
the other setting falling back to configuration. Missing or unreadable template
files return an error before creating an ADR. Configured custom paths are trusted
and may refer to files outside the repository.

With a custom template, content parameters are passed to `{{ context }}`,
`{{ decision }}`, and `{{ consequences }}` before rendering. Include these
variables where content should appear, regardless of the heading language.
Templates without these variables retain their static text. Metadata and tags
are also available during rendering. Template rendering failures leave no new
ADR and do not mark an existing ADR superseded.

For example, create an ADR with a [custom template](templates.md#custom-templates)
containing French headings:

```json
{
  "title": "Utiliser PostgreSQL",
  "template": "templates/adr-fr.md",
  "context": "Nous avons besoin de persistance.",
  "decision": "Utiliser PostgreSQL.",
  "consequences": "Former l’équipe."
}
```

### update_status

Change an ADR's status.

**Parameters:**
- `number` (required): ADR number
- `status` (required): New status (proposed, accepted, deprecated, superseded, rejected)
- `superseded_by` (optional): Number of the superseding ADR. Only valid with status `superseded`; any other status is refused.

With `superseded_by`, the ADR gets a superseded-by link and the superseding ADR gets the matching supersedes link. Moving an ADR out of `superseded` removes both links.

### link_adrs

Create bidirectional links between ADRs.

**Parameters:**
- `source` (required): Source ADR number
- `target` (required): Target ADR number
- `link_type` (required): Link type (`supersedes`, `superseded-by`, `amends`, `amended-by`, `relates-to`)

Repeating a link that already exists changes nothing. An ADR cannot be linked to itself.

### validate_adr

Validate an ADR's structure and content.

**Parameters:**
- `number` (required): ADR number to validate

**Returns:** `number`, `title`, `valid` (no error-severity issues), the
error, warning and info counts, `issues`, and a `sections` summary (whether
context, decision and consequences are present and non-empty). The issues are
exactly what `run_doctor` reports for this ADR: its per-file lint issues plus
repository-wide ones that concern it, such as a broken link it holds, with the
`[doctor]` ignores applied. Each issue has the same fields as in `run_doctor`.

### compare_adrs

Compare two ADRs side by side.

**Parameters:**
- `source` (required): First ADR number
- `target` (required): Second ADR number

**Returns:** Structural comparison of title, status, and content sections.

### suggest_tags

Suggest tags with a keyword heuristic: words in the ADR are matched against
common architectural categories. Treat the result as a starting point.

**Parameters:**
- `number` (required): ADR number to analyze
- `max_tags` (optional): Maximum number of tags to suggest (default: 5)

**Returns:** Suggested tags with confidence scores and reasons.

### run_doctor

Run health checks on the ADR repository.

**Parameters:**
- `severity` (optional): List only issues at or above this severity: `error`, `warning` or `info`
- `offset` (optional): Skip this many issues (default 0)
- `limit` (optional): List at most this many issues (default 50)

The counts always cover every issue, whatever the filter.

**Returns:** Health report with issue counts, `total` and `next_offset` for
the selected issues, issue details, and
`config_warnings` (the same non-fatal diagnostics CLI `adrs doctor` prints
on stderr, such as both `adrs.toml` and `.adrs.toml` being present). Each
issue includes severity (error/warning/info), rule ID, rule name, message,
and location.

### export_adrs

Export ADRs to JSON-ADR format.

**Parameters:**
- `numbers` (optional): Array of ADR numbers to export (exports all if omitted)
- `metadata_only` (optional): If true, exclude content sections from output (default: false)

**Returns:** JSON-ADR format export with schema, version, and ADR array.

### list_templates

The MCP counterpart of `adrs template list` and `adrs template show`. Works
without a repository.

**Parameters:**
- `format` (optional): `nygard` or `madr`; include that built-in template's text
- `variant` (optional, needs `format`): `full` (default), `minimal`, `bare` or `bare-minimal`

**Returns:** `formats` and `variants` with descriptions, `configured` (the
repository's `[templates]` format, variant and custom path, or `null` without
a repository), and `template` with the text when `format` is given.

### get_adr_sections

Get an ADR with its sections parsed out.

**Parameters:**
- `number` (required): ADR number

**Returns:** Number, title, status, date, tags, the `context`, `decision` and
`consequences` sections, and the ADR's links (`kind`, `target`, `description`).

### get_related_adrs

Get every ADR linked to or from an ADR.

**Parameters:**
- `number` (required): ADR number

**Returns:** The ADR's number and title, and a `related` array. Each entry has
the other ADR's `number` and `title`, the `link_type` (`supersedes`,
`superseded-by`, `amends`, `amended-by`, `relates-to` or a custom kind), and a
`direction` (outgoing for a link this ADR holds, incoming for one that points
at it). A relationship recorded on both ADRs, such as `supersedes` on one and
`superseded-by` on the other, is listed once, as the outgoing link.

### get_repository_info

Describe the repository.

**Parameters:** None

**Returns:** `mode` (compatible or nextgen), `adr_count`, `adr_directory`, and
`statuses` with counts for proposed, accepted, deprecated, superseded,
rejected and other.

### update_content

Change an ADR's title, or replace one or more of its sections.

**Parameters:**
- `number` (required): ADR number
- `title` (optional): New title. The frontmatter `title` and the H1 heading
  are rewritten, the file is renamed when the title's slug changes, and
  markdown links to it in other ADRs get the new file name (and the new title,
  where the link text was `N. Old title`). The response adds `title`,
  `renamed_from` and `updated_references`; files outside the ADR directory
  that still name the old file are listed in `warnings`, not rewritten.
- `context` (optional): New context section
- `decision` (optional): New decision section
- `consequences` (optional): New consequences section
- `decision_drivers`, `considered_options`, `confirmation`, `more_information`
  (optional, MADR): As for `create_adr`. The ADR's file must have the matching
  heading; otherwise the call returns an error and changes nothing.

At least a title or one section is required. A section that is omitted keeps its current
text.

Use it to fix typos, add missing facts or rework a `proposed` ADR. When
`decision` is set on an ADR that is accepted, superseded, deprecated or
rejected, the change is still written and the response includes a `warnings`
entry pointing at superseding the ADR instead.

### update_tags

Add or replace an ADR's tags. NextGen mode only; a compatible-mode repository
returns an error.

**Parameters:**
- `number` (required): ADR number
- `tags` (required): Tags to add
- `replace` (optional): If true, replace all tags; otherwise append tags that
  are not already present (default: false)

Tags that differ only by case are one tag: the first spelling is kept.

### bulk_update_status

Set the same status on several ADRs.

**Parameters:**
- `numbers` (required): ADR numbers to update
- `status` (required): New status
- `superseded_by` (optional): With status `superseded`, the ADR that
  supersedes them

**Returns:** `updated` and `failed` arrays and a summary. Each ADR is updated
on its own: a failure on one (for example a number that does not exist) is
listed in `failed` with its error and does not stop the others.

## Usage Examples

### Ask Claude to list your ADRs

> "What architectural decisions have been made in this project?"

Claude will use `list_adrs` to retrieve and summarize your ADRs.

### Search for specific topics

> "Are there any decisions about authentication?"

Claude will use `search_adrs` with "authentication" to find relevant ADRs.

### Create a new ADR

> "Create an ADR for using Redis as our caching layer"

Claude will use `create_adr` with the title and may populate initial content based on your discussion.

### Review and accept ADRs

> "Accept ADRs 5, 6, and 7"

Claude will use `bulk_update_status` to accept multiple ADRs.

### Analyze decisions

> "Compare ADR 2 with ADR 8 to see how our database choice evolved"

Claude will use `compare_adrs` to show the differences.

## Best Practices

1. **Human Review**: ADRs created by AI use the repository's configured
   default status (proposed if not configured). Review before accepting.

2. **Provide Context**: Give Claude context about your architecture when asking it to create ADRs.

3. **Use Tags**: In NextGen mode, use `suggest_tags` to maintain consistent categorization.

4. **Validate Often**: Use `validate_adr` to ensure ADRs have complete content.

5. **Link Related Decisions**: Use `link_adrs` to maintain decision traceability.

## See Also

- [Configuration](./configuration.md) - Repository configuration
- [Formats](./formats.md) - ADR format options
- [Compatibility](./compatibility.md) - NextGen vs Compatible mode
