# Templates

`adrs` uses templates to generate new ADR documents. You can use built-in templates or create custom ones.

## Built-in Templates

### Formats

| Format | Description |
|--------|-------------|
| `nygard` | Classic adr-tools format (default) |
| `madr` | MADR 4.0.0 format |

### Variants

Each format has four variants:

| Variant | Description |
|---------|-------------|
| `full` | Complete template with all sections and guidance comments |
| `minimal` | Essential sections only; some formats (e.g. MADR) still include placeholder guidance text |
| `bare` | All sections, but empty (no guidance) |
| `bare-minimal` | Core sections only, empty content |

### Using Built-in Templates

```sh
# Default: nygard format, full variant
adrs new "My Decision"

# MADR format, full variant
adrs new --format madr "My Decision"

# Nygard format, minimal variant
adrs new --variant minimal "My Decision"

# MADR format, bare variant
adrs new --format madr --variant bare "My Decision"
```

### Template Examples

`adrs template show <format> --variant <variant>` prints the exact built-in
template with its variable list, for example:

```sh
adrs template show nygard
adrs template show madr --variant minimal
```

The Nygard full template starts like this:

```jinja
{% if is_ng %}---
number: {{ number }}
title: {{ title }}
date: {{ date }}
status: {{ status | lower }}
...
---

{% endif %}# {{ number }}. {{ title }}

Date: {{ date }}

## Status

{{ status }}
{% for link in links %}
{{ link.kind }} [{{ link.target }}. {{ link.target_title }}]({{ link.target_filename }})
{% endfor %}
## Context

{{ context if context else "What is the issue that we're seeing that is motivating this decision or change?" }}
```

## Custom Templates

Create custom templates using [Jinja2](https://jinja.palletsprojects.com/) syntax.

### Specifying a Custom Template

Custom templates can be set in two ways:

1. **Per-invocation via CLI flag** -- highest precedence, overrides config and built-in formats:

   ```sh
   adrs new --template ./templates/security-adr.md "My Decision"
   ```

2. **Project-wide via `adrs.toml`** -- applied when no CLI `--format`/`--variant`/`--template` is given:

   ```toml
   [templates]
   custom = "templates/my-template.md"
   ```

Precedence: `--template` CLI flag, then an explicit `--format` or `--variant` on the command line, then `[templates] custom` in config, then `[templates] format`/`variant` in config, then the defaults.

### Template Variables

| Variable | Description | Example |
|----------|-------------|---------|
| `number` | ADR number | `1` |
| `title` | ADR title | `Use PostgreSQL` |
| `date` | Current date | `2024-01-15` |
| `status` | Initial status | `Proposed` |
| `context` | Context section content | |
| `decision` | Decision section content | |
| `consequences` | Consequences section content | |
| `links` | Array of links | See below |
| `tags` | Array of tags | |
| `is_ng` | Whether NextGen mode is active | `true` |
| `decision_makers` | MADR decision makers | |
| `consulted` | MADR consulted list | |
| `informed` | MADR informed list | |

### Link Variables

Each link in the `links` array has:

| Variable | Description |
|----------|-------------|
| `link.kind` | Link type (e.g., "Supersedes") |
| `link.target` | Target ADR number |
| `link.description` | Optional description |
| `link.target_title` | Title of the target ADR (`...` when the target is not found) |
| `link.target_filename` | Filename of the target ADR, for building a markdown link |

### Creating a Custom Template

1. Create a template file:

```markdown
# {{ number }}. {{ title }}

**Date**: {{ date }}
**Status**: {{ status }}
**Author**: [Your Name]

## Problem

<!-- What problem does this solve? -->

## Solution

<!-- What is the solution? -->

## Alternatives Considered

<!-- What alternatives were considered? -->

## References

<!-- Any relevant links or documents -->
```

2. Configure it in `adrs.toml`:

```toml
[templates]
custom = "templates/my-template.md"
```

### Conditional Sections

Use Jinja2 conditionals for optional content:

```markdown
{% if links %}
## Related Decisions

{% for link in links %}
* {{ link.kind }} [ADR {{ link.target }}]({{ link.target | pad(width=4) }}-*.md)
{% endfor %}
{% endif %}
```

### Filters

Available filters:

| Filter | Description | Example |
|--------|-------------|---------|
| `lower` | Lowercase | `{{ status \| lower }}` |
| `upper` | Uppercase | `{{ title \| upper }}` |
| `pad` | Zero-pad number (default width 4) | `{{ number \| pad }}` or `{{ number \| pad(width=6) }}` |

## Default Configuration

Set defaults in `adrs.toml`:

```toml
[templates]
# Default format for new ADRs
format = "madr"

# Default variant
variant = "minimal"

# Custom template path (optional)
# custom = "templates/custom.md"
```

## NextGen Mode Templates

When using `--ng` flag or `mode = "ng"`, templates generate YAML frontmatter:

```markdown
---
number: 3
title: Use MySQL
date: 2024-01-15
status: proposed
links:
  - target: 2
    kind: supersedes
---

# 3. Use MySQL

Date: 2024-01-15

## Status

Proposed

Supersedes [2. Use PostgreSQL](0002-use-postgresql.md)

...
```
