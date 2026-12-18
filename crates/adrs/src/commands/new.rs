//! New ADR command.

use adrs_core::{
    AdrStatus, Config, ConfigMode, LinkKind, Repository, Template, TemplateFormat, TemplateVariant,
};
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

#[allow(clippy::too_many_arguments)]
pub fn new(
    root: &Path,
    ng: bool,
    title: String,
    supersedes: Option<u32>,
    link: Option<String>,
    format: Option<String>,
    variant: Option<String>,
    template: Option<PathBuf>,
    status: Option<String>,
    tags: Option<Vec<String>>,
    deciders: Option<Vec<String>>,
    consulted: Option<Vec<String>>,
    informed: Option<Vec<String>>,
    no_edit: bool,
    config: &Config,
) -> Result<()> {
    // Parse template format: CLI arg > config > default
    let template_format = if let Some(ref fmt) = format {
        fmt.parse::<TemplateFormat>()
            .context("Invalid template format. Use 'nygard' or 'madr'.")?
    } else if let Some(ref fmt) = config.templates.format {
        fmt.parse::<TemplateFormat>()
            .context("Invalid template format in config. Use 'nygard' or 'madr'.")?
    } else {
        TemplateFormat::default()
    };

    // Parse template variant: CLI arg > config > default
    let template_variant = if let Some(ref var) = variant {
        var.parse::<TemplateVariant>().context(
            "Invalid template variant. Use 'full', 'minimal', 'bare', or 'bare-minimal'.",
        )?
    } else if let Some(ref var) = config.templates.variant {
        var.parse::<TemplateVariant>().context(
            "Invalid template variant in config. Use 'full', 'minimal', 'bare', or 'bare-minimal'.",
        )?
    } else {
        TemplateVariant::default()
    };

    // Parse CLI status override if specified.
    let cli_status = status
        .as_deref()
        .map(|s| s.parse::<AdrStatus>().unwrap_or(AdrStatus::Proposed));

    let mut repo = Repository::open(root)
        .context("ADR repository not found. Run 'adrs init' first.")?
        .with_template_format(template_format)
        .with_template_variant(template_variant);

    // Override mode if --ng flag is passed
    if ng {
        repo = repo.with_mode(ConfigMode::NextGen);
    }

    // Apply custom template: CLI --template > config custom > built-in format/variant
    if let Some(ref cli_path) = template {
        // CLI flag takes highest precedence
        let tmpl = Template::from_file(cli_path).context(format!(
            "Failed to load custom template from {}: check the path is correct",
            cli_path.display()
        ))?;
        repo = repo.with_custom_template(tmpl);
    } else if format.is_none()
        && variant.is_none()
        && let Some(ref custom_path) = config.templates.custom
    {
        // Config custom path applies when no CLI format/variant override is given
        let full_path = root.join(custom_path);
        let tmpl = Template::from_file(&full_path).context(format!(
            "Failed to load custom template from config: {}",
            custom_path.display()
        ))?;
        repo = repo.with_custom_template(tmpl);
    }

    // Check the link before the ADR is written, so a bad spec or a missing
    // target leaves no file behind.
    let link = link.as_deref().map(parse_link_spec).transpose()?;
    if let Some((target, _, _)) = link {
        repo.get(target)
            .with_context(|| format!("Invalid --link: ADR {target} not found"))?;
    }

    let (mut adr, path) = if let Some(superseded) = supersedes {
        repo.supersede(&title, superseded)
            .context("Failed to create superseding ADR")?
    } else {
        repo.new_adr(&title).context("Failed to create new ADR")?
    };

    // Apply explicit CLI status if specified. This also covers the supersede
    // path: only the superseded ADR's status is forced (to Superseded), the
    // new ADR follows the usual --status > default_status > proposed
    // precedence (#371).
    if let Some(status) = cli_status {
        adr.status = status;
        repo.update_metadata(&adr)
            .context("Failed to update ADR status")?;
    }

    // Effective ng mode: CLI flag --ng OR config mode = "ng"
    let is_ng = ng || config.is_next_gen();

    // Set tags if specified (requires ng mode for YAML frontmatter)
    if let Some(tag_list) = tags {
        if !is_ng {
            anyhow::bail!(
                "Tags require --ng mode (YAML frontmatter). Use: adrs --ng new --tags ... or set mode = \"ng\" in adrs.toml"
            );
        }
        if !tag_list.is_empty() {
            adr.set_tags(tag_list);
            repo.update_metadata(&adr)
                .context("Failed to update ADR tags")?;
        }
    }

    // Set MADR participant fields if specified (requires ng mode for YAML frontmatter).
    if deciders.is_some() || consulted.is_some() || informed.is_some() {
        if !is_ng {
            anyhow::bail!(
                "--deciders/--consulted/--informed require --ng mode (YAML frontmatter). Use: adrs --ng new --deciders ... or set mode = \"ng\" in adrs.toml"
            );
        }
        let mut changed = false;
        if let Some(list) = deciders {
            adr.set_decision_makers(list);
            changed = true;
        }
        if let Some(list) = consulted {
            adr.set_consulted(list);
            changed = true;
        }
        if let Some(list) = informed {
            adr.set_informed(list);
            changed = true;
        }
        if changed {
            repo.update_metadata(&adr)
                .context("Failed to update ADR participants")?;
        }
    }

    // Handle linking if specified
    if let Some((target, kind, reverse_kind)) = link {
        repo.link(adr.number, target, kind, reverse_kind)
            .context("Failed to create link")?;
    }

    // Open in editor unless --no-edit flag or config no_edit is set.
    // Precedence: --no-edit CLI flag > no_edit config > built-in default (false).
    let skip_editor = no_edit || config.no_edit;
    if !skip_editor {
        edit::edit_file(&path).context("Failed to open editor")?;
    }

    println!("{}", path.display());
    Ok(())
}

/// Parse a `--link` spec, `TARGET:KIND:REVERSE_KIND`.
///
/// A kind that is not one of the built-in kinds is kept as a custom kind.
fn parse_link_spec(spec: &str) -> Result<(u32, LinkKind, LinkKind)> {
    let format_hint = "expected TARGET:KIND:REVERSE_KIND, for example \"2:Amends:Amended by\"";
    let parts: Vec<&str> = spec.split(':').map(str::trim).collect();
    let [target, kind, reverse_kind] = parts[..] else {
        anyhow::bail!("Invalid --link '{spec}': {format_hint}");
    };
    if kind.is_empty() || reverse_kind.is_empty() {
        anyhow::bail!("Invalid --link '{spec}': {format_hint}");
    }
    let target: u32 = target
        .parse()
        .with_context(|| format!("Invalid --link '{spec}': '{target}' is not an ADR number"))?;
    // LinkKind parsing cannot fail; unknown names become custom kinds.
    let kind: LinkKind = kind.parse().unwrap_or_else(|never| match never {});
    let reverse_kind: LinkKind = reverse_kind.parse().unwrap_or_else(|never| match never {});
    Ok((target, kind, reverse_kind))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_link_spec_accepts_three_parts() {
        let (target, kind, reverse) = parse_link_spec("2:Amends:Amended by").unwrap();
        assert_eq!(target, 2);
        assert_eq!(kind, LinkKind::Amends);
        assert_eq!(reverse, LinkKind::AmendedBy);
    }

    #[test]
    fn parse_link_spec_keeps_custom_kinds() {
        let (_, kind, reverse) = parse_link_spec("3:Depends on:Required by").unwrap();
        assert_eq!(kind, LinkKind::Custom("Depends on".to_string()));
        assert_eq!(reverse, LinkKind::Custom("Required by".to_string()));
    }

    #[test]
    fn parse_link_spec_rejects_malformed_specs() {
        for spec in [
            "2",
            "2:Amends",
            "2:Amends:Amended by:extra",
            "x:Amends:Amended by",
            "2::Amended by",
            "2:Amends:",
            "",
        ] {
            assert!(parse_link_spec(spec).is_err(), "accepted {spec:?}");
        }
    }
}
