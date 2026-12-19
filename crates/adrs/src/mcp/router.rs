//! Tool registration and server instructions.

use super::params::{
    BulkUpdateStatusParams, CompareAdrsParams, CreateAdrParams, ExportAdrsParams, GetAdrParams,
    GetAdrSectionsParams, GetRelatedParams, InitRepositoryParams, LinkAdrsParams, ListAdrsParams,
    ListTemplatesParams, NoParams, RunDoctorParams, SearchAdrsParams, SuggestTagsParams,
    UpdateContentParams, UpdateStatusParams, UpdateTagsParams, ValidateAdrParams,
};
use super::responses::{
    AdrDetail, AdrList, AdrSections, BulkUpdateResult, CompareResult, ContentResponse,
    CreateResponse, DoctorResult, InitResult, LinkResponse, ListTemplatesResponse, RelatedResponse,
    RepoInfo, SearchResults, StatusResponse, SuggestTagsResult, TagsResponse, ValidationResult,
};
use super::state::AdrState;
use std::path::PathBuf;
use std::sync::Arc;
use tower_mcp::{CallToolResult, McpRouter, ToolAnnotations, ToolBuilder};

/// Workflow guidance returned in the initialize result.
///
/// Clients already list every tool with its description, so this says how
/// the tools fit together rather than repeating them (#440).
const INSTRUCTIONS: &str = "\
adrs manages Architecture Decision Records (ADRs): short, numbered documents in the repository that each record one significant decision, its context and its consequences.

Workflow:
1. Call get_repository_info first. If it reports no repository, ask the user before calling init_repository; do not initialize one on your own.
2. Before proposing or making an architectural change, look for an existing decision: search_adrs with two or three keywords, or list_adrs with status 'accepted', then read matches with get_adr. Follow superseded-by links to the current decision.
3. If a change contradicts an accepted ADR, tell the user which ADR rather than working around it.
4. Record a decision only after agreeing it with the user. create_adr follows the repository's configured format and default status; leave acceptance to a human unless the user says otherwise.
5. Accepted ADRs are not rewritten. To change a decision, create a new ADR with supersedes set to the old number. Use update_content only for typos and missing facts.
6. Use link_adrs for amends and relates-to relationships; the reverse link is written for you.
7. Tags (update_tags, suggest_tags) need NextGen mode. run_doctor checks the whole repository; validate_adr checks one ADR.

Resources: adr://index lists every ADR, and adr://{number} is one ADR's markdown file. Prompts: record_decision and check_against_adrs walk through steps 2 to 6.
";

/// Appended to [`INSTRUCTIONS`] when the server runs with `--read-only`.
const READ_ONLY_NOTE: &str = "This server is read-only: the write tools are not registered. Suggest the change to the user, or the adrs CLI command for it, instead.";

/// Behaviour hints for a write tool, published as MCP tool annotations.
struct WriteHints {
    /// May overwrite or remove existing content (status, sections, tags).
    destructive: bool,
    /// Repeating the call with the same arguments changes nothing further.
    idempotent: bool,
}

/// MCP annotations for a tool: read-only when `hints` is `None`.
///
/// Every tool works only on the local repository, so none is open-world.
fn tool_annotations(title: &str, hints: Option<WriteHints>) -> ToolAnnotations {
    let (read_only, destructive, idempotent) = match hints {
        None => (true, false, true),
        Some(h) => (false, h.destructive, h.idempotent),
    };
    ToolAnnotations {
        title: Some(title.to_string()),
        read_only_hint: Some(read_only),
        destructive_hint: Some(destructive),
        idempotent_hint: Some(idempotent),
        open_world_hint: Some(false),
    }
}

/// A successful tool result: the compact JSON as text, and the same value as
/// `structuredContent` so clients can read it without parsing the text. The
/// tool's `outputSchema`, where it has one, describes that value (#440).
fn tool_result(json: String) -> CallToolResult {
    let structured = serde_json::from_str::<serde_json::Value>(&json)
        .ok()
        .filter(serde_json::Value::is_object);
    let mut result = CallToolResult::text(json);
    result.structured_content = structured;
    result
}

// Macro to reduce boilerplate for tool registration.
macro_rules! adr_tool {
    // Read-only tool with params.
    (ro, $read_only:expr, $state:expr, $name:expr, $title:expr, $desc:expr, $param:ty, $method:ident $(, out = $out:ty)?) => {{
        let _ = $read_only;
        Some(
            ToolBuilder::new($name)
                .title($title)
                .description($desc)
                .annotations(tool_annotations($title, None))
                $(.output_schema_for::<$out>())?
                .handler({
                    let state = $state.clone();
                    move |params: $param| {
                        let state = state.clone();
                        async move {
                            match state.$method(params) {
                                Ok(json) => Ok(tool_result(json)),
                                Err(e) => Ok(CallToolResult::error(format!("Error: {e}"))),
                            }
                        }
                    }
                })
                .build(),
        )
    }};
    // Write tool with params.
    (rw, $read_only:expr, $state:expr, $name:expr, $title:expr, $hints:expr, $desc:expr, $param:ty, $method:ident $(, out = $out:ty)?) => {{
        if $read_only {
            None
        } else {
            Some(
                ToolBuilder::new($name)
                    .title($title)
                    .description($desc)
                    .annotations(tool_annotations($title, Some($hints)))
                    $(.output_schema_for::<$out>())?
                    .handler({
                        let state = $state.clone();
                        move |params: $param| {
                            let state = state.clone();
                            async move {
                                match state.$method(params) {
                                    Ok(json) => Ok(tool_result(json)),
                                    Err(e) => Ok(CallToolResult::error(format!("Error: {e}"))),
                                }
                            }
                        }
                    })
                    .build(),
            )
        }
    }};
    // Read-only tool without params.
    (ro, $read_only:expr, $state:expr, $name:expr, $title:expr, $desc:expr, $method:ident $(, out = $out:ty)?) => {{
        let _ = $read_only;
        Some(
            ToolBuilder::new($name)
                .title($title)
                .description($desc)
                .annotations(tool_annotations($title, None))
                $(.output_schema_for::<$out>())?
                .handler({
                    let state = $state.clone();
                    move |_: NoParams| {
                        let state = state.clone();
                        async move {
                            match state.$method() {
                                Ok(json) => Ok(tool_result(json)),
                                Err(e) => Ok(CallToolResult::error(format!("Error: {e}"))),
                            }
                        }
                    }
                })
                .build(),
        )
    }};
}

/// Build the MCP router with all ADR tools registered.
///
/// Only the tests construct a router directly; the servers go through
/// [`build_router_with_access`] so they can honor `--read-only`.
#[cfg(test)]
pub(super) fn build_router(root: PathBuf) -> McpRouter {
    build_router_with_access(root, false)
}

/// Build the MCP router, omitting every write tool when `read_only` is set.
///
/// The `ro`/`rw` token that builds each tool is also what decides whether it
/// is registered, so the classification cannot drift from a second list: a
/// write tool simply yields `None` here and never reaches the router. An
/// omitted tool does not exist for the session, so calling it returns the
/// usual "method not found" rather than a refusal from a registered tool.
pub(super) fn build_router_with_access(root: PathBuf, read_only: bool) -> McpRouter {
    let state = Arc::new(AdrState::new(root, read_only));

    // Read-only tools
    let list_adrs = adr_tool!(
        ro,
        read_only,
        state,
        "list_adrs",
        "List ADRs",
        "List all Architecture Decision Records. Returns summary information for each ADR including number, title, status, and date. Optionally filter by status or tag.",
        ListAdrsParams,
        list_adrs_impl,
        out = AdrList
    );

    let get_adr = adr_tool!(
        ro,
        read_only,
        state,
        "get_adr",
        "Get ADR",
        "Get the full content of an Architecture Decision Record by its number. Returns the complete ADR including title, status, content, and links.",
        GetAdrParams,
        get_adr_impl,
        out = AdrDetail
    );

    let search_adrs = adr_tool!(
        ro,
        read_only,
        state,
        "search_adrs",
        "Search ADRs",
        "Search Architecture Decision Records for matching text. Searches both titles and content by default. Use title_only=true to search only titles.",
        SearchAdrsParams,
        search_adrs_impl,
        out = SearchResults
    );

    let get_repository_info = adr_tool!(
        ro,
        read_only,
        state,
        "get_repository_info",
        "Get repository info",
        "Get information about the ADR repository: mode (compatible/nextgen), ADR count, ADR directory, and ADR counts by status. Fails with an error if there is no ADR repository.",
        get_repository_info_impl,
        out = RepoInfo
    );

    let get_related_adrs = adr_tool!(
        ro,
        read_only,
        state,
        "get_related_adrs",
        "Get related ADRs",
        "Get all ADRs that are linked to or from a specific ADR. Returns both incoming and outgoing links with their types. A relationship recorded on both ADRs (such as supersedes / superseded-by) is listed once, as this ADR's outgoing link.",
        GetRelatedParams,
        get_related_adrs_impl,
        out = RelatedResponse
    );

    let validate_adr = adr_tool!(
        ro,
        read_only,
        state,
        "validate_adr",
        "Validate ADR",
        "Validate a single ADR's structure and content. Checks for required sections (Context, Decision, Consequences), validates status, and reports any issues. Returns validation results with severity levels (error/warning).",
        ValidateAdrParams,
        validate_adr_impl,
        out = ValidationResult
    );

    let get_adr_sections = adr_tool!(
        ro,
        read_only,
        state,
        "get_adr_sections",
        "Get ADR sections",
        "Get an ADR with its content parsed into separate sections (context, decision, consequences). Returns structured data instead of raw markdown, making it easier to analyze specific sections independently.",
        GetAdrSectionsParams,
        get_adr_sections_impl,
        out = AdrSections
    );

    let compare_adrs = adr_tool!(
        ro,
        read_only,
        state,
        "compare_adrs",
        "Compare ADRs",
        "Compare two ADRs and show the differences between them. Useful for understanding how decisions evolved, especially when one ADR supersedes another. Returns structural comparison of title, status, and content sections.",
        CompareAdrsParams,
        compare_adrs_impl,
        out = CompareResult
    );

    let list_templates = adr_tool!(
        ro,
        read_only,
        state,
        "list_templates",
        "List templates",
        "List the built-in ADR templates (formats and variants) and the repository's configured template settings. Pass format, and optionally variant, to include that template's text, to see which sections create_adr will produce. Works without a repository.",
        ListTemplatesParams,
        list_templates_impl,
        out = ListTemplatesResponse
    );

    let suggest_tags = adr_tool!(
        ro,
        read_only,
        state,
        "suggest_tags",
        "Suggest tags",
        "Suggest tags for an ADR with a keyword heuristic: matches words in its text against common architectural categories. Returns each suggestion with a confidence score and a reason. Treat the result as a starting point and check it against the ADR; applying tags with update_tags needs NextGen mode.",
        SuggestTagsParams,
        suggest_tags_impl,
        out = SuggestTagsResult
    );

    let run_doctor = adr_tool!(
        ro,
        read_only,
        state,
        "run_doctor",
        "Run repository health checks",
        "Run health checks on the ADR repository. Returns broken links, parse errors, duplicate numbers, and other issues, plus config warnings (the same non-fatal diagnostics CLI doctor prints on stderr, such as both adrs.toml and .adrs.toml being present). Use severity to list only errors (or errors and warnings), and offset/limit to page through a long list; the counts always cover every issue. Read-only; does not modify any files.",
        RunDoctorParams,
        run_doctor_impl,
        out = DoctorResult
    );

    let export_adrs = adr_tool!(
        ro,
        read_only,
        state,
        "export_adrs",
        "Export ADRs as JSON-ADR",
        "Export ADRs to JSON-ADR format (machine-readable interchange format). Optionally filter to specific ADR numbers and/or export metadata only without content sections.",
        ExportAdrsParams,
        export_adrs_impl
    );

    // Write tools
    let init_repository = adr_tool!(
        rw,
        read_only,
        state,
        "init_repository",
        "Initialize ADR repository",
        WriteHints {
            destructive: false,
            idempotent: true
        },
        "Initialize an ADR repository at the directory the server is bound to (its current working directory or -C path). Use this when repository tools report the repository is not initialized and the user has agreed to start recording decisions here; do not initialize a repository on your own. Set nextgen=true for NextGen mode (adrs.toml, YAML frontmatter); omit or false for compatible mode (.adr-dir). Optionally set adr_dir (relative to the root, default doc/adr). Operates only on the bound root, does not create parent directories, and is idempotent like CLI `adrs init`: an existing matching config (adrs.toml, .adrs.toml, or .adr-dir) is left in place. On an already initialized repository, a different adr_dir is refused and a different mode is ignored with a warning. Returns the mode, config path, ADR directory, initial ADR path, and warnings.",
        InitRepositoryParams,
        init_repository_impl,
        out = InitResult
    );

    let create_adr = adr_tool!(
        rw,
        read_only,
        state,
        "create_adr",
        "Create ADR",
        WriteHints {
            destructive: false,
            idempotent: false
        },
        "Create a new Architecture Decision Record. The ADR will use the repository's configured default status (proposed if not configured) and requires human review before acceptance. Returns the created ADR details including its number and file path. With format 'madr', decision_drivers, considered_options (with pros and cons), confirmation and more_information fill the MADR sections, so the ADR can be created with no template placeholder text left.",
        CreateAdrParams,
        create_adr_impl,
        out = CreateResponse
    );

    let update_status = adr_tool!(
        rw,
        read_only,
        state,
        "update_status",
        "Update ADR status",
        WriteHints {
            destructive: true,
            idempotent: true
        },
        "Update the status of an existing ADR. Valid statuses: proposed, accepted, deprecated, superseded, rejected. For 'superseded', provide the superseded_by number; both ADRs are linked. superseded_by is refused with any other status. Moving an ADR out of 'superseded' removes its superseded-by link. Note: Status changes should be reviewed by humans.",
        UpdateStatusParams,
        update_status_impl,
        out = StatusResponse
    );

    let link_adrs = adr_tool!(
        rw,
        read_only,
        state,
        "link_adrs",
        "Link ADRs",
        WriteHints {
            destructive: false,
            idempotent: true
        },
        "Create a bidirectional link between two ADRs. Link types: supersedes, superseded-by, amends, amended-by, relates-to. The reverse link is automatically created on the target ADR. Repeating a link that already exists changes nothing; an ADR cannot be linked to itself.",
        LinkAdrsParams,
        link_adrs_impl,
        out = LinkResponse
    );

    let update_content = adr_tool!(
        rw,
        read_only,
        state,
        "update_content",
        "Update ADR content",
        WriteHints {
            destructive: true,
            idempotent: true
        },
        "Update the title or the content sections of an existing ADR: title, context, decision and consequences, and for MADR ADRs decision_drivers, considered_options, confirmation and more_information. At least one must be provided; omitted sections are preserved. Changes should be reviewed by humans. Use it to fix typos or add missing facts; to change the decision of an accepted ADR, create a new ADR that supersedes it instead. A new title renames the file when its slug changes and updates links to it in other ADRs. Returns warnings when decision or title is changed on an ADR that is no longer proposed.",
        UpdateContentParams,
        update_content_impl,
        out = ContentResponse
    );

    let update_tags = adr_tool!(
        rw,
        read_only,
        state,
        "update_tags",
        "Update ADR tags",
        WriteHints {
            destructive: true,
            idempotent: true
        },
        "Add or replace tags on an ADR. Requires NextGen mode (YAML frontmatter). Use replace=true to replace all tags, or false/omit to append. Tags that differ only by case are merged, keeping the first spelling.",
        UpdateTagsParams,
        update_tags_impl,
        out = TagsResponse
    );

    let bulk_update_status = adr_tool!(
        rw,
        read_only,
        state,
        "bulk_update_status",
        "Update status of several ADRs",
        WriteHints {
            destructive: true,
            idempotent: true
        },
        "Update the status of multiple ADRs in a single operation. Useful for batch accepting related ADRs or deprecating multiple outdated decisions. Returns detailed results for each ADR including any failures.",
        BulkUpdateStatusParams,
        bulk_update_status_impl,
        out = BulkUpdateResult
    );

    let mut router = McpRouter::new()
        .server_info("adrs", env!("CARGO_PKG_VERSION"))
        .instructions(if read_only {
            format!("{INSTRUCTIONS}\n{READ_ONLY_NOTE}")
        } else {
            INSTRUCTIONS.to_string()
        });

    for tool in [
        // Read tools
        list_adrs,
        get_adr,
        search_adrs,
        get_repository_info,
        get_related_adrs,
        validate_adr,
        get_adr_sections,
        compare_adrs,
        suggest_tags,
        run_doctor,
        export_adrs,
        list_templates,
        // Write tools, absent in read-only mode
        init_repository,
        create_adr,
        update_status,
        link_adrs,
        update_content,
        update_tags,
        bulk_update_status,
    ]
    .into_iter()
    .flatten()
    {
        router = router.tool(tool);
    }

    let router = super::resources::register(router, state);
    super::prompts::register(router, read_only)
}
