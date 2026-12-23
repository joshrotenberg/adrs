# Changelog

All notable changes to this project will be documented in this file.

## [Unreleased]

## [0.15.1] - 2026-12-23

### Miscellaneous

- Update Cargo.lock dependencies


## [0.15.0] - 2026-12-20

### Breaking Changes

- **BREAKING:** **core:** Non_exhaustive Error without CLI advice; add update_body
- **BREAKING:** **core:** Typed config fields, FilteredReport, config type re-exports
- **BREAKING:** **core:** Add AdrStatus::Rejected; mark AdrStatus and LinkKind non_exhaustive
- **BREAKING:** **core:** One machine spelling for link kinds in frontmatter and MCP output
- **BREAKING:** **mcp:** Compact JSON, lowercase statuses, relative paths, paged results
- **BREAKING:** One validator for MCP validate_adr and adrs doctor
- **BREAKING:** `[plugin] nudge` config key; config structs are non_exhaustive
- **BREAKING:** **mcp:** Fold get_adr_sections into get_adr and remove compare_adrs

### Features

- **mcp:** Add ADR resources, prompts, list_templates and create_adr status/link
- **mcp:** Change an ADR's title with update_content
- **mcp:** Publish outputSchema and structuredContent for every tool

### Refactoring

- **mcp:** Tool implementations return typed results and errors
- Move suggest_tags keyword heuristic into adrs-core


## [0.14.1] - 2026-12-19

### Bug Fixes

- **mcp:** Ask before init, and warn on settled decision edits
- **core:** Give the rejected status one spelling
- **mcp:** Sharper suggest_tags and consistent tool output
- **cli:** Refuse an unknown status filter in list and search

### Features

- **mcp:** Fill MADR sections from create_adr and update_content
- **mcp:** Workflow instructions, full tool annotations and input enums
- Word search across all sections, and paging for MCP list, search and doctor

### Miscellaneous

- Release v0.14.0

### Refactoring

- Share list filters and text search between the CLI and MCP
- **mcp:** Split mcp.rs into modules
- **core:** Add NewAdr and Repository::create_new, use it for `adrs new`
- **mcp:** Create_adr goes through Repository::create_new
- **mcp:** Check status filters with the core rule


## [0.14.0] - 2026-12-18

### Bug Fixes

- **mcp:** Accept rejected status and refuse unsafe create, init and status calls
- **new:** Reject a malformed --link and a missing target before writing
- **parse:** Read legacy links whose kind contains a hyphen
- **mcp:** Refuse bad filters, unknown arguments and ambiguous numbers
- **mcp:** Close the gaps the review of the argument checks found
- **mcp:** Refuse duplicate numbers on links, supersedes and reverse links
- **mcp:** Let status changes skip a missing superseded-by target
- **mcp:** Explain a missing ADR directory and a parent repository
- **mcp:** Report bulk superseded_by misses per ADR and clarify open errors
- **mcp:** Count unparseable files as claims on an ADR number
- **mcp:** Keep MADR sections apart and report what create_adr left unfilled
- **core:** Make linking idempotent and refuse self-links
- **core:** Read a custom status from a one-line status paragraph

### Documentation

- Fix book pages that no longer match the tool
- Document renumber, read-only MCP, MCP tools, doctor rules, MSRV, config sources

### Features

- Add an agent plugin for Claude Code and Codex
- **plugin:** Add an opt-in Stop hook that suggests recording an ADR

### Miscellaneous

- Run doctests and the shipped feature sets with --locked
- Release 0.14.0 instead of 0.13.2

### Testing

- Isolate tests from the caller's environment
- Stop discovery at the temp directory in the global config test
- Cover list, search, init, doctor issues and init roots; round-trip property
- Only check the plugin's MCP command in builds with the mcp feature


### Security

- Update serde_json to 1.0.157, which fixes skipped JSON validation when
  deserializing RawValue from a Map (RUSTSEC-2026-0649), a stack overflow when
  parsing Value from untrusted input (RUSTSEC-2026-0650), and a non-UTF-8
  error message for a bool map key (RUSTSEC-2026-0659).

## [0.13.1] - 2026-12-04

### Bug Fixes

- Keep existing config on init and ignore directory-named configs


### Security

- Bump mdbook-lint to 0.16 in adrs-core, which drops chrono
  (RUSTSEC-2026-0543), humantime (RUSTSEC-2026-0542), rustix 1.0.8
  (RUSTSEC-2026-0486), bincode (RUSTSEC-2025-0141) and yaml-rust
  (RUSTSEC-2024-0320) from the dependency tree.
- Update futures to 0.3.34 and hyper to 1.13.0, which drops the unmaintained
  pin-utils (RUSTSEC-2026-0441). Both are dependencies of the MCP server,
  which the default `mcp` feature enables.

## [0.13.0] - 2026-10-31

### Bug Fixes

- Preserve links in MADR frontmatter
- Support custom templates in MCP create_adr
- Render MCP content before creating custom-template ADRs


### Security

- Require Tokio 1.53.3 to resolve RUSTSEC-2026-0386 (#402). Tokio is a
  dependency of the MCP server, which the default `mcp` feature enables.
- Require pulldown-cmark 0.13.5 to resolve RUSTSEC-2026-0414 (#411). The
  advisory needs the wikilinks option, which adrs does not enable; markdown
  parsing uses default options.

### Bug Fixes

- MCP `create_adr` supports explicit and configured custom templates, rendering
  content parameters directly so localized headings work without partial writes.
- MCP `create_adr` now honors configured template format and variant defaults
  instead of always using Nygard/full. Explicit format or variant parameters
  override the configured custom template, matching the CLI.
- Explicit MCP template paths must remain within the repository root, including
  after symlink resolution. Configured custom paths remain unrestricted.

## [0.12.1] - 2026-09-03

### Testing

- **mcp:** Exercise the tool surface in a non-default adr_dir


## [0.12.0] - 2026-09-03


## [0.11.1] - 2026-09-03

### Bug Fixes

- Honor --status and default_status when superseding (closes #371)
- Use on-disk filenames for generate toc/graph/book links
- Preserve Unicode in filename slugs instead of transliterating (closes #370)
- Keep search snippets on UTF-8 boundaries (closes #379)
- Lowercase snippet text the same way the callers match on it
- Resolve MCP init_repository's adr_dir from the existing config
- Don't swallow the dual-TOML warning when ADRS_CONFIG is set
- Have adrs config name a config file that fails to load

### Features

- Accept .adrs.toml as a hidden fallback for adrs.toml
- **mcp:** Add a --read-only serve mode that registers only the read tools

### Testing

- Make the whitespace and centering tests catch what they claim


## [0.11.0] - 2026-08-05

### Bug Fixes

- Init respects configured adr_dir and preserves existing config (closes #358)
- Check frontmatter links[].target in doctor's lint path (closes #355)
- Correct renumber's handling of references when the number is duplicated
- Warn on unrecognized keys in adrs.toml (closes #363)
- Transliterate non-ASCII titles before slugging (closes #367)

### Features

- Add doctor rule for asymmetric ADR links (closes #357)
- Add adrs renumber command to repair duplicate ADR numbers (closes #356)
- Add path-scoped doctor ignore rules (closes #365)


## [0.10.1] - 2026-07-22

### Bug Fixes

- Map MADR H3 Consequences under Decision Outcome to consequences on read (closes #338)
- Reject POSIX-style absolute adr_dir on all platforms in init_repository

### Features

- Add MCP init_repository tool and start server at unconfigured paths (closes #349)
- Add --deciders/--consulted/--informed flags to adrs new (closes #85)


## [0.10.0] - 2026-07-16

### Bug Fixes

- Preserve MADR 4.0.0 content when updating ADR body sections
- Patch only changed body sections on MADR 4.0.0 update
- Route Nygard consequences patches to ## Consequences H2
- Preserve markdown on body-only Repository::update
- Tighten consequences routing and reject empty update_content
- Document update_content requiring a body field

### Features

- Update init ADR #0001 seed with markdown links and trailing newline

### Miscellaneous

- Migrate homebrew distribution to homebrew-core

### Testing

- Expand BodySectionPatch preservation coverage for issue #310
- Pin write-path classes for people YAML, fences, and newlines
- Use descriptive comments for write-path pins


## [0.9.0] - 2026-07-10

### Bug Fixes

- Reject empty or whitespace-only status values (closes #305)
- Surface --ng as a no-op for adrs doctor (closes #306)
- Resolve relative CLI paths against the -C working directory

### Documentation

- Fix drift found by v0.9.0 release readiness audit
- Add bare-minimal to MCP create_adr variant error message

### Features

- Configurable doctor rules and warnings-as-errors via adrs.toml

### Testing

- Assert against original status instead of hardcoded Proposed


## [0.8.0] - 2026-06-15

### Features

- Allow configuring default status
- Make --no-edit default configurable in adrs.toml (closes #298)
- Configurable default TOC prefix via [generate].toc_prefix in adrs.toml (closes #299)
- Add export.base_url config for adrs export json (closes #300)


## [0.7.6] - 2026-06-08

### Features

- Add styled help with ENVIRONMENT VARIABLES and CONFIGURATION sections (closes #290)

### Polish

- Align CLI help layout with jpx/roba + version footer + higher-contrast color


## [0.7.5] - 2026-06-08

### Features

- Add --template flag to adrs new for custom template files (closes #122)

### Miscellaneous

- Complete crate metadata (docs, homepage, keywords, categories)
- Declare per-crate MSRV with a CI guard


## [0.7.4] - 2026-06-06

### Bug Fixes

- --ng flag now overrides template mode for existing repos
- Reject invalid status/link_type in MCP tools, add missing error path tests (closes #229, closes #240)

### Documentation

- Fix high-priority documentation inaccuracies

### Features

- Migrate MCP server from rmcp to tower-mcp
- Upgrade tower-mcp from 0.1 to 0.9
- Add format/variant/MADR fields and tags to MCP create_adr (closes #230, closes #234)
- Add since/until/decider to list_adrs, status/case_sensitive/snippets to search_adrs, run_doctor and export_adrs tools (closes #231, closes #232, closes #233)

### Testing

- Add tests for string-or-vec parsing and doctor parse error reporting
- Add MCP server tests using in-process ChannelTransport client
- Add missing tests for template, export, cli, search, lint, config (closes #235, closes #236, closes #237, closes #238, closes #239, closes #241)


## [0.7.3] - 2026-03-04

### Bug Fixes

- Open actual ADR file in editor instead of temp file


## [0.7.2] - 2026-02-26

### Documentation

- Fix documentation link and update README
- Audit and fix book documentation


## [0.7.1] - 2026-02-24

### Bug Fixes

- Preserve file content when updating ADR metadata ([#187](https://github.com/joshrotenberg/adrs/pull/187))


## [0.7.0] - 2026-02-20

### Bug Fixes

- Generate functional supersedes/superseded-by markdown links
- Honor config mode=ng for tags in `new` command ([#181](https://github.com/joshrotenberg/adrs/pull/181))

### Styling

- Run cargo fmt
- Run cargo fmt


## [0.6.2] - 2026-02-11

### Bug Fixes

- Honor adrs.toml template fields and accept "nextgen" mode
- Wire custom template config, validate empty adr_dir, add tests
- Resolve security audit failures and update dependencies

### Testing

- Add scenario test for config-driven template selection


## [0.6.1] - 2026-01-27

### Bug Fixes

- MADR format ADRs not parsed correctly
- Persist tags in ADR YAML frontmatter

### Features

- Enable MCP server by default

### Testing

- Add comprehensive smoke tests for CLI


## [0.6.0] - 2026-01-26

### Bug Fixes

- Init detects existing ADRs and skips initial ADR creation
- Expose MCP tools via ServerHandler list_tools/call_tool

### Documentation

- Improve CLI help discoverability with examples
- Add missing documentation for v0.6.0 features

### Features

- Add source_uri field to JSON-ADR spec for federation
- Add filtering options to list command
- Add search command for full-text search
- Add template management commands
- Add tags support for ADR categorization
- Add --no-edit flag for non-interactive ADR creation
- Simplify link command with auto-derived reverse links
- Add shell completions command
- Add MCP server for AI agent integration
- Add MCP write operations (create, status, link)
- Add HTTP transport for MCP server
- Add MCP tools for content updates and repository info
- **mcp:** Add validate_adr tool
- Add cheatsheet command for quick reference
- **mcp:** Add get_adr_sections, compare_adrs, bulk_update_status, suggest_tags tools

### Testing

- Add integration tests for new CLI commands


## [0.5.1] - 2026-01-22

### Documentation

- Refresh README for v0.5.0

### Features

- Add status command to change ADR status

### Testing

- Add integration tests for status command


## [0.5.0] - 2026-01-22

### Bug Fixes

- Add version to adrs-core dependency for cargo publish
- Use workspace dependency for adrs-core

### Documentation

- Rewrite book and improve CLI help for v2

### Features

- V2 rewrite with library-first architecture
- Add MADR 4.0.0 support
- Add template variants (full, minimal, bare)
- Add doctor command for repository health checks
- Add config discovery with directory tree search

### Testing

- Add CLI integration tests
- Add scenario tests for end-to-end workflows

