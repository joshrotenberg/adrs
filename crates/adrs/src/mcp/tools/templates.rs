//! The `list_templates` tool (#440): the MCP counterpart of
//! `adrs template list` and `adrs template show`.

use crate::mcp::error::ToolResult;
use crate::mcp::params::ListTemplatesParams;
use crate::mcp::responses::{
    ConfiguredTemplate, ListTemplatesResponse, NamedChoice, ShownTemplate,
};
use crate::mcp::state::AdrState;
use adrs_core::{Template, TemplateFormat, TemplateVariant};

const FORMATS: [NamedChoice; 2] = [
    NamedChoice {
        name: "nygard",
        description: "Classic adr-tools format (default)",
    },
    NamedChoice {
        name: "madr",
        description: "MADR 4.0.0 with structured metadata",
    },
];

const VARIANTS: [NamedChoice; 4] = [
    NamedChoice {
        name: "full",
        description: "All sections with guidance text (default)",
    },
    NamedChoice {
        name: "minimal",
        description: "Core sections only, with guidance text",
    },
    NamedChoice {
        name: "bare",
        description: "All sections, but empty (no guidance)",
    },
    NamedChoice {
        name: "bare-minimal",
        description: "Core sections only, empty (no guidance)",
    },
];

impl AdrState {
    pub(crate) fn list_templates_impl(
        &self,
        params: ListTemplatesParams,
    ) -> ToolResult<ListTemplatesResponse> {
        if params.variant.is_some() && params.format.is_none() {
            return Err("variant needs format: name the template to show."
                .to_string()
                .into());
        }
        let template = params
            .format
            .as_deref()
            .map(|f| {
                let format: TemplateFormat = f
                    .parse()
                    .map_err(|_| format!("Unknown format '{f}'. Use 'nygard' or 'madr'."))?;
                let variant: TemplateVariant = params
                    .variant
                    .as_deref()
                    .map(|v| {
                        v.parse().map_err(|_| {
                            format!(
                                "Unknown variant '{v}'. Use 'full', 'minimal', 'bare', or \
                                 'bare-minimal'."
                            )
                        })
                    })
                    .transpose()?
                    .unwrap_or_default();
                Ok::<_, String>(ShownTemplate {
                    format: format.to_string(),
                    variant: variant.to_string(),
                    content: Template::builtin_with_variant(format, variant)
                        .content()
                        .to_string(),
                })
            })
            .transpose()?;

        // Listing works without a repository; only the configured defaults need one.
        let configured = self.open_repo().ok().map(|repo| {
            let t = &repo.config().templates;
            ConfiguredTemplate {
                format: t.format.map(|f| f.to_string()),
                variant: t.variant.map(|v| v.to_string()),
                custom: t.custom.as_ref().map(|p| p.display().to_string()),
            }
        });

        let response = ListTemplatesResponse {
            formats: FORMATS.into(),
            variants: VARIANTS.into(),
            configured,
            template,
        };
        Ok(response)
    }
}
