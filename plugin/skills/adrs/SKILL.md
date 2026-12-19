---
name: adrs
description: Record and consult Architecture Decision Records (ADRs) with the adrs tool. Use when the user makes, changes, questions or reverses an architectural or otherwise hard-to-reverse technical decision (a dependency, framework, data store, protocol, API or schema shape, build, CI or deployment change, a security or licensing choice), when they mention ADRs or "why did we decide", or before proposing a change that an existing ADR may already cover.
---

# Working with ADRs

An Architecture Decision Record (ADR) is a short document that captures one
significant decision: the context that forced it, the decision itself, and its
consequences. ADRs are numbered, kept in the repository (usually `doc/adr/`),
and never rewritten after acceptance: a later decision supersedes an earlier
one.

This skill covers when to bring ADRs up, how to agree one with the user, and
how to drive the `adrs` tool.

## Tools

Prefer the `adrs` MCP server's tools. Their names end in `list_adrs`,
`search_adrs`, `get_adr`, `create_adr`, `update_status`, `link_adrs`,
`update_content`, `get_repository_info`, `init_repository` and `run_doctor`.
`list_adrs`, `search_adrs` and `run_doctor` return 50 items at a time; when
`next_offset` is not null, call again with that `offset` to see the rest.
If the MCP server is not available, use the `adrs` command line instead
(`adrs list`, `adrs search`, `adrs new --no-edit`, `adrs status`, `adrs link`,
`adrs doctor`); `adrs cheatsheet` prints a quick reference.

Do not create or renumber ADR files by hand. The tool assigns the number,
applies the repository's template and keeps links consistent on both sides.

## First, find out where the repository stands

1. Call `get_repository_info`. On an initialized repository it returns the
   mode and ADR directory. If there is no repository, the call fails with an
   error that says so.
2. If there is no repository, do not initialize it on your own. Ask the user
   whether they want to start recording decisions here. If they do, call
   `init_repository`. Use NextGen mode (`nextgen: true`) only if they want YAML
   frontmatter, tags or MADR metadata; the default is compatible with
   adr-tools.
3. If it is initialized, the repository's conventions (format, template,
   default status) come from its configuration. Follow them; do not override
   the format unless the user asks.

## Before changing architecture, read what was decided

Before you propose or make a change of the kinds listed below, search for an
existing decision: `search_adrs` with two or three different keywords, and
`list_adrs` filtered to `accepted` when the repository is small. Read the
matches with `get_adr`.

- If an accepted ADR covers the change and the change agrees with it, carry on
  and mention the ADR.
- If the change contradicts an accepted ADR, stop and tell the user which ADR
  and how. Do not work around it silently. Either the change is wrong or the
  decision needs superseding, and that is the user's call.
- A `deprecated` or `superseded` ADR is history, not a rule. Follow its
  superseded-by link to the current decision.

## When a decision deserves an ADR

Offer to record an ADR when a decision is expensive to reverse or will puzzle
someone later. Typical cases:

- adopting, replacing or removing a framework, library, language, runtime or
  external service
- choosing a data store, a schema or data-format shape, or a migration strategy
- defining a public API, protocol, file format or compatibility promise
- changing the build, release, CI or deployment approach
- security, privacy, licensing or compliance choices
- structural rules: module boundaries, layering, error-handling or testing
  strategy
- a deliberate decision *not* to do something that people will keep proposing

Do not offer one for routine work: bug fixes, refactors that keep the design,
version bumps, formatting, naming, or anything a code comment explains fully.
If you are unsure, ask in one sentence rather than writing one.

## Agree it with the user before you write it

An ADR records the user's decision, not yours. Before creating one:

1. Say in a sentence or two what decision you think was made and why it is
   worth recording, and ask whether they want an ADR for it.
2. Confirm the parts you cannot know: the real reasons, the alternatives they
   considered and rejected, and who decided. Ask; do not invent context,
   alternatives or consequences.
3. Agree the status. Use `proposed` while the decision is still open and
   `accepted` only when the user says it is decided. Never mark an ADR
   accepted on your own.

If the user says no, drop it and do not ask again for the same decision.

## Writing a good ADR

- **One decision per ADR.** Split unrelated decisions.
- **Title:** a short noun phrase or imperative naming the decision, such as
  "Use PostgreSQL for the event store". One line, no trailing period.
- **Context:** the forces at play: requirements, constraints, what hurt. Facts,
  not advocacy. Include the alternatives that were seriously considered.
- **Decision:** what was chosen, in active voice: "We will ...". State the
  scope and any conditions.
- **Consequences:** what becomes easier, what becomes harder, what must now be
  done, and what would make the team revisit this. Include the downsides.
- Keep it short; a page is plenty. Link to issues, pull requests and documents
  rather than copying them.
- Inside a section use level-3 headings (`###`) or deeper. Level-1 and level-2
  headings are section boundaries and are refused.

Create it in one call: `create_adr` with `title`, `context`, `decision` and
`consequences`. Then tell the user the number and path, and ask them to review
the text.

**MADR.** When the repository's format is MADR (or the user asks for it),
alternatives go in Considered Options, not in Context. In the same
`create_adr` call, pass `decision_drivers` (one force per entry),
`considered_options` (each with a `title` and, where you know them, `pros`,
`cons`, `neutral` and a `description`), and `confirmation` (how compliance
will be checked). Start `decision` with `Chosen option: "<title>", because`.
Add `more_information` if there is something to revisit later. Supplying these
leaves no template placeholder text; if the response still lists placeholder
sections, fill them with `update_content` or ask the user. The `minimal`
variant has only Context, Considered Options (titles), Decision Outcome and
Consequences.

## Changing a decision

Accepted ADRs are a record. Do not edit the decision of an accepted ADR to say
something different.

- **The decision changed:** create a new ADR with `supersedes` set to the old
  number. The old ADR becomes `superseded` and both are linked. Explain in the
  new ADR's context what changed since the old one.
- **The decision is being extended or clarified:** create a new ADR and link it
  with `link_adrs` (`amends`), or add a `relates-to` link.
- **The decision no longer applies and nothing replaces it:** set the status to
  `deprecated`.
- **A proposal was turned down:** set the status to `rejected`. Keep the ADR;
  a rejected proposal is worth finding later.
- **Fixing a typo or adding a missing fact** in any ADR, or reworking one that
  is still `proposed`: `update_content` is fine. When you set `decision` on an
  ADR that is no longer `proposed`, the response carries a warning; if the
  change was more than a fix, restore the text and supersede instead.

## Keeping the record healthy

- After creating or changing ADRs, run `run_doctor` and fix what it reports
  about the ADRs you touched.
- When you finish work that implemented a `proposed` ADR, ask the user whether
  to mark it `accepted`.
- Mention the relevant ADR number in commit messages and pull request
  descriptions when a change implements or depends on a decision.
