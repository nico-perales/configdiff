# Changelog

All notable changes to this project are documented here. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres
to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Initial release.
- Semantic diff of TOML, YAML, JSON, INI, and dotenv (`.env`) via a common value
  model.
- Cross-format comparison (e.g. TOML against YAML).
- Type-aware diffing: distinguishes value changes from type changes.
- Array diffing strategies: `auto` (default), LCS, positional, and key-based
  matching. `auto` infers an identity field (`id`, `name`, `host`, …) for lists of
  objects and matches on it, so a reordered-and-edited element reports only the
  field that changed — with no `--array-key` configuration — and falls back to LCS
  when no such field fits.
- Ignore paths by glob, loose number comparison, and float tolerance.
- `--expand` to report each leaf of an added/removed subtree individually.
- `--fail-on <kind>` to gate the exit code on specific change kinds (for CI drift
  detection), while still printing every change.
- `pretty` (colored) and `json` output renderers.
- `diff(1)`-style exit codes (`0` equal, `1` differ, `2` error).
- Library API with an optional `cli` feature so library consumers avoid CLI deps.
- Exact float round-tripping when parsing JSON (`serde_json`'s `float_roundtrip`),
  so precise numeric values are never silently altered.
- Library: `parse_stream` and `parse_stream_auto` read every document of a YAML
  stream; `diff_streams` and `diff_documents_str` pair and compare them, returning
  a `SetDiff` that `render::pretty::render_set` and `render::json::render_set` print
  grouped by document.
- Multi-document YAML: when a file holds several documents, each Kubernetes
  resource is matched by kind, namespace and name, also across Kustomize hash
  suffixes and when only one side writes the namespace. Documents that are not
  resources are matched by their order among themselves, and a `kind: List` is
  replaced by its items. `--documents` forces this mode for single-document files.
- Directories: `configdiff old/ new/` matches files by relative path and compares
  each pair. Files in other formats are compared by content, Helm templates as text,
  and a broken file is reported (exit code `2`) without stopping the rest.
  `--exclude` skips paths by glob.
- Library: `diff_dirs` and `DirOptions` compare two directories. `Entry` has a
  `file`, `Status` gains `Opaque` and `Invalid`, `SetDiff::has_errors` tells whether
  the result is incomplete, and `render::pretty::render_errors` lists why.

### Fixed

- A `.nan` float now compares equal to itself, so diffing a document containing
  `NaN` against itself no longer reports a phantom change (`NaN` versus a real
  number is still a difference).
- Error messages no longer repeat their detail; TOML errors no longer carry a
  doubled prefix, and an invalid `--ignore` glob is reported once. Library: the
  parse, glob and I/O variants of `Error` no longer expose `source()` (the detail
  is in the message), and `Error::Glob` now displays the glob parser's own message.
- A UTF-8 byte-order mark at the start of a document is ignored. A JSON file with
  a BOM, or a YAML file with one before `---`, failed to parse, and in `.env` and
  INI files the BOM became part of the first key.
- A YAML file with one document followed by a stray `---` no longer fails to parse.
- `configdiff - -` is rejected instead of reading standard input twice and
  reporting a bogus difference.
- Summaries use the singular for a single element: `{1 key}`, `[1 item]`. Library:
  so does the `Display` of `Value`.
- The README said `*` in `--ignore` globs stays within one path segment; it has
  always matched `/` too. The documentation now says so, and tests pin the behavior.

### Security

- Bounded the diff recursion (depth limit) so pathologically deep input cannot
  overflow the stack; overly deep nodes report a single truncation marker.
- Capped the LCS array-diff matrix, falling back to positional comparison for very
  large arrays so two huge lists cannot exhaust memory.
- Inside a compared directory, links are followed only while they stay in it, and
  names and error messages are escaped, so neither can reach the network or
  manipulate the terminal.
- Added a `cargo audit` job to CI to catch dependency advisories.

[Unreleased]: https://github.com/nico-perales/configdiff/commits/main
