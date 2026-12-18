# cheatsheet

Show a quick reference for common ADR workflows.

## Usage

```
adrs cheatsheet
```

Alias: `adrs qr`

## Output

Displays a comprehensive quick reference covering:

- Getting started
- Creating ADRs
- Superseding and linking
- Managing status
- Viewing and searching
- Generating documentation
- Import/export
- Configuration

## Example Output

```
ADR CHEATSHEET
==============

GETTING STARTED
  adrs init                              Create ADR repository in doc/adr
  adrs init docs/decisions               Use custom directory
  adrs --ng init                         Enable NextGen mode (YAML frontmatter)

CREATING ADRs
  adrs new "Use PostgreSQL"              Create new ADR (opens editor)
  adrs new --no-edit "Quick Decision"    Create without editor (CI/scripts)
  adrs new --format madr "..."           Use MADR format
  adrs new --status accepted "..."       Start as accepted
  adrs --ng new -t api,db "..."          Add tags (requires --ng)

SUPERSEDING & LINKING
  adrs new --supersedes 2 "Use MySQL"    Create ADR that supersedes #2
  adrs link 3 Supersedes 1               Link: ADR 3 supersedes ADR 1
  adrs link 3 Amends 1                   Link: ADR 3 amends ADR 1
  adrs link 3 "Relates to" 2             Symmetric relationship

MANAGING STATUS
  adrs status 3 accepted                 Mark as accepted
  adrs status 2 deprecated               Mark as deprecated
  adrs status 1 superseded --by 3        Mark as superseded by ADR 3

VIEWING & SEARCHING
  adrs list                              List all ADRs
  adrs list -l                           Detailed view (status, date)
  adrs list --status accepted            Filter by status
  adrs list --since 2024-01-01           Filter by date
  adrs search postgres                   Search content
  adrs search -t database                Search titles only

GENERATING DOCS
  adrs generate toc > doc/adr/README.md  Create table of contents
  adrs generate graph | dot -Tpng > g.png  Create relationship graph
  adrs generate book                     Create mdbook

IMPORT/EXPORT
  adrs export json --pretty > adrs.json  Export to JSON
  adrs import json external.json         Import from JSON
  adrs import json --renumber ext.json   Append with new numbers
  adrs import json --dry-run ext.json    Preview import

CONFIGURATION
  adrs config                            Show current config
  adrs doctor                            Check repository health
  adrs template list                     Show available templates

For detailed help: adrs <command> --help
Documentation: https://joshrotenberg.com/adrs/
```

## Tips

- Run `adrs cheatsheet` whenever you need a quick reminder
- Use `adrs <command> --help` for detailed command documentation
- Full documentation at [joshrotenberg.com/adrs](https://joshrotenberg.com/adrs/)
