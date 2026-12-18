# doctor

Check the health of your ADR repository.

## Usage

```
adrs doctor [OPTIONS]
```

## Options

| Option | Description |
|--------|-------------|
| `--ng` | No-op for `doctor` (prints a note; see below) |
| `--ignore <RULE>` | Ignore a rule by ID or name (repeatable); merged with `[doctor].ignore` in `adrs.toml` |
| `--warnings-as-errors` | Exit with status 1 if there are warnings, not just errors |
| `-C, --cwd <DIR>` | Working directory |
| `-h, --help` | Print help |

## Description

Runs diagnostic checks on your ADR repository and reports any issues found.

The global `--ng` flag has no effect on `doctor`. Lint rules detect each ADR's
format (Nygard or MADR) from the file itself, so the repository mode does not
change which checks run. Passing `--ng doctor` prints a note to that effect
rather than ignoring the flag silently.

## Checks Performed

`doctor` runs every per-ADR lint rule on each record, then the repository-wide
checks. Rule IDs and names can be used in `[doctor] ignore` and per-record
suppressions (see [Configuration](#configuration)).

### Per-ADR rules

| ID | Name | Default severity | Checks |
|----|------|------------------|--------|
| ADR001 | `adr-title-format` | error | The title follows the format for its type (`# N. Title` for Nygard) |
| ADR002 | `adr-required-status` | error | A status is defined (warning when the frontmatter cannot be parsed) |
| ADR003 | `adr-required-date` | error | A date is defined (warning when the frontmatter cannot be parsed) |
| ADR004 | `adr-required-context` | error | A context section is present |
| ADR005 | `adr-required-decision` | error | A decision section is present |
| ADR006 | `adr-required-consequences` | error | A Nygard ADR has a consequences section |
| ADR007 | `adr-valid-status` | warning | The status is a recognized value |
| ADR008 | `adr-date-format` | warning | The date is ISO 8601 (`YYYY-MM-DD`) |
| ADR009 | `adr-filename-matches-number` | warning | The filename number matches the number in the title |
| ADR014 | `adr-non-empty-sections` | warning | Sections hold content, not template placeholders |
| ADR015 | `adr-decision-drivers-format` | info | A MADR Decision Drivers section is a bullet list |
| ADR016 | `adr-considered-options-format` | info | A MADR Considered Options section lists at least two options |
| ADR017 | `adr-consequences-structure` | info | MADR consequences separate good and bad outcomes |
| `parse-error` | `parse-error` | error | The file can be parsed as an ADR |

### Repository-wide checks

| ID | Name | Default severity | Checks |
|----|------|------------------|--------|
| ADR010 | `adr-superseded-has-replacement` | warning | A superseded ADR links to the ADR that replaces it |
| ADR011 | `adr-sequential-numbering` | warning | ADR numbers have no gaps |
| ADR012 | `adr-no-duplicate-numbers` | error | No two ADRs share a number; fix with [renumber](./renumber.md) |
| ADR013 | `adr-valid-adr-links` | warning (error for a frontmatter link) | Links to other ADRs point to files that exist |
| `asymmetric-link` | `adr-asymmetric-link` | warning | A link has its reverse on the target (`Amends` and `Amended by`) |
| `status-mismatch` | `adr-status-mismatch` | warning | A frontmatter `status` agrees with the body `## Status` section (NextGen Nygard); fix with `adrs status N <status>` |

A rule that fails to run is reported as an error under its own ID with the
message `Rule failed: ...`.

## Examples

### Healthy Repository

```sh
adrs doctor
```

Output:

```
No issues found. Your ADR repository is healthy!
```

### Repository with Issues

```sh
adrs doctor
```

Output:

```
error: [ADR012] doc/adr/0003-duplicate.md: Duplicate ADR number 2. Also used in: doc/adr/0002-use-postgresql.md
warning: [ADR009] Filename number (0003) does not match title number (2) [doc/adr/0003-duplicate.md:1]

Found 1 error(s), 1 warning(s), 0 info(s)
```

Each line has the form `<severity>: [<rule ID>] <message> [<location>]`. Rule
IDs like `ADR009` and `ADR012` map to the checks below.

## Severity Levels

| Level | Description |
|-------|-------------|
| info | Informational, no action needed |
| warning | Potential issue, but not critical |
| error | Problem that should be fixed |

## Exit Codes

| Code | Description |
|------|-------------|
| 0 | No issues, or only warnings/info (default) |
| 1 | One or more errors, or warnings with `--warnings-as-errors` / `warnings_as_errors = true` |

By default, warnings alone do not fail the check; only errors do. Pass
`--warnings-as-errors` (or set `warnings_as_errors = true` in `[doctor]`) to
also fail on warnings. This allows using `doctor` in CI pipelines:

```yaml
- name: Check ADR health
  run: adrs doctor
```

## Configuration

`doctor` reads a `[doctor]` section from `adrs.toml` (or `.adrs.toml`):

```toml
[doctor]
# Rule IDs or rule names to suppress (matched case-insensitively)
ignore = ["ADR011"]

# Exit with status 1 if there are warnings, not just errors
warnings_as_errors = false
```

`--ignore` flags on the command line merge with (do not replace) `[doctor].ignore`
from config, so you can suppress an extra rule for a single run without editing
`adrs.toml`. `--warnings-as-errors` on the command line ORs with
`[doctor].warnings_as_errors`, so either one being set is enough to make warnings
fail the check.

### Suppressing a rule for specific records

`[doctor].ignore` applies to the whole repository, which means one record with a
false positive costs you the rule everywhere. To scope a suppression instead, add
one or more `[[doctor.ignore_path]]` entries:

```toml
[[doctor.ignore_path]]
glob = "doc/adr/0025-*.md"
rules = ["ADR014"]
```

`glob` is matched against each record's path relative to the project root, using
forward slashes on every platform. `rules` accepts rule IDs or rule names, matched
case-insensitively, the same as `[doctor].ignore`.

Two cases produce a warning on stderr rather than failing:

- A glob that does not compile. The rest of the config still applies, but the
  entry does not, so you are told instead of assuming the exemption is live.
- An entry naming `ADR010`, `ADR011`, or `ADR012`. Those rules report on the
  repository as a whole rather than on a file, so there is no path to match and a
  scoped exemption for them can never fire. Use `[doctor].ignore` for those.

If both `adrs.toml` and `.adrs.toml` exist, the same stderr warning convention
as unrecognized config keys applies: `adrs.toml` is used, and commands (including
`doctor`) print which file was picked. MCP `run_doctor` returns that same string
in `config_warnings`. This is not a lint rule.

## Pre-commit Hook

`adrs` ships a [pre-commit](https://pre-commit.com) hook (also compatible
with [prek](https://prek.j178.dev)) that runs `doctor` whenever a markdown
file changes. Add it to your `.pre-commit-config.yaml`:

```yaml
repos:
  - repo: https://github.com/joshrotenberg/adrs
    rev: v0.14.0
    hooks:
      - id: adrs-doctor
```

The hook uses `language: system`, so it expects `adrs` to already be on
`PATH`. See [Installation](../installation.md) for ways to install it
(`cargo install adrs`, a release binary, Homebrew, etc.).

The hook triggers on any staged `.md` file but always checks the whole
repository, since `doctor`'s checks (numbering, links, superseded status)
are repository-wide. If your ADRs live outside the default directory, scope
the trigger further with `files:` in your own config, e.g.:

```yaml
      - id: adrs-doctor
        files: ^doc/adr/.*\.md$
```

## Related

- [list](./list.md) - List ADRs
- [link](./link.md) - Fix broken links
