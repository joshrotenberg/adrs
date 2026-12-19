//! MCP prompts: reusable starting points for the two common ADR jobs (#440).
//!
//! Clients show prompts as commands the user can pick (a slash command in
//! many of them). Each one seeds the conversation with the workflow from
//! the server instructions, so the agent starts from the right tools.

use std::collections::HashMap;
use tower_mcp::McpRouter;
use tower_mcp::prompt::{Prompt, PromptBuilder};
use tower_mcp::protocol::GetPromptResult;

/// Text for `record_decision`.
pub(super) fn record_decision_text(decision: &str) -> String {
    format!(
        "I want to record this architectural decision as an ADR:\n\n{decision}\n\n\
         1. Call get_repository_info. If there is no ADR repository, ask me before calling \
         init_repository.\n\
         2. Check that it is not already recorded: search_adrs with two or three keywords, \
         and read close matches with get_adr. If an existing ADR covers it, show me that ADR \
         instead of creating a new one. If the new decision replaces one, plan to set \
         supersedes to its number.\n\
         3. Ask me for anything you need to fill in Context, Decision and Consequences, \
         such as the forces behind it and the options we turned down. Do not invent them.\n\
         4. Show me the draft, and call create_adr only once I agree. Leave the status at \
         the repository default unless I say otherwise.\n\
         5. Add link_adrs for any ADR it amends or relates to, and tell me the new ADR's \
         number and path."
    )
}

/// Text for `check_against_adrs`.
pub(super) fn check_against_adrs_text(change: &str) -> String {
    format!(
        "Before we make this change, check it against the recorded architecture \
         decisions:\n\n{change}\n\n\
         1. Find the ADRs that bear on it: search_adrs with a few keywords, and list_adrs \
         with status 'accepted' if the search finds little. Read each match with get_adr, \
         and follow superseded-by links to the decision that is current.\n\
         2. For each relevant ADR, say whether the change follows it, contradicts it, or is \
         not covered by it, quoting the line of the Decision section you rely on.\n\
         3. If the change contradicts an accepted ADR, say so plainly and suggest either \
         changing the plan or recording a new ADR that supersedes it. Do not work around \
         the ADR silently.\n\
         4. If no ADR covers a significant part of the change, say whether it deserves one."
    )
}

fn argument(args: &HashMap<String, String>, name: &str) -> String {
    args.get(name).cloned().unwrap_or_default()
}

/// The `record_decision` prompt: draft a new ADR with the user.
fn record_decision() -> Prompt {
    PromptBuilder::new("record_decision")
        .title("Record a decision")
        .description(
            "Record an architectural decision as a new ADR: check it is not already \
             recorded, gather the context from the user, and create it once they agree.",
        )
        .required_arg("decision", "The decision to record, in a sentence or two")
        .handler(|args: HashMap<String, String>| async move {
            Ok(GetPromptResult::user_message(record_decision_text(
                &argument(&args, "decision"),
            )))
        })
        .build()
}

/// The `check_against_adrs` prompt: review a proposed change.
fn check_against_adrs() -> Prompt {
    PromptBuilder::new("check_against_adrs")
        .title("Check a change against ADRs")
        .description(
            "Check a proposed change against the recorded decisions, and say which ADRs it \
             follows or contradicts.",
        )
        .required_arg("change", "The proposed change or plan")
        .handler(|args: HashMap<String, String>| async move {
            Ok(GetPromptResult::user_message(check_against_adrs_text(
                &argument(&args, "change"),
            )))
        })
        .build()
}

/// Register the prompts on `router`. `record_decision` ends in a write, so
/// it is left out in read-only mode.
pub(super) fn register(router: McpRouter, read_only: bool) -> McpRouter {
    router
        .prompt_if(!read_only, record_decision())
        .prompt(check_against_adrs())
}
