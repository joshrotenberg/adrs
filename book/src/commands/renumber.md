# renumber

Repair a duplicate or misassigned ADR number.

## Usage

```
adrs renumber [OPTIONS] <FROM> <TO>
```

## Arguments

| Argument | Description |
|----------|-------------|
| `FROM` | Current ADR number |
| `TO` | New ADR number |

## Options

| Option | Description |
|--------|-------------|
| `--dry-run` | Show what would change without writing anything |
| `--file <PATH>` | Select which ADR to move when more than one is numbered `FROM` |
| `--ng` | Has no effect: frontmatter is updated when the file already has it |
| `-C, --cwd <DIR>` | Working directory |
| `-h, --help` | Print help |

## Description

`renumber` moves one ADR to a new number and rewrites:

- the filename (`0003-use-cargo.md` becomes `0005-use-cargo.md`);
- the ADR's H1 heading and, in NextGen mode, its frontmatter `number`;
- every other ADR's reference to it: frontmatter `links[].target` and
  markdown links in the body, including the number in the link text.

The command refuses when `TO` is already taken, and keeps a symlinked ADR a
symlink and the file's permissions. Files outside the ADR directory that
mention the old filename are listed as a note and never rewritten.

### Duplicate numbers

Two branches merged together can leave two ADRs with the same number.
`adrs doctor` reports this as `ADR012`. Without `--file`, `renumber` refuses
and lists the candidates; with `--file`, it moves the one you name.

While another ADR still holds the old number, a reference by number alone is
ambiguous, so `renumber` leaves frontmatter `links[].target` entries that
point at it unchanged and says so in its output. Markdown links name the file
and are rewritten. Check the reported records and fix those targets by hand.

## Examples

### Preview a move

```sh
adrs renumber 2 5 --dry-run
```

Output:

```
Would rename doc/adr/0002-use-rust.md -> doc/adr/0005-use-rust.md
  Would update H1 heading to number 5

Would update 1 inbound reference(s):
  doc/adr/0003-use-cargo.md

Dry run - no files written
```

### Fix a duplicate number

```sh
adrs renumber 3 4 --file doc/adr/0003-use-cargo.md
```

## Related

- [doctor](./doctor.md) - Find duplicate numbers and gaps
- [link](./link.md) - Link two ADRs together
