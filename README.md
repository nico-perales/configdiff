# configdiff

[![CI](https://github.com/nico-perales/configdiff/actions/workflows/ci.yml/badge.svg)](https://github.com/nico-perales/configdiff/actions/workflows/ci.yml)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#license)

**Semantic diff for config files.** Compares TOML, YAML, JSON, INI, and dotenv
(`.env`) by *value and structure*, not by text — so reordered keys and formatting
differences never show up as changes, and the differences that matter stand out.

**▶ Try it live in your browser:** https://nico-perales.github.io/configdiff-web/
(runs via WebAssembly — nothing is uploaded)

```text
$ configdiff old.toml new.yaml --array-key id
! port: integer 8080 -> string "8080"
~ server.host: "localhost" -> "0.0.0.0"
~ server.workers: 4 -> 8
+ server.timeout: 30
~ users[1].role: "viewer" -> "editor"

5 changes: +1  ~3  !1
```

## Why

`git diff` and `diff` compare text. For config files that produces noise: reorder
two keys, reindent a block, or convert `1` to `1.0`, and you get a diff full of
changes that don't change anything. Worse, a real change — a port that silently
became a string, a value dropped from a list — is buried in that noise.

`configdiff` parses each file into a common value model and compares *that*, so:

- **Reordered keys and formatting are invisible.** Only real differences appear.
- **It's cross-format.** Diff a `config.toml` against the `config.yaml` that
  replaced it — both become the same tree first.
- **It's type-aware.** `port = 8080` (integer) vs `port = "8080"` (string) is
  reported as a *type change* (`!`), not a value change. That class of bug —
  numbers that became strings — is exactly what text diff hides.
- **Arrays diff intelligently.** Inserting one element into a list doesn't cascade
  into "everything after it changed". Lists of objects are matched by an identity
  field **inferred automatically** (`id`, `name`, `host`, …), so a reordered-and-edited
  entry shows only the field that actually changed — no configuration needed.

## Install

From source (requires a Rust toolchain):

```bash
cargo install --path .
```

Or, once published:

```bash
cargo install configdiff
```

## Usage

```bash
configdiff <OLD> <NEW> [OPTIONS]
```

`OLD` and `NEW` are two files or [two directories](#directories). One of the files
can be `-` for standard input. The format is inferred from each file's extension
and can be overridden.

### Common examples

```bash
# Straightforward semantic diff
configdiff config.old.toml config.new.toml

# Cross-format: did the YAML rewrite preserve the TOML's meaning?
configdiff config.toml config.yaml

# Match list-of-tables by a key so edits diff field-by-field
configdiff a.yaml b.yaml --array-key id --array-key name

# Ignore volatile fields anywhere in the tree
configdiff a.json b.json --ignore '**/updated_at' --ignore 'metadata/*'

# Machine-readable output for tooling / CI
configdiff a.toml b.toml -o json

# Use in a script: exit code tells you if anything changed
configdiff a.toml b.toml --quiet && echo "no drift"

# CI drift gate: only fail the build on removals or type changes
configdiff baseline.toml deployed.toml --fail-on removed --fail-on type-changed

# Expand added/removed subtrees to see every leaf, not just "{3 keys}"
configdiff a.json b.json --expand

# Kubernetes manifests: what would this change in the cluster?
kustomize build . | configdiff deployed.yaml - --format yaml

# Two whole directories
configdiff config.old/ config.new/ --exclude '**/node_modules'
```

### Supported formats

| Format | Extensions | Notes |
| --- | --- | --- |
| JSON | `.json` | |
| TOML | `.toml` | Datetimes compare as RFC 3339 strings. |
| YAML | `.yaml`, `.yml` | |
| INI | `.ini` | `[section]` blocks become nested objects; all values are strings. |
| dotenv | `.env`, `.env.*` | Flat `KEY=VALUE` pairs; all values are strings. |

Because INI and dotenv have no types, their values are always strings — comparing
`.env`'s `PORT=8080` against JSON's `"port": 8080` reports a type change, which is
usually what you want.

### Multiple documents & Kubernetes

When a YAML file holds several documents, each one is compared with its
counterpart, wherever it is in the file:

```text
$ configdiff deployed.yaml rendered.yaml
~ Deployment default/web
    ~ spec.replicas: 2 -> 3
~ ConfigMap app-7h2k9mt8b4 -> ConfigMap app-b5d2g8m4kf
    ~ metadata.name: "app-7h2k9mt8b4" -> "app-b5d2g8m4kf"
    ~ data.LOG_LEVEL: "info" -> "debug"
- Service old
+ Service api

5 changes in 4 documents
```

- **Kubernetes resources** are matched by `kind`, `metadata.namespace` and
  `metadata.name`. `apiVersion` is left out, so an API upgrade shows as a change
  and not as a new resource.
- **A namespace written on one side only** still matches, as long as there is a
  single candidate.
- **Kustomize hash suffixes** on ConfigMaps and Secrets are seen through, with the
  same condition.
- **Any other document** is matched by its order among the documents that are not
  resources either.
- **`kind: List`** is replaced by its items.

With one document on each side the output is the plain one shown at the top. Use
`--documents` to match them as documents anyway: a `Deployment` against a
`Service` is then a removal and an addition, not a field-by-field comparison.

The output of `kustomize build` does not start with `---`, so its format cannot be
guessed from standard input: pass `--format yaml`.

### Directories

Files are matched by relative path. Each pair is compared like two files, streams
included:

```text
$ configdiff old new
~ Cargo.toml
    ~ package.version: "1.0.0" -> "1.1.0"
~ chart/deploy.yaml (template, compared as text; contents differ)
+ env/prod.json
~ k8s/app.yaml :: Deployment web
    ~ spec.replicas: 2 -> 3
- k8s/app.yaml :: Service old
~ run.sh (not a config format; contents differ)

6 changes in 5 files
```

- **Files in other formats** are compared byte by byte.
- **Helm templates** rarely parse. A file that does not, and contains `{{`, is
  compared as text. Render the chart first for a real diff.
- **A broken file does not stop the rest.** It is listed with `x`, the reason goes
  to standard error, and the exit code is `2`, even with `--exit-zero`.
- **`--exclude <GLOB>`** skips files and directories by relative path, with the same
  rules as [`--ignore`](#ignore-patterns). With a trailing `/` it matches directories
  only. `.gitignore` is not read.
- **`.git` and names starting with `..`** are always skipped.
- **Links are followed only while they stay inside the directory.** Any other link,
  Windows junctions included, is compared by its target and never opened.
- **`--format`** does not apply: each file's format comes from its name.

### Options

| Option | Description |
| --- | --- |
| `-f, --format <FMT>` | Force the format of both inputs (`json`, `toml`, `yaml`, `ini`, `env`). |
| `--old-format`, `--new-format` | Force one side's format (overrides `--format`). |
| `-o, --output <FMT>` | `pretty` (default) or `json`. |
| `--color <WHEN>` | `auto` (default), `always`, or `never`. Honors `NO_COLOR`. |
| `--ignore <GLOB>` | Ignore matching paths (repeatable). See below. |
| `--exclude <GLOB>` | Exclude files and directories by relative path (repeatable). Directories only. |
| `--documents` | Treat each input as a set of documents, even with one per side. |
| `--array <STRATEGY>` | `auto` (default), `lcs`, `positional`, or `keyed`. |
| `--array-key <KEY>` | Key field for matching array elements (repeatable). Implies `--array keyed`. |
| `--loose-numbers` | Treat `1` and `1.0` as equal. |
| `--float-tolerance <EPS>` | Consider floats within `EPS` equal. |
| `--expand` | Report each leaf of an added/removed subtree instead of summarizing it. |
| `--fail-on <KIND>` | Only exit non-zero on these change kinds (repeatable): `added`, `removed`, `changed`, `type-changed`. |
| `-q, --quiet` | No output; communicate only via the exit code. |
| `--exit-zero` | Exit `0` even when there are differences. Errors still exit `2`. |

### Exit codes

Like `diff(1)`:

| Code | Meaning |
| --- | --- |
| `0` | The inputs are semantically equal. |
| `1` | They differ. |
| `2` | An error occurred (bad input, unknown format, ...), or some file in a directory could not be compared. |

`--fail-on` narrows what counts as "differ" for the exit code (e.g. fail only on
removals), while still printing every change. A file that is not compared by value
counts as `added`, `removed` or `changed`. `--exit-zero` turns `1` into `0`; nothing
hides a `2`.

### Ignore patterns

Ignore globs are matched against a `/`-joined form of each path, where object keys
and array indices are segments — the node at `server.hosts[2].name` is matched as
`server/hosts/2/name`. Ignoring a node ignores everything under it.

`*` matches any run of characters, **including `/`**, so it can span segments:

- `**/updated_at` — every `updated_at` key at any depth
- `metadata/*` — everything under `metadata`, but not `metadata` itself being added
  or removed as a whole; use `metadata` for that
- `server/hosts/*/updated_at` — the `updated_at` of every host (and any deeper below
  one)

This is deliberate: Kubernetes label and annotation keys contain `/`
(`app.kubernetes.io/name`), and `metadata/annotations/*` must cover them. The
flip side is that a key containing `/` and a nested path look the same to a glob:
`a/b` matches both the key `"a/b"` and the key `b` inside `a`.

### Array strategies

- **`auto`** (default) — for lists whose elements are all objects, infers an
  identity field (`id`, `name`, `key`, `host`, … — the first that is present and
  unique across the list) and matches on it, so a reordered-and-edited element
  reports only the field that changed. Any other list, or one with no such field,
  falls back to `lcs`. No configuration needed.
- **`lcs`** — longest-common-subsequence matching. Detects inserted and
  removed elements without cascading. Best for scalar lists and lists where whole
  elements come and go. A scalar edited in place shows as a removal plus an
  addition (an LCS can't know it was an edit).
- **`positional`** — compares element `i` on the left with element `i` on the
  right. Simple and predictable, but one insertion shifts everything after it.
- **`keyed`** — matches array-of-table elements by one or more key fields
  (`--array-key`), so a reordered-and-edited entry diffs field-by-field. Elements
  without a usable key fall back to additions/removals.

## Library

`configdiff` is a library first; the CLI is a thin layer on top. Add it without
the CLI dependencies:

```toml
[dependencies]
configdiff = { git = "https://github.com/nico-perales/configdiff", default-features = false }
```

```rust
use configdiff::{diff, parse, DiffOptions, Format};

let old = parse(r#"{ "port": 8080, "debug": true }"#, Format::Json)?;
let new = parse("port = 9090\n", Format::Toml)?;

let d = diff(&old, &new, &DiffOptions::default());
for change in d.changes() {
    println!("{}: {:?}", change.path, change.kind);
}
# Ok::<(), configdiff::Error>(())
```

`diff_streams` compares the documents of two streams (read with `parse_stream`) and
`diff_dirs` two directories. Both return a `SetDiff`, for `render::pretty::render_set`
or `render::json::render_set`. After `diff_dirs`, check `SetDiff::has_errors`: some
file may not have been compared.

## How it works

```text
old ──▶ parse ──┐
                ├──▶ Value tree ──▶ diff engine ──▶ Diff ──▶ render (pretty | json)
new ──▶ parse ──┘
```

Every input is deserialized into one format-agnostic `Value` type (with ordered
object keys preserved), so the diff engine never has to care which format a
document came from. That single decision is what makes cross-format diffing,
type-awareness, and consistent output fall out naturally.

## Security & limits

`configdiff` reads only the inputs you give it and writes only to stdout/stderr —
no network, no telemetry. Still, if you point it at **untrusted** documents (e.g.
diffing config from an unknown source, or embedding the library in a service),
keep these bounds in mind:

- **Recursion is depth-limited.** Extremely deep input cannot overflow the stack;
  nodes past the limit report a single truncation marker instead of recursing.
- **Array diffing is memory-bounded.** Very large arrays skip the LCS matrix and
  fall back to positional comparison, so two huge lists cannot exhaust memory.
- **Parser depth for untrusted YAML/TOML** is governed by the underlying parser,
  not by `configdiff`. When processing untrusted input in a service, run it under
  an external resource limit (memory/CPU) as defense in depth.
- **Values are printed in full**, including secrets from `.env`/config files. A
  directory or a rendered chart often holds a Kubernetes `Secret`, whose base64 is
  not encryption. Do not pipe such a diff into logs you don't control.
- **Links never lead out of a compared directory**, so a hostile one cannot make
  `configdiff` open a network path or a device. The operating system may still use
  the network to read what you point it at: a network drive, or a OneDrive file that
  is only in the cloud.
- **At most 10,000 directories are followed through links** on each side. Past that
  the comparison stops with an error; exclude the directory that causes it.

Known limits when comparing documents and directories:

- Two resources with the same kind, namespace and name, even from different API
  groups, are matched in order. Moving or removing one of them reports more changes
  than there are.
- A resource that moves to another file is a removal plus an addition.
- The `metadata` of a `kind: List` itself is not compared once it is replaced by its
  items.
- A suffix that is not Kustomize's, or one on another `kind`, is part of the name.
- File names are case-sensitive, also on Windows and macOS. There, a link that spells
  the compared directory with different capitals counts as leaving it.
- Empty directories are not reported.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option. Unless you explicitly state otherwise, any contribution you
intentionally submit for inclusion shall be dual licensed as above, without any
additional terms or conditions.
