//! The `create_adr` tool.

use crate::mcp::checks::{check_title, parse_tool_status};
use crate::mcp::params::{CreateAdrParams, MadrSectionArgs};
use crate::mcp::state::error_text;
use crate::mcp::state::{AdrState, get_unique};
use crate::mcp::text::placeholder_sections;
use adrs_core::{AdrStatus, LinkKind, NewAdr, Template, TemplateFormat, TemplateVariant};
use anyhow::Result;
use serde::Serialize;

impl AdrState {
    pub(crate) fn create_adr_impl(&self, params: CreateAdrParams) -> Result<String, String> {
        check_title(&params.title)?;
        let mut sections = adrs_core::BodySectionPatch::default();
        sections.context = params.context.clone();
        sections.decision = params.decision.clone();
        sections.consequences = params.consequences.clone();
        let madr = MadrSectionArgs {
            decision_drivers: params.decision_drivers,
            considered_options: params.considered_options,
            confirmation: params.confirmation,
            more_information: params.more_information,
        };
        madr.apply(&mut sections)?;
        sections.validate()?;

        // A new ADR cannot start out superseded: supersedes marks the old one.
        let status = params
            .status
            .as_deref()
            .map(|s| match parse_tool_status(s)? {
                AdrStatus::Superseded => Err(
                    "A new ADR cannot start as superseded. Create it with the status it has, \
                     and set supersedes on the ADR that replaces it."
                        .to_string(),
                ),
                status => Ok(status),
            })
            .transpose()?;
        let link = params
            .link
            .as_ref()
            .map(|l| match l.link_type.parse::<LinkKind>() {
                Ok(kind @ (LinkKind::Amends | LinkKind::AmendedBy | LinkKind::RelatesTo)) => {
                    Ok((l.target, kind))
                }
                _ => Err(format!(
                    "Invalid link_type '{}'. Valid values: amends, amended-by, relates-to. \
                     Use supersedes to replace a decision.",
                    l.link_type
                )),
            })
            .transpose()?;

        let repo = self.open_repo()?;
        if let Some(supersedes) = params.supersedes {
            get_unique(&repo, supersedes)?;
        }
        if let Some((target, _)) = &link {
            get_unique(&repo, *target)?;
        }
        let templates = &repo.config().templates;

        // Resolve format/variant from tool parameters, then config, then defaults.
        let template_format = match params.format.as_ref().or(templates.format.as_ref()) {
            Some(f) => f.parse::<TemplateFormat>().map_err(|_| {
                format!(
                    "Invalid format '{}'{}. Use 'nygard' or 'madr'.",
                    f,
                    if params.format.is_none() {
                        " in config"
                    } else {
                        ""
                    }
                )
            })?,
            None => TemplateFormat::default(),
        };

        let template_variant = match params.variant.as_ref().or(templates.variant.as_ref()) {
            Some(v) => v.parse::<TemplateVariant>().map_err(|_| {
                format!(
                    "Invalid variant '{}'{}. Use 'full', 'minimal', 'bare', or 'bare-minimal'.",
                    v,
                    if params.variant.is_none() {
                        " in config"
                    } else {
                        ""
                    }
                )
            })?,
            None => TemplateVariant::default(),
        };

        if !madr.is_empty() {
            let custom = params.template.is_some()
                || (params.format.is_none()
                    && params.variant.is_none()
                    && repo.config().templates.custom.is_some());
            if custom || template_format != TemplateFormat::Madr {
                return Err(
                    "decision_drivers, considered_options, confirmation and more_information \
                     apply only to the built-in MADR template; set format: \"madr\" (and no \
                     custom template)."
                        .to_string(),
                );
            }
            if madr.needs_full_variant()
                && matches!(
                    template_variant,
                    TemplateVariant::Minimal | TemplateVariant::BareMinimal
                )
            {
                return Err(format!(
                    "The '{template_variant}' MADR variant has only Context, Considered \
                     Options, Decision Outcome and Consequences. Use variant 'full' or \
                     'bare' for decision_drivers, confirmation, more_information, or option \
                     descriptions, pros and cons."
                ));
            }
        }

        let mut repo = repo
            .with_template_format(template_format)
            .with_template_variant(template_variant);

        // Match CLI precedence: explicit template, then config custom unless
        // format/variant was explicitly selected, then the built-in template.
        let custom_path = params.template.as_ref().or_else(|| {
            if params.format.is_none() && params.variant.is_none() {
                repo.config().templates.custom.as_ref()
            } else {
                None
            }
        });
        let mut custom_template_source: Option<Template> = None;
        if let Some(custom_path) = custom_path {
            let mut full_path = repo.root().join(custom_path);
            if params.template.is_some() {
                full_path = full_path.canonicalize().map_err(|e| {
                    format!(
                        "Failed to resolve custom template {}: {}",
                        full_path.display(),
                        e
                    )
                })?;
                let root = repo.root().canonicalize().map_err(error_text)?;
                if !full_path.starts_with(&root) {
                    return Err("Custom template must be within the repository root".to_string());
                }
            }
            let template = Template::from_file(&full_path).map_err(|e| {
                format!(
                    "Failed to load custom template from {}: {}",
                    full_path.display(),
                    error_text(&e)
                )
            })?;
            custom_template_source = Some(template.clone());
            repo = repo.with_custom_template(template);
        }

        let mut warnings: Vec<String> = Vec::new();

        // Creation itself, and its checks, live in adrs-core so the CLI and
        // this tool cannot drift (#442). Tags or people in compatible mode
        // are refused there before anything is written.
        let mut new_adr = NewAdr::new(params.title.clone())
            .tags(params.tags.unwrap_or_default())
            .decision_makers(params.decision_makers.unwrap_or_default())
            .consulted(params.consulted.unwrap_or_default())
            .informed(params.informed.unwrap_or_default())
            .sections(sections);
        if let Some(number) = params.supersedes {
            new_adr = new_adr.supersedes(number);
        }
        if let Some(status) = status {
            new_adr = new_adr.status(status);
        }
        if let Some((target, kind)) = link {
            let reverse = kind.reverse();
            new_adr = new_adr.link(target, kind, reverse);
        }
        let content_updated = !new_adr.sections.is_empty()
            || !new_adr.tags.is_empty()
            || !new_adr.decision_makers.is_empty()
            || !new_adr.consulted.is_empty()
            || !new_adr.informed.is_empty();
        let (adr, final_path) = repo.create_new(&new_adr).map_err(error_text)?;

        // Check the written file: supplied text the template had no slot for
        // is lost, and template placeholders left in it need filling in.
        if let Ok(written) = std::fs::read_to_string(&final_path) {
            // A custom template may have no slot for a field. Render it once
            // with a marker in place of each supplied field (others stay as
            // given, so conditionals behave as in the real render): a marker
            // missing from the output means that field's text was dropped.
            // Markers are letters only, so filters such as `upper` keep them
            // recognizable.
            if let Some(template) = &custom_template_source {
                let fields = [
                    ("context", adr.context.clone(), "adrsmarkercontext"),
                    ("decision", adr.decision.clone(), "adrsmarkerdecision"),
                    (
                        "consequences",
                        adr.consequences.clone(),
                        "adrsmarkerconsequences",
                    ),
                ];
                let mut probe = adr.clone();
                for (field, value, marker) in &fields {
                    if value.trim().is_empty() {
                        continue;
                    }
                    let slot = match *field {
                        "context" => &mut probe.context,
                        "decision" => &mut probe.decision,
                        _ => &mut probe.consequences,
                    };
                    *slot = (*marker).to_string();
                }
                if let Ok(rendered) =
                    template.render(&probe, repo.config(), &std::collections::HashMap::new())
                {
                    let rendered = rendered.to_lowercase();
                    for (field, value, marker) in &fields {
                        if !value.trim().is_empty() && !rendered.contains(marker) {
                            warnings.push(format!(
                                "'{field}' was not written: the template has no place for it."
                            ));
                        }
                    }
                }
            }
            let madr_text = madr.supplied_text();
            let supplied = [
                adr.title.as_str(),
                adr.context.as_str(),
                adr.decision.as_str(),
                adr.consequences.as_str(),
                madr_text.as_str(),
            ];
            let placeholders = placeholder_sections(&written, &supplied);
            if !placeholders.is_empty() {
                warnings.push(format!(
                    "These sections still hold template placeholder text: {}. \
                     Fill them in with update_content (decision_drivers, \
                     considered_options, confirmation and more_information cover the \
                     MADR sections) or by editing the file.",
                    placeholders.join(", ")
                ));
            }
        }

        #[derive(Serialize)]
        struct CreateResponse {
            message: String,
            number: u32,
            title: String,
            status: String,
            path: String,
            content_populated: bool,
            warnings: Vec<String>,
        }

        let response = CreateResponse {
            message: "ADR created successfully. Please review and edit as needed.".to_string(),
            number: adr.number,
            title: adr.title,
            status: adr.status.to_string(),
            path: final_path.display().to_string(),
            content_populated: content_updated,
            warnings,
        };

        serde_json::to_string_pretty(&response).map_err(error_text)
    }
}
