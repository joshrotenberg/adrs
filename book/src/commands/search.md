# search

Search ADRs for matching content.

## Usage

```
adrs search [OPTIONS] <QUERY>
```

## Arguments

| Argument | Description |
|----------|-------------|
| `<QUERY>` | Search query text |

## Options

| Option | Description |
|--------|-------------|
| `-t, --title` | Search titles only |
| `-s, --status <STATUS>` | Filter by status (built-in, or a custom status used in the repository; anything else is refused) |
| `-c, --case-sensitive` | Case-sensitive search |

## Examples

```sh
# Search all content for 'postgres'
adrs search postgres

# Search titles only
adrs search -t database

# Search accepted ADRs for 'auth'
adrs search --status accepted auth

# Case-sensitive search
adrs search -c PostgreSQL
```

## Output

Prints each matching ADR as `<number>. <title>`, followed by a blank line.

```
$ adrs search postgres
2. Use PostgreSQL

```

## Tips

- Search is case-insensitive by default
- Searches the title, every body section (MADR's Considered Options too),
  tags and people (decision makers, consulted, informed) unless `-t` is used
- A query of several words matches ADRs that contain every word, anywhere:
  `adrs search kafka retention` finds an ADR with Kafka in its title and
  retention in its decision
- Combine with `--status` to narrow results
