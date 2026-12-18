# config

Show the current configuration.

## Usage

```
adrs config [OPTIONS]
```

## Options

| Option | Description |
|--------|-------------|
| `--ng` | Use NextGen mode |
| `-C, --cwd <DIR>` | Working directory |
| `-h, --help` | Print help |

## Description

Displays the current configuration, including where it was loaded from.

## Examples

### Basic Usage

```sh
adrs config
```

Output:

```
Project root: /home/user/myproject
Config source: /home/user/myproject/adrs.toml
ADR directory: doc/adr
Full path: /home/user/myproject/doc/adr
Mode: Compatible
Default ADR status: accepted
```

### Without Initialization

```sh
adrs config
```

Output when no ADR repository is found:

```
Project root: /home/user/myproject
Config source: defaults
ADR directory: doc/adr
Full path: /home/user/myproject/doc/adr
Mode: Compatible
```

## Config Sources

`Config source` names where the configuration came from. Configuration is
searched in this order:

| Order | `Config source` shows | Description |
|-------|-----------------------|-------------|
| 1 | `environment variable` | The file named by `ADRS_CONFIG`, when it exists |
| 2 | the path of `adrs.toml`, `.adrs.toml` or `.adr-dir` | The first project file found walking up from the working directory. `adrs.toml` wins over `.adrs.toml` in the same directory |
| 3 | `<path> (global)` | `$XDG_CONFIG_HOME/adrs/config.toml` when `XDG_CONFIG_HOME` is set, else `~/.config/adrs/config.toml` (`%APPDATA%\adrs\config.toml` on Windows without `HOME`) |
| 4 | `defaults` | Built-in defaults |

`ADR_DIRECTORY`, when set, overrides the ADR directory from any source.

## Related

- [Configuration](../configuration.md) - Configuration options
- [init](./init.md) - Initialize a repository
