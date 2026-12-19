//! adrs - Architecture Decision Records CLI tool.

use adrs_core::{ConfigSource, discover};
use anyhow::{Context, Result};
use clap::builder::styling::{AnsiColor, Styles};
use clap::{CommandFactory, Parser, Subcommand, ValueEnum};
use clap_complete::{Shell, generate};
use std::io;
use std::path::PathBuf;

mod commands;
mod snippet;

#[cfg(feature = "mcp")]
mod mcp;

const STYLES: Styles = Styles::styled()
    .header(AnsiColor::Green.on_default().bold())
    .usage(AnsiColor::Green.on_default().bold())
    .literal(AnsiColor::Cyan.on_default().bold())
    .placeholder(AnsiColor::Cyan.on_default());

#[derive(Parser)]
#[command(name = "adrs")]
#[command(author, version)]
#[command(styles = STYLES)]
#[command(about = "Manage Architecture Decision Records")]
#[command(long_about = "\
A command-line tool for creating and managing Architecture Decision Records (ADRs).

Compatible with adr-tools repositories. Supports both Nygard and MADR 4.0.0 formats.")]
#[command(after_help = "\
Run `adrs <command> --help` for command details, or `adrs --help` for getting started, examples, environment variables, and configuration.")]
#[command(after_long_help = concat!("\
GETTING STARTED:
  adrs init                    Create a new ADR repository
  adrs new \"My Decision\"       Create your first ADR
  adrs list                    View all ADRs
  adrs doctor                  Check repository health

FORMATS:
  nygard    Classic adr-tools format (default)
  madr      MADR 4.0.0 with structured metadata

MODES:
  Compatible (default)    Works with adr-tools, metadata in markdown
  NextGen (--ng)          YAML frontmatter for richer metadata (tags, custom fields)

EXAMPLES:
  adrs init                                      Initialize repository
  adrs new --format madr \"Use PostgreSQL\"       Create MADR-format ADR
  adrs new --supersedes 2 \"Use MySQL instead\"   Supersede an ADR
  adrs link 3 Amends 1                          Link two ADRs (auto-derives reverse)
  adrs generate toc > doc/adr/README.md         Generate table of contents

ENVIRONMENT VARIABLES:
  ADR_DIRECTORY    Override the ADR directory (default: doc/adr)
  ADRS_CONFIG      Explicit path to the adrs.toml or .adrs.toml config file

CONFIGURATION:
  adrs.toml (or .adrs.toml if adrs.toml is absent) is discovered by walking up
  from the current directory. If both files exist, adrs.toml is used and a warning
  is printed. A global config is also read from $XDG_CONFIG_HOME/adrs/config.toml
  (~/.config/adrs/config.toml on Linux/macOS, %APPDATA%/adrs/config.toml on Windows).

  Compatible mode (default): metadata stored in the markdown body (adr-tools compatible).
  NextGen mode (--ng):       YAML frontmatter with extended fields (tags, deciders).

  Template format and variant can be set in adrs.toml:
    default_status = \"accepted\" # proposed (default), accepted, deprecated, superseded, or custom
    no_edit = true              # skip editor for new ADRs (default: false)
    [templates]
    format = \"madr\"     # nygard (default) or madr
    variant = \"full\"    # full (default), minimal, bare, or bare-minimal
    [generate]
    toc_prefix = \"./\"          # default prefix for 'generate toc' links (default: empty)
    [export]
    base_url = \"https://github.com/org/repo/blob/main/doc/adr\"  # default base URL for 'export json' (default: none)
    [doctor]
    ignore = [\"ADR011\"]          # rule IDs/names to suppress (default: none)
    warnings_as_errors = false   # exit 1 on warnings too (default: false)
    [plugin]
    nudge = true                 # agent plugin Stop-hook nudge (default: false; ADRS_PLUGIN_NUDGE overrides)

Version:       ", env!("CARGO_PKG_VERSION"), "
Documentation: https://joshrotenberg.com/adrs/"))]
struct Cli {
    /// Enable NextGen mode with YAML frontmatter for richer metadata
    #[arg(
        long,
        global = true,
        help = "Enable NextGen mode with YAML frontmatter"
    )]
    ng: bool,

    /// Run from a different directory
    #[arg(short = 'C', long = "cwd", global = true, value_name = "DIR")]
    working_dir: Option<PathBuf>,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Initialize a new ADR repository
    #[command(after_long_help = "\
EXAMPLES:
  adrs init                    Initialize in doc/adr (default)
  adrs init docs/decisions     Use custom directory
  adrs --ng init               Initialize with NextGen mode (YAML frontmatter)

Creates the ADR directory and an initial ADR documenting the use of ADRs.
If ADRs already exist in the directory, they are preserved.")]
    Init {
        /// Directory to store ADRs [default: doc/adr, or the configured adr_dir]
        directory: Option<PathBuf>,
    },

    /// Create a new ADR
    #[command(after_long_help = "\
EXAMPLES:
  adrs new \"Use PostgreSQL for persistence\"      Basic ADR
  adrs new --format madr \"Use React\"             MADR format with structured sections
  adrs new --supersedes 2 \"Use MySQL instead\"    Supersede ADR 2
  adrs new --link \"2:Amends:Amended by\" \"...\"    Create with link to ADR 2
  adrs new --status accepted \"Already decided\"   Start with accepted status
  adrs new --no-edit \"Quick note\"                Create without opening editor

NEXTGEN MODE (--ng):
  adrs --ng new -t api,security \"Auth Design\"   Create with tags (requires --ng)
  adrs --ng new \"My Decision\"                   Enable YAML frontmatter metadata

LINK FORMAT:
  The --link option uses format: TARGET:KIND:REVERSE_KIND
  Example: \"2:Amends:Amended by\" links to ADR 2 with bidirectional links")]
    New {
        /// Title of the ADR
        title: String,

        /// Supersede an existing ADR by number
        #[arg(short, long, value_name = "NUMBER")]
        supersedes: Option<u32>,

        /// Link to another ADR (format: "TARGET:KIND:REVERSE_KIND")
        #[arg(short, long, value_name = "LINK")]
        link: Option<String>,

        /// Template format: nygard, madr [default: nygard]
        #[arg(short, long, value_name = "FORMAT")]
        format: Option<String>,

        /// Template variant: full, minimal, bare, bare-minimal [default: full]
        #[arg(short, long, value_name = "VARIANT")]
        variant: Option<String>,

        /// Path to a custom template file (overrides --format/--variant and config)
        #[arg(long, value_name = "PATH")]
        template: Option<PathBuf>,

        /// Initial status [default: config default_status or Proposed]
        #[arg(long, value_name = "STATUS")]
        status: Option<String>,

        /// Tags for categorization (comma-separated, requires --ng)
        #[arg(short = 't', long, value_name = "TAGS", value_delimiter = ',')]
        tags: Option<Vec<String>>,

        /// Decision makers (comma-separated, requires --ng)
        #[arg(long, value_name = "NAMES", value_delimiter = ',')]
        deciders: Option<Vec<String>>,

        /// People consulted before the decision (comma-separated, requires --ng)
        #[arg(long, value_name = "NAMES", value_delimiter = ',')]
        consulted: Option<Vec<String>>,

        /// People informed after the decision (comma-separated, requires --ng)
        #[arg(long, value_name = "NAMES", value_delimiter = ',')]
        informed: Option<Vec<String>>,

        /// Create ADR without opening editor (for scripting/CI)
        #[arg(long)]
        no_edit: bool,
    },

    /// Edit an existing ADR
    Edit {
        /// ADR number or title (supports fuzzy matching)
        adr: String,
    },

    /// List all ADRs
    #[command(after_long_help = "\
EXAMPLES:
  adrs list                              List all ADRs (default format)
  adrs list -l                           Detailed view with status and date
  adrs list --status accepted            Show only accepted ADRs
  adrs list --since 2024-01-01           ADRs created since Jan 1, 2024
  adrs list --until 2024-06-30           ADRs created before July 2024
  adrs list --tag security               Filter by tag (requires --ng mode)
  adrs list --decider \"Alice\"            Filter by decision maker (MADR)

COMBINING FILTERS:
  adrs list -l --status accepted --since 2024-01-01
  adrs list --tag api --status proposed")]
    List {
        /// Filter by status (e.g., proposed, accepted, deprecated, superseded)
        #[arg(short, long, value_name = "STATUS")]
        status: Option<String>,

        /// Filter by date (show ADRs from this date onwards, YYYY-MM-DD)
        #[arg(long, value_name = "DATE")]
        since: Option<String>,

        /// Filter by date (show ADRs up to this date, YYYY-MM-DD)
        #[arg(long, value_name = "DATE")]
        until: Option<String>,

        /// Filter by decision maker (MADR format)
        #[arg(long, value_name = "NAME")]
        decider: Option<String>,

        /// Filter by tag
        #[arg(short = 't', long, value_name = "TAG")]
        tag: Option<String>,

        /// Show detailed output (number, status, date, title)
        #[arg(short = 'l', long)]
        long: bool,
    },

    /// Search ADRs for matching content
    #[command(after_long_help = "\
EXAMPLES:
  adrs search postgres                   Search all content for 'postgres'
  adrs search -t database                Search titles only
  adrs search --status accepted auth     Search accepted ADRs for 'auth'
  adrs search -c PostgreSQL              Case-sensitive search

TIPS:
  - Search is case-insensitive by default
  - Searches both title and full content unless -t is used
  - Combine with --status to narrow results")]
    Search {
        /// Search query
        query: String,

        /// Search titles only
        #[arg(short = 't', long)]
        title: bool,

        /// Filter by status
        #[arg(short, long, value_name = "STATUS")]
        status: Option<String>,

        /// Case-sensitive search
        #[arg(short = 'c', long)]
        case_sensitive: bool,
    },

    /// Link two ADRs together
    #[command(after_long_help = "\
EXAMPLES:
  adrs link 3 Supersedes 1               ADR 3 supersedes ADR 1
  adrs link 5 Amends 2                   ADR 5 amends ADR 2
  adrs link 4 \"Relates to\" 3             ADR 4 relates to ADR 3

CUSTOM REVERSE LINK:
  adrs link 3 Extends 1 \"Extended by\"    Specify custom reverse link

COMMON LINK TYPES (reverse auto-derived):
  Supersedes    ->  Superseded by
  Amends        ->  Amended by
  Relates to    ->  Relates to (symmetric)

The reverse link is automatically added to the target ADR.")]
    Link {
        /// Source ADR number
        source: u32,

        /// Link description (e.g., "Amends", "Supersedes", "Relates to")
        link: String,

        /// Target ADR number
        target: u32,

        /// Reverse link description (auto-derived if omitted)
        reverse_link: Option<String>,
    },

    /// Change an ADR's status
    #[command(after_long_help = "\
EXAMPLES:
  adrs status 3 accepted                 Mark ADR 3 as accepted
  adrs status 2 deprecated               Mark ADR 2 as deprecated
  adrs status 1 superseded --by 5        Mark ADR 1 as superseded by ADR 5
  adrs status 4 rejected                 Mark ADR 4 as rejected
  adrs status 3 \"In Review\"              Use custom status

STANDARD STATUSES:
  proposed      Initial state (default for new ADRs)
  accepted      Decision has been approved
  deprecated    No longer recommended but not replaced
  superseded    Replaced by another ADR (use --by)
  rejected      Decision was not approved

Note: Use --by with 'superseded' to create a link to the replacing ADR.")]
    Status {
        /// ADR number
        adr: u32,

        /// New status (proposed, accepted, deprecated, superseded, rejected, or custom)
        status: String,

        /// For 'superseded' status: the ADR number that supersedes this one
        #[arg(long, value_name = "NUMBER")]
        by: Option<u32>,
    },

    /// Repair a duplicate or misassigned ADR number
    #[command(after_long_help = "\
EXAMPLES:
  adrs renumber 3 4                          Move ADR 3 to ADR 4
  adrs renumber 3 4 --dry-run                Preview the change without writing
  adrs renumber 3 5 --file doc/adr/0003-b.md Pick one of two ADRs numbered 3

WHAT IT REWRITES:
  The filename, the record's own frontmatter `number` (nextgen mode) and H1
  heading, and every other record's inbound reference to it (frontmatter
  `links[].target` and rendered body markdown links, including the number in
  the link text).

DUPLICATE NUMBERS:
  If more than one ADR is numbered <from>, --file <path> selects which one to
  move; without it the command refuses and lists the candidates.

  Files outside the ADR directory that still mention the old filename are
  reported as a note, never rewritten.")]
    Renumber {
        /// Current ADR number
        from: u32,

        /// New ADR number
        to: u32,

        /// Preview the change without writing anything
        #[arg(long)]
        dry_run: bool,

        /// Select which ADR to renumber when `from` is ambiguous (duplicate numbers)
        #[arg(long, value_name = "PATH")]
        file: Option<PathBuf>,
    },

    /// Show configuration
    Config,

    /// Check repository health
    #[command(after_long_help = "\
EXAMPLES:
  adrs doctor                                Run all health checks
  adrs doctor --ignore ADR011                Suppress a specific rule for this run
  adrs doctor --warnings-as-errors           Exit 1 on warnings too, not just errors

WHAT IT CHECKS:
  Per-file lint rules (title format, required sections, dates) and
  repository-level checks (sequential numbering, duplicates, broken links).

NOTE ON --ng:
  The global --ng flag has no effect on 'doctor'. Lint rules detect each ADR's
  format (Nygard or MADR) from the file itself, so the repository mode does not
  change which checks run. Passing --ng prints a note to that effect.

CONFIGURATION:
  [doctor].ignore in adrs.toml lists rule IDs/names to suppress permanently;
  --ignore flags on the command line merge with (do not replace) that list.
  [doctor].warnings_as_errors in adrs.toml, or --warnings-as-errors on the
  command line, makes 'adrs doctor' exit with status 1 when there are
  warnings, not just errors.")]
    Doctor {
        /// Ignore a rule by ID or name (repeatable); merged with `[doctor].ignore` in adrs.toml
        #[arg(long, value_name = "RULE")]
        ignore: Vec<String>,

        /// Exit with status 1 if there are warnings, not just errors
        #[arg(long)]
        warnings_as_errors: bool,
    },

    /// Generate documentation
    Generate {
        #[command(subcommand)]
        command: GenerateCommands,
    },

    /// Export ADRs to different formats
    Export {
        #[command(subcommand)]
        command: ExportCommands,
    },

    /// Import ADRs from different formats
    Import {
        #[command(subcommand)]
        command: ImportCommands,
    },

    /// Manage ADR templates
    Template {
        #[command(subcommand)]
        command: TemplateCommands,
    },

    /// Generate shell completions
    #[command(after_long_help = "\
EXAMPLES:
  adrs completions bash > ~/.bash_completion.d/adrs
  adrs completions zsh > ~/.zfunc/_adrs
  adrs completions fish > ~/.config/fish/completions/adrs.fish
  adrs completions powershell > _adrs.ps1

BASH:
  Add to ~/.bashrc:
    source ~/.bash_completion.d/adrs

ZSH:
  Add to ~/.zshrc (before compinit):
    fpath=(~/.zfunc $fpath)
    autoload -Uz compinit && compinit

FISH:
  Completions are loaded automatically from ~/.config/fish/completions/")]
    Completions {
        /// Shell to generate completions for
        #[arg(value_enum)]
        shell: ShellArg,
    },

    /// Start MCP server for AI agent integration (included by default)
    #[cfg(feature = "mcp")]
    #[command(after_long_help = "\
Starts an MCP (Model Context Protocol) server on stdio for AI agent integration.

TOOLS PROVIDED (18):
  Read-only (11):
    list_adrs, get_adr, search_adrs, get_repository_info, get_related_adrs,
    validate_adr, get_adr_sections, compare_adrs, suggest_tags, run_doctor,
    export_adrs
  Write (7):
    init_repository, create_adr, update_status, update_content, update_tags,
    link_adrs, bulk_update_status

  Use `serve --read-only` to register only the 11 read tools.

USAGE WITH CLAUDE:
  Add to your Claude Desktop config (claude_desktop_config.json):
  {
    \"mcpServers\": {
      \"adrs\": {
        \"command\": \"adrs\",
        \"args\": [\"mcp\", \"serve\"],
        \"cwd\": \"/path/to/your/project\"
      }
    }
  }

The server reads ADRs from the current working directory's repository.")]
    Mcp {
        #[command(subcommand)]
        command: McpCommands,
    },

    /// Set adrs up as a plugin for coding agents (Claude Code, Codex)
    #[command(after_long_help = "\
EXAMPLES:
  adrs plugin install                    Install for every agent found on PATH
  adrs plugin install --agent claude --scope project
                                         Record the plugin in .claude/settings.json
  adrs plugin install --dry-run          Print the agent commands without running them
  adrs plugin status                     Show what is installed
  adrs plugin uninstall                  Remove the plugin again

The plugin gives an agent the adrs MCP server, a skill on when and how to
record decisions, and two hooks: one that summarizes the repository's ADRs
when a session starts, and one that lints an ADR file after the agent edits it.
It is installed through the agent's own plugin commands, from this project's
GitHub repository. 'adrs' must be on PATH for the MCP server and hooks to run.")]
    Plugin {
        #[command(subcommand)]
        command: PluginCommands,
    },

    /// Show quick reference for common workflows
    #[command(alias = "qr")]
    Cheatsheet,
}

#[derive(Subcommand)]
enum PluginCommands {
    /// Install the plugin into an agent
    Install {
        /// Agent to install into
        #[arg(long, value_enum, default_value = "all")]
        agent: commands::plugin::PluginAgent,

        /// Where Claude Code records the plugin (Codex always installs for the user)
        #[arg(long, value_enum, default_value = "user")]
        scope: commands::plugin::PluginScope,

        /// Marketplace to install from: owner/repo, a git URL, or a local path
        #[arg(long, value_name = "SOURCE", default_value = commands::plugin::DEFAULT_SOURCE)]
        source: String,

        /// Print the agent commands instead of running them
        #[arg(long)]
        dry_run: bool,
    },

    /// Remove the plugin from an agent
    Uninstall {
        /// Agent to remove from
        #[arg(long, value_enum, default_value = "all")]
        agent: commands::plugin::PluginAgent,

        /// Claude Code scope the plugin was installed in
        #[arg(long, value_enum, default_value = "user")]
        scope: commands::plugin::PluginScope,

        /// Print the agent commands instead of running them
        #[arg(long)]
        dry_run: bool,
    },

    /// Show whether adrs and the plugin are set up for each agent
    Status,

    /// Run a plugin hook (called by the plugin, not by hand)
    #[command(hide = true)]
    Hook {
        /// Hook event to handle
        #[arg(value_enum)]
        event: commands::plugin::HookEvent,
    },
}

#[cfg(feature = "mcp")]
#[derive(Subcommand)]
enum McpCommands {
    /// Start the MCP server
    #[command(after_long_help = "\
EXAMPLES:
  adrs mcp serve                         Start on stdio (for Claude Desktop)
  adrs mcp serve --read-only             Register only the 11 read tools
  adrs mcp serve --http 127.0.0.1:3000   Start HTTP server (requires mcp-http feature)

STDIO MODE (default):
  Claude Desktop spawns this process. Server lifecycle tied to Claude session.

HTTP MODE (--http):
  Server runs independently. Can restart without restarting Claude.
  Configure Claude with: {\"url\": \"http://127.0.0.1:3000/mcp\"}

Build with HTTP support:
  cargo build --release --features mcp-http")]
    Serve {
        /// Register only the read tools; write tools are not exposed at all
        #[arg(long)]
        read_only: bool,

        /// Run HTTP server on this address instead of stdio
        #[cfg(feature = "mcp-http")]
        #[arg(long, value_name = "ADDR")]
        http: Option<std::net::SocketAddr>,
    },
}

/// Shell types for completion generation
#[derive(Copy, Clone, PartialEq, Eq, ValueEnum)]
enum ShellArg {
    /// Bourne Again Shell
    Bash,
    /// Z Shell
    Zsh,
    /// Fish Shell
    Fish,
    /// PowerShell
    Powershell,
    /// Elvish Shell
    Elvish,
}

#[derive(Subcommand)]
enum GenerateCommands {
    /// Generate a table of contents
    #[command(after_long_help = "\
EXAMPLES:
  adrs generate toc                      Generate markdown TOC
  adrs generate toc > doc/adr/README.md  Save to README
  adrs generate toc --ordered            Use numbered list (1. 2. 3.)
  adrs generate toc --prefix ./          Adjust link paths
  adrs generate toc --intro header.md    Prepend content from file")]
    Toc {
        /// Use ordered list (1. 2. 3.)
        #[arg(short, long)]
        ordered: bool,

        /// Prepend content from file
        #[arg(short, long, value_name = "FILE")]
        intro: Option<PathBuf>,

        /// Append content from file
        #[arg(short = 'O', long, value_name = "FILE")]
        outro: Option<PathBuf>,

        /// Prefix for ADR links
        #[arg(short, long, value_name = "PREFIX")]
        prefix: Option<String>,
    },

    /// Generate a Graphviz graph
    #[command(after_long_help = "\
EXAMPLES:
  adrs generate graph                    Generate DOT format graph
  adrs generate graph | dot -Tpng > g.png  Render as PNG
  adrs generate graph --prefix https://example.com/adr/
                                         Add URLs to nodes
  adrs generate graph -e html            Use .html extension for links")]
    Graph {
        /// Prefix for node URLs
        #[arg(short, long, value_name = "PREFIX")]
        prefix: Option<String>,

        /// File extension for links [default: md]
        #[arg(short, long, default_value = "md")]
        extension: String,
    },

    /// Generate an mdbook
    #[command(after_long_help = "\
EXAMPLES:
  adrs generate book                     Generate in ./book directory
  adrs generate book -o docs/adr-book    Custom output directory
  adrs generate book -t \"Our ADRs\"       Set book title
  cd book && mdbook serve                Preview the generated book")]
    Book {
        /// Output directory [default: book]
        #[arg(short, long, default_value = "book")]
        output: PathBuf,

        /// Book title
        #[arg(short, long)]
        title: Option<String>,

        /// Book description
        #[arg(short, long)]
        description: Option<String>,
    },
}

#[derive(Subcommand)]
enum ExportCommands {
    /// Export ADRs to JSON-ADR format
    #[command(after_long_help = "\
EXAMPLES:
  adrs export json                       Export all ADRs as JSON array
  adrs export json --pretty              Pretty-printed JSON output
  adrs export json 3                     Export only ADR 3
  adrs export json --dir ./adrs          Export from directory (no repo needed)

FOR DOCUMENTATION/CATALOGS:
  adrs export json --metadata-only       Export metadata without full content
  adrs export json --base-url https://github.com/org/repo/blob/main/doc/adr
                                         Include source URLs in export

PIPING:
  adrs export json --pretty > adrs.json  Save to file
  adrs export json | jq '.[] | .title'   Process with jq")]
    Json {
        /// Export a single ADR by number
        #[arg(value_name = "NUMBER")]
        adr: Option<u32>,

        /// Export from a directory (no repository required)
        #[arg(short, long, value_name = "PATH")]
        dir: Option<PathBuf>,

        /// Pretty-print the JSON output
        #[arg(short, long)]
        pretty: bool,

        /// Export metadata only (excludes content, includes source_uri)
        #[arg(long)]
        metadata_only: bool,

        /// Base URL for source_uri (e.g., `https://github.com/org/repo/blob/main/doc/adr`)
        #[arg(long, value_name = "URL")]
        base_url: Option<String>,
    },
}

#[derive(Subcommand)]
enum ImportCommands {
    /// Import ADRs from JSON-ADR format
    #[command(after_long_help = "\
EXAMPLES:
  adrs import json adrs.json             Import from JSON file
  adrs import json --dry-run adrs.json   Preview without writing files
  adrs import json --overwrite adrs.json Replace existing ADRs
  cat adrs.json | adrs import json -     Import from stdin

MERGING REPOSITORIES:
  adrs import json --renumber external.json
                                         Append ADRs with new numbers
  adrs import json --renumber --dry-run external.json
                                         Preview renumbering

OPTIONS:
  --dry-run     See what would be imported without making changes
  --renumber    Assign new numbers starting after existing ADRs
                (also available as --append)
  --overwrite   Replace existing files instead of skipping
  --ng          Use YAML frontmatter in imported files")]
    Json {
        /// JSON-ADR file to import (use "-" for stdin)
        #[arg(value_name = "FILE")]
        file: PathBuf,

        /// Import to a directory (no repository required)
        #[arg(short, long, value_name = "PATH")]
        dir: Option<PathBuf>,

        /// Overwrite existing files
        #[arg(short, long)]
        overwrite: bool,

        /// Renumber ADRs starting from next available number (append to existing ADRs)
        #[arg(short, long, alias = "append")]
        renumber: bool,

        /// Preview import without writing files
        #[arg(long)]
        dry_run: bool,

        /// Use next-gen mode with YAML frontmatter
        #[arg(long)]
        ng: bool,
    },
}

#[derive(Subcommand)]
enum TemplateCommands {
    /// List available templates
    List,

    /// Show a template's content
    Show {
        /// Template format: nygard, madr
        format: String,

        /// Template variant: full, minimal, bare, bare-minimal
        #[arg(short, long, value_name = "VARIANT")]
        variant: Option<String>,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    let start_dir = cli
        .working_dir
        .clone()
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());

    match cli.command {
        Commands::Init { directory } => commands::init(&start_dir, directory, cli.ng),
        Commands::New {
            title,
            supersedes,
            link,
            format,
            variant,
            template,
            status,
            tags,
            deciders,
            consulted,
            informed,
            no_edit,
        } => {
            let discovered = discover_or_error(&start_dir, cli.working_dir.is_some())?;
            commands::new(
                &discovered.root,
                cli.ng,
                title,
                supersedes,
                link,
                format,
                variant,
                template.map(|t| resolve_cli_path(cli.working_dir.as_deref(), t)),
                status,
                tags,
                deciders,
                consulted,
                informed,
                no_edit,
                &discovered.config,
            )
        }
        Commands::Edit { adr } => {
            let discovered = discover_or_error(&start_dir, cli.working_dir.is_some())?;
            commands::edit(&discovered.root, &adr)
        }
        Commands::List {
            status,
            since,
            until,
            decider,
            tag,
            long,
        } => {
            let discovered = discover_or_error(&start_dir, cli.working_dir.is_some())?;
            commands::list(&discovered.root, status, since, until, decider, tag, long)
        }
        Commands::Search {
            query,
            title,
            status,
            case_sensitive,
        } => {
            let discovered = discover_or_error(&start_dir, cli.working_dir.is_some())?;
            commands::search(&discovered.root, &query, title, status, case_sensitive)
        }
        Commands::Link {
            source,
            link,
            target,
            reverse_link,
        } => {
            let discovered = discover_or_error(&start_dir, cli.working_dir.is_some())?;
            commands::link(
                &discovered.root,
                source,
                &link,
                target,
                reverse_link.as_deref(),
            )
        }
        Commands::Status { adr, status, by } => {
            let discovered = discover_or_error(&start_dir, cli.working_dir.is_some())?;
            commands::status(&discovered.root, adr, &status, by)
        }
        Commands::Renumber {
            from,
            to,
            dry_run,
            file,
        } => {
            let discovered = discover_or_error(&start_dir, cli.working_dir.is_some())?;
            let file = file.map(|f| resolve_cli_path(cli.working_dir.as_deref(), f));
            commands::renumber(&discovered.root, from, to, file.as_deref(), dry_run)
        }
        Commands::Config => {
            let discovered = match discover(&start_dir) {
                Ok(discovered) => Some(discovered),
                Err(e) => {
                    // `config` is the command you run to find out which file is
                    // in effect, so a config that exists but fails to load has
                    // to say so and name itself. Dropping the error left it
                    // reporting no repository at all, which is misleading when
                    // the file is sitting right there. Not fatal: the command
                    // still reports the effective defaults, and the exit code
                    // is unchanged for scripts.
                    eprintln!("warning: {e}");
                    None
                }
            };
            if let Some(ref discovered) = discovered {
                warn_unknown_config_keys(discovered);
            }
            commands::config_with_discovery(&start_dir, discovered)
        }
        Commands::Doctor {
            ignore,
            warnings_as_errors,
        } => {
            let discovered = discover_or_error(&start_dir, cli.working_dir.is_some())?;
            commands::doctor(
                &discovered.root,
                cli.ng,
                ignore,
                warnings_as_errors,
                discovered.shadowed_toml.is_some(),
            )
        }
        Commands::Generate { command } => {
            let discovered = discover_or_error(&start_dir, cli.working_dir.is_some())?;
            match command {
                GenerateCommands::Toc {
                    ordered,
                    intro,
                    outro,
                    prefix,
                } => commands::generate_toc(
                    &discovered.root,
                    ordered,
                    intro.map(|p| resolve_cli_path(cli.working_dir.as_deref(), p)),
                    outro.map(|p| resolve_cli_path(cli.working_dir.as_deref(), p)),
                    prefix,
                    discovered.config.generate.toc_prefix,
                ),
                GenerateCommands::Graph { prefix, extension } => {
                    commands::generate_graph(&discovered.root, prefix, &extension)
                }
                GenerateCommands::Book {
                    output,
                    title,
                    description,
                } => commands::generate_book(
                    &discovered.root,
                    &resolve_cli_path(cli.working_dir.as_deref(), output),
                    title,
                    description,
                ),
            }
        }
        Commands::Export { command } => match command {
            ExportCommands::Json {
                adr,
                dir,
                pretty,
                metadata_only,
                base_url,
            } => {
                let dir = dir.map(|d| resolve_cli_path(cli.working_dir.as_deref(), d));
                if let Some(ref dir_path) = dir {
                    // Export from arbitrary directory - no repo needed, no config available
                    commands::export_json(
                        &start_dir,
                        adr,
                        Some(dir_path),
                        pretty,
                        metadata_only,
                        base_url,
                        None,
                    )
                } else {
                    // Export from repository
                    let discovered = discover_or_error(&start_dir, cli.working_dir.is_some())?;
                    commands::export_json(
                        &discovered.root,
                        adr,
                        None,
                        pretty,
                        metadata_only,
                        base_url,
                        discovered.config.export.base_url,
                    )
                }
            }
        },
        Commands::Import { command } => match command {
            ImportCommands::Json {
                file,
                dir,
                overwrite,
                renumber,
                dry_run,
                ng,
            } => {
                // "-" means stdin; leave it alone.
                let file = if file.to_str() == Some("-") {
                    file
                } else {
                    resolve_cli_path(cli.working_dir.as_deref(), file)
                };
                let dir = dir.map(|d| resolve_cli_path(cli.working_dir.as_deref(), d));
                if let Some(ref dir_path) = dir {
                    // Import to arbitrary directory - no repo needed
                    commands::import_json(
                        &start_dir,
                        &file,
                        Some(dir_path),
                        overwrite,
                        renumber,
                        dry_run,
                        ng,
                    )
                } else {
                    // Import to repository
                    let discovered = discover_or_error(&start_dir, cli.working_dir.is_some())?;
                    commands::import_json(
                        &discovered.root,
                        &file,
                        None,
                        overwrite,
                        renumber,
                        dry_run,
                        ng,
                    )
                }
            }
        },
        Commands::Template { command } => match command {
            TemplateCommands::List => commands::template_list(),
            TemplateCommands::Show { format, variant } => {
                commands::template_show(&format, variant.as_deref())
            }
        },
        Commands::Completions { shell } => {
            let shell = match shell {
                ShellArg::Bash => Shell::Bash,
                ShellArg::Zsh => Shell::Zsh,
                ShellArg::Fish => Shell::Fish,
                ShellArg::Powershell => Shell::PowerShell,
                ShellArg::Elvish => Shell::Elvish,
            };
            let mut cmd = Cli::command();
            generate(shell, &mut cmd, "adrs", &mut io::stdout());
            Ok(())
        }
        #[cfg(all(feature = "mcp", not(feature = "mcp-http")))]
        Commands::Mcp { command } => match command {
            McpCommands::Serve { read_only } => {
                let root = resolve_mcp_root(&start_dir);
                tokio::runtime::Runtime::new()
                    .context("Failed to create tokio runtime")?
                    .block_on(mcp::serve_stdio(root, read_only))
                    .context("MCP server error")
            }
        },
        #[cfg(feature = "mcp-http")]
        Commands::Mcp { command } => match command {
            McpCommands::Serve { http, read_only } => {
                let root = resolve_mcp_root(&start_dir);
                let runtime =
                    tokio::runtime::Runtime::new().context("Failed to create tokio runtime")?;

                if let Some(addr) = http {
                    runtime
                        .block_on(mcp::serve_http(root, addr, read_only))
                        .context("MCP HTTP server error")
                } else {
                    runtime
                        .block_on(mcp::serve_stdio(root, read_only))
                        .context("MCP server error")
                }
            }
        },
        Commands::Plugin { command } => match command {
            PluginCommands::Install {
                agent,
                scope,
                source,
                dry_run,
            } => commands::plugin::install(agent, scope, &source, dry_run),
            PluginCommands::Uninstall {
                agent,
                scope,
                dry_run,
            } => commands::plugin::uninstall(agent, scope, dry_run),
            PluginCommands::Status => commands::plugin::status(),
            PluginCommands::Hook { event } => {
                let outcome = commands::plugin::hook(event, &start_dir);
                print!("{}", outcome.stdout);
                eprint!("{}", outcome.stderr);
                std::process::exit(outcome.code);
            }
        },
        Commands::Cheatsheet => {
            print_cheatsheet();
            Ok(())
        }
    }
}

fn print_cheatsheet() {
    print!(
        r#"ADR CHEATSHEET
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
"#
    );
}

/// Resolve a user-supplied CLI path against the `-C` working directory.
///
/// `-C` means "run from a different directory", so relative paths given on
/// the command line resolve against that directory rather than the process
/// cwd. Absolute paths, and all paths when `-C` is not given, are returned
/// unchanged.
fn resolve_cli_path(working_dir: Option<&std::path::Path>, path: PathBuf) -> PathBuf {
    match working_dir {
        Some(dir) if path.is_relative() => dir.join(path),
        _ => path,
    }
}

/// Resolve the root directory the MCP server binds to.
///
/// Unlike the other commands, `mcp serve` must start even when the directory is
/// not yet an ADR repository, so that a client can bootstrap one through the
/// `init_repository` tool. When discovery finds a repository we bind its root;
/// otherwise we bind the start directory as-is and let repository-dependent
/// tools return structured "not initialized" errors without exiting.
#[cfg(feature = "mcp")]
fn resolve_mcp_root(start_dir: &std::path::Path) -> PathBuf {
    match discover(start_dir) {
        Ok(discovered) => {
            warn_unknown_config_keys(&discovered);
            discovered.root
        }
        Err(_) => start_dir.to_path_buf(),
    }
}

/// Discover config or return a helpful error.
fn discover_or_error(
    start_dir: &std::path::Path,
    explicit_dir: bool,
) -> Result<adrs_core::DiscoveredConfig> {
    let discovered = match discover(start_dir) {
        Ok(discovered) => discovered,
        Err(e @ adrs_core::Error::AdrDirNotFound) => {
            return Err(e).context(if explicit_dir {
                "No ADR repository found in the specified directory. Run 'adrs init' first."
            } else {
                "No ADR repository found. Run 'adrs init' to create one, or use '-C' to specify a directory."
            });
        }
        Err(e) => return Err(e).context("Could not load the ADR configuration"),
    };

    if matches!(discovered.source, ConfigSource::Default)
        && !start_dir.join("doc/adr").exists()
        && !explicit_dir
    {
        anyhow::bail!(
            "No ADR repository found. Run 'adrs init' to create one, or use '-C' to specify a directory."
        );
    }

    warn_unknown_config_keys(&discovered);

    Ok(discovered)
}

/// Print a warning to stderr naming the config file and every key in it that
/// did not match a known field (see issue #363: an unrecognized key, such as
/// a typo in `warnings_as_errors`, was silently dropped with no diagnostic).
///
/// Does not affect the exit code -- the config still loads and the command
/// proceeds using its defaults for the unrecognized keys.
pub(crate) fn warn_unknown_config_keys(discovered: &adrs_core::DiscoveredConfig) {
    if discovered.shadowed_toml.is_some() {
        eprintln!("warning: {}", adrs_core::DUPLICATE_TOML_CONFIG_MESSAGE);
    }

    if discovered.unknown_keys.is_empty() {
        return;
    }

    let source = match &discovered.source {
        ConfigSource::Project(path) => path.display().to_string(),
        ConfigSource::Global(path) => format!("{} (global)", path.display()),
        ConfigSource::Environment => "the ADRS_CONFIG config file".to_string(),
        ConfigSource::Default => "the config".to_string(),
    };

    eprintln!(
        "warning: {source} has unrecognized key(s): {}",
        discovered.unknown_keys.join(", ")
    );
}
