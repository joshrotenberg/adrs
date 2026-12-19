//! Write tools that change existing ADRs.

use crate::mcp::checks::{check_superseded_by, check_title, parse_tool_status};
use crate::mcp::params::{
    BulkUpdateStatusParams, LinkAdrsParams, MadrSectionArgs, UpdateContentParams,
    UpdateStatusParams, UpdateTagsParams,
};
use crate::mcp::responses::{BulkUpdateResult, FailedAdr, UpdatedAdr};
use crate::mcp::state::{
    AdrState, check_status_targets, decision_is_settled, get_unique, number_is_shared,
};
use crate::mcp::state::{error_text, relative_path};
use adrs_core::LinkKind;
use anyhow::Result;
use serde::Serialize;

impl AdrState {
    pub(crate) fn update_status_impl(&self, params: UpdateStatusParams) -> Result<String, String> {
        let repo = self.open_repo()?;

        let status = parse_tool_status(&params.status)?;
        check_superseded_by(&status, params.superseded_by)?;
        let adr = get_unique(&repo, params.number)?;
        if let Some(by) = params.superseded_by {
            get_unique(&repo, by)?;
        }
        check_status_targets(&repo, &adr, &status)?;

        let path = repo
            .set_status(params.number, status.clone(), params.superseded_by)
            .map_err(error_text)?;

        #[derive(Serialize)]
        struct StatusResponse {
            message: String,
            number: u32,
            new_status: String,
            path: String,
        }

        let response = StatusResponse {
            message: format!("Status updated to '{}'. Please verify the change.", status),
            number: params.number,
            new_status: status.as_str().to_string(),
            path: relative_path(repo.root(), &path),
        };

        serde_json::to_string(&response).map_err(error_text)
    }

    pub(crate) fn link_adrs_impl(&self, params: LinkAdrsParams) -> Result<String, String> {
        let repo = self.open_repo()?;

        let source_kind: LinkKind = params.link_type.parse().unwrap(); // Infallible
        if matches!(source_kind, LinkKind::Custom(_)) {
            return Err(format!(
                "Invalid link_type '{}'. Valid values: supersedes, superseded-by, amends, amended-by, relates-to",
                params.link_type
            ));
        }
        let target_kind = source_kind.reverse();
        get_unique(&repo, params.source)?;
        get_unique(&repo, params.target)?;

        repo.link(
            params.source,
            params.target,
            source_kind.clone(),
            target_kind.clone(),
        )
        .map_err(error_text)?;

        #[derive(Serialize)]
        struct LinkResponse {
            message: String,
            source: u32,
            target: u32,
            source_link_type: String,
            target_link_type: String,
        }

        let response = LinkResponse {
            message: format!(
                "ADRs {} and {} linked successfully.",
                params.source, params.target
            ),
            source: params.source,
            target: params.target,
            source_link_type: source_kind.as_str().to_string(),
            target_link_type: target_kind.as_str().to_string(),
        };

        serde_json::to_string(&response).map_err(error_text)
    }

    pub(crate) fn update_content_impl(
        &self,
        params: UpdateContentParams,
    ) -> Result<String, String> {
        if let Some(title) = &params.title {
            check_title(title)?;
        }
        let repo = self.open_repo()?;
        let mut adr = get_unique(&repo, params.number)?;

        let mut body = adrs_core::BodySectionPatch::default();
        if let Some(context) = params.context {
            adr.context = context.clone();
            body.context = Some(context);
        }
        if let Some(decision) = params.decision {
            adr.decision = decision.clone();
            body.decision = Some(decision);
        }
        if let Some(consequences) = params.consequences {
            adr.consequences = consequences.clone();
            body.consequences = Some(consequences);
        }
        MadrSectionArgs {
            decision_drivers: params.decision_drivers,
            considered_options: params.considered_options,
            confirmation: params.confirmation,
            more_information: params.more_information,
        }
        .apply(&mut body)?;

        if body.is_empty() && params.title.is_none() {
            return Err(
                "At least one of title, context, decision, consequences, decision_drivers, \
                 considered_options, confirmation or more_information must be provided"
                    .to_string(),
            );
        }
        // Check the body before the title is changed, so a refused body
        // leaves the ADR untouched.
        body.validate()?;

        let mut warnings = Vec::new();
        if body.decision.is_some() && decision_is_settled(&adr.status) {
            warnings.push(format!(
                "ADR {} is {}, and its Decision section was changed. If this was more than a \
                 typo fix or a missing fact, restore the previous text and record the new \
                 decision as a new ADR with supersedes: {}.",
                adr.number,
                adr.status.to_string().to_lowercase(),
                adr.number
            ));
        }

        let mut retitled = None;
        if let Some(title) = &params.title
            && title.trim() != adr.title
        {
            if decision_is_settled(&adr.status) {
                warnings.push(format!(
                    "ADR {} is {}, and its title was changed. Make sure the new title still \
                     describes the decision that was made.",
                    adr.number,
                    adr.status.to_string().to_lowercase()
                ));
            }
            let result = repo.retitle(adr.number, title).map_err(error_text)?;
            if !result.prose_warnings.is_empty() {
                let paths: Vec<String> = result
                    .prose_warnings
                    .iter()
                    .map(|p| relative_path(repo.root(), p))
                    .collect();
                warnings.push(format!(
                    "These files outside the ADR directory still mention the old file name: {}.",
                    paths.join(", ")
                ));
            }
            adr.path = Some(result.path.clone());
            adr.title = result.new_title.clone();
            retitled = Some(result);
        }

        let path = if body.is_empty() {
            adr.path.clone().unwrap_or_default()
        } else {
            repo.update_body(&adr, &body).map_err(|e| {
                let message = error_text(&e);
                if message.contains("heading found") {
                    format!(
                        "{message}. The MADR fields need a MADR ADR whose file still has that \
                     section; add the heading by hand to fill it here."
                    )
                } else {
                    message
                }
            })?
        };

        #[derive(Serialize)]
        struct ContentResponse {
            message: String,
            number: u32,
            path: String,
            #[serde(skip_serializing_if = "Option::is_none")]
            title: Option<String>,
            #[serde(skip_serializing_if = "Option::is_none")]
            renamed_from: Option<String>,
            #[serde(skip_serializing_if = "Vec::is_empty")]
            updated_references: Vec<String>,
            #[serde(skip_serializing_if = "Vec::is_empty")]
            warnings: Vec<String>,
        }

        let response = ContentResponse {
            message: "ADR content updated. Please review the changes.".to_string(),
            number: params.number,
            path: relative_path(repo.root(), &path),
            title: retitled.as_ref().map(|r| r.new_title.clone()),
            renamed_from: retitled
                .as_ref()
                .and_then(|r| r.renamed_file.as_ref())
                .map(|(old, _)| relative_path(repo.root(), old)),
            updated_references: retitled
                .as_ref()
                .map(|r| {
                    r.updated_references
                        .iter()
                        .map(|p| relative_path(repo.root(), p))
                        .collect()
                })
                .unwrap_or_default(),
            warnings,
        };

        serde_json::to_string(&response).map_err(error_text)
    }

    pub(crate) fn update_tags_impl(&self, params: UpdateTagsParams) -> Result<String, String> {
        let repo = self.open_repo()?;

        if !repo.config().is_next_gen() {
            return Err(
                "Tags require NextGen mode; this repository uses compatible mode.".to_string(),
            );
        }

        let mut adr = get_unique(&repo, params.number)?;

        // Tags that differ only by case are one tag; the first spelling wins.
        if params.replace.unwrap_or(false) {
            adr.set_tags(Vec::new());
        }
        for tag in &params.tags {
            if !adr.tags.iter().any(|t| t.eq_ignore_ascii_case(tag)) {
                adr.add_tag(tag.clone());
            }
        }

        let path = repo.update_metadata(&adr).map_err(error_text)?;

        #[derive(Serialize)]
        struct TagsResponse {
            message: String,
            number: u32,
            tags: Vec<String>,
            path: String,
        }

        let response = TagsResponse {
            message: "ADR tags updated.".to_string(),
            number: params.number,
            tags: adr.tags,
            path: relative_path(repo.root(), &path),
        };

        serde_json::to_string(&response).map_err(error_text)
    }

    pub(crate) fn bulk_update_status_impl(
        &self,
        params: BulkUpdateStatusParams,
    ) -> Result<String, String> {
        let repo = self.open_repo()?;
        let status = parse_tool_status(&params.status)?;
        check_superseded_by(&status, params.superseded_by)?;
        // A missing superseded_by target fails each ADR in the results; a
        // duplicated one would change an arbitrary file, so refuse it here.
        if let Some(by) = params.superseded_by
            && number_is_shared(&repo, by)?
        {
            get_unique(&repo, by)?;
        }

        let mut updated = Vec::new();
        let mut failed = Vec::new();

        for number in params.numbers {
            match get_unique(&repo, number)
                .and_then(|adr| check_status_targets(&repo, &adr, &status).map(|()| adr))
            {
                Ok(adr) => {
                    let old_status = adr.status.as_str().to_string();
                    match repo.set_status(number, status.clone(), params.superseded_by) {
                        Ok(_) => {
                            updated.push(UpdatedAdr {
                                number,
                                old_status,
                                new_status: status.as_str().to_string(),
                            });
                        }
                        Err(e) => {
                            failed.push(FailedAdr {
                                number,
                                error: e.to_string(),
                            });
                        }
                    }
                }
                Err(e) => {
                    failed.push(FailedAdr {
                        number,
                        error: e.to_string(),
                    });
                }
            }
        }

        let summary = if failed.is_empty() {
            format!(
                "Successfully updated {} ADR(s) to '{}'",
                updated.len(),
                status
            )
        } else {
            format!("Updated {} ADR(s), {} failed", updated.len(), failed.len())
        };

        let result = BulkUpdateResult {
            updated,
            failed,
            summary,
        };

        serde_json::to_string(&result).map_err(error_text)
    }
}
