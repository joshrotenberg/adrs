//! The `create_adr` tool.

use crate::mcp::checks::check_title;
use crate::mcp::params::{CreateAdrParams, MadrSectionArgs};
use crate::mcp::state::{AdrState, get_unique};
use crate::mcp::text::placeholder_sections;
use adrs_core::{Adr, AdrLink, AdrStatus, LinkKind, Template, TemplateFormat, TemplateVariant};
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

        let repo = self.open_repo()?;
        if let Some(supersedes) = params.supersedes {
            get_unique(&repo, supersedes)?;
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
        let custom_template = custom_path.is_some();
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
                let root = repo.root().canonicalize().map_err(|e| e.to_string())?;
                if !full_path.starts_with(&root) {
                    return Err("Custom template must be within the repository root".to_string());
                }
            }
            let template = Template::from_file(&full_path).map_err(|e| {
                format!(
                    "Failed to load custom template from {}: {}",
                    full_path.display(),
                    e
                )
            })?;
            custom_template_source = Some(template.clone());
            repo = repo.with_custom_template(template);
        }

        let mut warnings: Vec<String> = Vec::new();

        // Custom templates receive a prepared ADR so localized headings never need
        // an English section patch. Validate the superseded ADR before writing.
        let mut superseded_adr = if custom_template {
            params
                .supersedes
                .map(|n| repo.get(n))
                .transpose()
                .map_err(|e| e.to_string())?
        } else {
            None
        };
        let (mut adr, path) = if custom_template {
            let mut adr = Adr::new(
                repo.next_number().map_err(|e| e.to_string())?,
                &params.title,
            );
            if let Some(status) = repo.config().default_status.as_deref() {
                adr.status = status.parse::<AdrStatus>().unwrap();
            }
            if let Some(supersedes) = params.supersedes {
                adr.add_link(AdrLink::new(supersedes, LinkKind::Supersedes));
            }
            (adr, None)
        } else {
            let (adr, path) = if let Some(supersedes) = params.supersedes {
                repo.supersede(&params.title, supersedes)
            } else {
                repo.new_adr(&params.title)
            }
            .map_err(|e| e.to_string())?;
            (adr, Some(path))
        };

        // Update content sections if provided.
        let mut content_updated = false;
        let mut body = adrs_core::BodySectionPatch::default();
        if let Some(context) = params.context {
            adr.context = context.clone();
            body.context = Some(context);
            content_updated = true;
        }
        if let Some(decision) = params.decision {
            adr.decision = decision.clone();
            body.decision = Some(decision);
            content_updated = true;
        }
        if let Some(consequences) = params.consequences {
            adr.consequences = consequences.clone();
            body.consequences = Some(consequences);
            content_updated = true;
        }
        if sections.has_madr_sections() {
            content_updated = true;
        }
        body.decision_drivers = sections.decision_drivers.take();
        body.considered_options = sections.considered_options.take();
        body.confirmation = sections.confirmation.take();
        body.pros_and_cons = sections.pros_and_cons.take();
        body.more_information = sections.more_information.take();

        // Set MADR metadata fields if provided.
        let metadata_fields_updated = params
            .decision_makers
            .as_ref()
            .is_some_and(|m| !m.is_empty())
            || params.consulted.as_ref().is_some_and(|c| !c.is_empty())
            || params.informed.as_ref().is_some_and(|i| !i.is_empty());

        if let Some(makers) = params.decision_makers
            && !makers.is_empty()
        {
            adr.set_decision_makers(makers);
            content_updated = true;
        }
        if let Some(consulted) = params.consulted
            && !consulted.is_empty()
        {
            adr.set_consulted(consulted);
            content_updated = true;
        }
        if let Some(informed) = params.informed
            && !informed.is_empty()
        {
            adr.set_informed(informed);
            content_updated = true;
        }

        // Handle tags.
        let tags_updated = params
            .tags
            .as_ref()
            .is_some_and(|tag_list| !tag_list.is_empty() && repo.config().is_next_gen());
        if let Some(tag_list) = params.tags
            && !tag_list.is_empty()
        {
            if repo.config().is_next_gen() {
                adr.set_tags(tag_list);
                content_updated = true;
            } else {
                warnings.push(
                    "Tags ignored: repository is not in NextGen mode. \
                     This repository uses compatible mode, which has no tags."
                        .to_string(),
                );
            }
        }

        // Apply metadata and body updates separately so body patches never rewrite metadata.
        let metadata_updated = metadata_fields_updated || tags_updated;
        let body_updated = !body.is_empty();

        let mut final_path = if custom_template {
            let path = repo.create(&adr).map_err(|e| e.to_string())?;
            if let Some(old_adr) = superseded_adr.as_mut() {
                old_adr.status = AdrStatus::Superseded;
                old_adr.add_link(AdrLink::new(adr.number, LinkKind::SupersededBy));
                repo.update_metadata(old_adr).map_err(|e| e.to_string())?;
            }
            path
        } else {
            path.expect("built-in template already created the ADR")
        };
        if !custom_template && metadata_updated {
            final_path = repo.update_metadata(&adr).map_err(|e| e.to_string())?;
        }
        if !custom_template && body_updated {
            final_path = repo.update(&adr, body).map_err(|e| e.to_string())?;
        }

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

        serde_json::to_string_pretty(&response).map_err(|e| e.to_string())
    }
}
