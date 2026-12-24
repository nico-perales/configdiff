//! Compares two directories, file by file.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;

use crate::diff::{diff, whole_added, whole_removed};
use crate::documents::{diff_streams, has_several};
use crate::error::Error;
use crate::options::{DiffOptions, compile_globs};
use crate::parse::{Format, parse_stream};
use crate::set::{Entry, OpaqueChange, OpaqueKind, SetDiff, Status};
use crate::value::Value;
use crate::walk::{Exclude, Key, Node, Nodes, display, walk};

#[derive(Debug, Clone, Default)]
pub struct DirOptions {
    exclude: Exclude,
}

impl DirOptions {
    // Compiles exclude globs; patterns match the `/`-joined path relative to each
    // root. A leading `./` is dropped, and a trailing `/` matches directories only.
    pub fn exclude<I, S>(mut self, patterns: I) -> Result<Self, Error>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let (mut any, mut dirs) = (Vec::new(), Vec::new());
        for pattern in patterns {
            let pattern = pattern.as_ref();
            let trimmed = pattern.trim_end_matches(is_separator);
            let list = if trimmed == pattern {
                &mut any
            } else {
                &mut dirs
            };
            list.push(strip_current_dir(trimmed).to_owned());
        }
        self.exclude = Exclude {
            any: compile_globs(any)?,
            dirs: compile_globs(dirs)?,
        };
        Ok(self)
    }
}

fn is_separator(c: char) -> bool {
    c == '/' || (cfg!(windows) && c == '\\')
}

fn strip_current_dir(pattern: &str) -> &str {
    match pattern.strip_prefix('.') {
        Some(rest) if rest.starts_with(is_separator) => rest.trim_start_matches(is_separator),
        _ => pattern,
    }
}

// Pairs the files of two directories by relative path and diffs each pair. A file
// that cannot be compared becomes an `Invalid` entry and the rest goes on.
pub fn diff_dirs(
    old: &Path,
    new: &Path,
    opts: &DiffOptions,
    dir_opts: &DirOptions,
) -> Result<SetDiff, Error> {
    let nodes = |root: &Path| {
        walk(root, &dir_opts.exclude).map_err(|e| Error::Directory(root.display().to_string(), e))
    };
    Ok(diff_nodes(&nodes(old)?, &nodes(new)?, opts))
}

fn diff_nodes(old: &Nodes, new: &Nodes, opts: &DiffOptions) -> SetDiff {
    let mut entries = Vec::new();
    let mut unknown: Option<&Key> = None;
    let keys: BTreeSet<&Key> = old.keys().chain(new.keys()).collect();
    for key in keys {
        // What is below a directory that could not be listed is not known, so it
        // must not show up as added or removed.
        if unknown.is_some_and(|dir| key.starts_with(dir)) {
            continue;
        }
        let pair = (old.get(key), new.get(key));
        if matches!(
            pair,
            (Some(Node::Failed(_)), _) | (_, Some(Node::Failed(_)))
        ) {
            unknown = Some(key);
        }
        let file = display(key);
        let format = key.last().and_then(|name| Format::from_path(name.as_ref()));
        for mut entry in diff_pair(pair, format, opts) {
            entry.file = Some(file.clone());
            entries.push(entry);
        }
    }
    SetDiff { entries }
}

#[derive(Clone, Copy)]
enum Side {
    Old,
    New,
}

fn diff_pair(
    pair: (Option<&Node>, Option<&Node>),
    format: Option<Format>,
    opts: &DiffOptions,
) -> Vec<Entry> {
    let failure = |node: Option<&Node>| match node {
        Some(Node::Failed(message)) => Some(message.clone()),
        _ => None,
    };
    let differs = |kind| Status::Opaque {
        change: OpaqueChange::Differs,
        kind,
    };
    match pair {
        (Some(Node::Failed(_)), _) | (_, Some(Node::Failed(_))) => one(Status::Invalid {
            old: failure(pair.0),
            new: failure(pair.1),
        }),
        (Some(Node::File(old)), Some(Node::File(new))) => match format {
            Some(format) => diff_files(old, new, format, opts),
            None => match same_bytes(old, new) {
                Ok(true) => Vec::new(),
                Ok(false) => one(differs(OpaqueKind::Bytes)),
                Err(status) => one(status),
            },
        },
        (Some(Node::Link(old)), Some(Node::Link(new))) if old == new => Vec::new(),
        (Some(Node::Link(_)), Some(Node::Link(_))) => one(differs(OpaqueKind::Symlink)),
        (Some(Node::Special), Some(Node::Special)) => Vec::new(),
        // Only on one side, or not the same type of entry on both.
        (old, new) => {
            let mut entries = Vec::new();
            for (node, side) in [(old, Side::Old), (new, Side::New)] {
                if let Some(node) = node {
                    entries.extend(diff_lone(node, side, format, opts));
                }
            }
            entries
        }
    }
}

fn one(status: Status) -> Vec<Entry> {
    vec![Entry {
        file: None,
        document: None,
        old_document: None,
        status,
    }]
}

// A config file on both sides.
fn diff_files(old: &Path, new: &Path, format: Format, opts: &DiffOptions) -> Vec<Entry> {
    let (old, new) = match both(fs::read(old), fs::read(new)) {
        Ok(contents) => contents,
        Err(status) => return one(status),
    };
    if old == new {
        return Vec::new();
    }
    match (load(old, format), load(new, format)) {
        (Ok(old), Ok(new)) => {
            if has_several(&old) || has_several(&new) {
                return diff_streams(&old, &new, opts).entries;
            }
            let changes = diff(only_document(&old), only_document(&new), opts);
            if changes.is_empty() {
                return Vec::new();
            }
            one(Status::Modified(changes))
        }
        (old, new) => broken(old.err(), new.err(), OpaqueChange::Differs),
    }
}

// An entry that exists on one side only.
fn diff_lone(node: &Node, side: Side, format: Option<Format>, opts: &DiffOptions) -> Vec<Entry> {
    let change = match side {
        Side::Old => OpaqueChange::Removed,
        Side::New => OpaqueChange::Added,
    };
    let invalid = |message| {
        one(match side {
            Side::Old => Status::Invalid {
                old: Some(message),
                new: None,
            },
            Side::New => Status::Invalid {
                old: None,
                new: Some(message),
            },
        })
    };
    let opaque = |kind| one(Status::Opaque { change, kind });
    let path = match node {
        Node::File(path) => path,
        Node::Link(_) => return opaque(OpaqueKind::Symlink),
        Node::Special => return opaque(OpaqueKind::Special),
        Node::Failed(message) => return invalid(message.clone()),
    };
    let Some(format) = format else {
        return opaque(OpaqueKind::Bytes);
    };
    let documents = match fs::read(path) {
        Ok(content) => load(content, format),
        Err(e) => return invalid(Error::Io(e).to_string()),
    };
    match (documents, side) {
        (Ok(documents), Side::Old) if has_several(&documents) => {
            diff_streams(&documents, &[], opts).entries
        }
        (Ok(documents), Side::New) if has_several(&documents) => {
            diff_streams(&[], &documents, opts).entries
        }
        (Ok(documents), Side::Old) => lone_document(Status::Removed(whole_removed(
            only_document(&documents),
            opts,
        ))),
        (Ok(documents), Side::New) => {
            lone_document(Status::Added(whole_added(only_document(&documents), opts)))
        }
        (Err(e), Side::Old) => broken(Some(e), None, change),
        (Err(e), Side::New) => broken(None, Some(e), change),
    }
}

// Nothing is left when every leaf of an expanded document is ignored.
fn lone_document(status: Status) -> Vec<Entry> {
    if status.changes().is_empty() {
        return Vec::new();
    }
    one(status)
}

fn only_document(stream: &[Value]) -> &Value {
    stream
        .iter()
        .find(|v| **v != Value::Null)
        .unwrap_or(&Value::Null)
}

struct Unparsed {
    message: String,
    // Holds `{{`, so it is probably a Helm template and not a broken file.
    template: bool,
}

fn load(content: Vec<u8>, format: Format) -> Result<Vec<Value>, Unparsed> {
    let template = content.windows(2).any(|pair| pair == b"{{");
    let fail = |message| Unparsed { message, template };
    let text = String::from_utf8(content)
        .map_err(|e| fail(format!("not valid UTF-8: {}", e.utf8_error())))?;
    parse_stream(&text, format).map_err(|e| fail(e.to_string()))
}

// At least one side did not parse. Templates are not expected to.
fn broken(old: Option<Unparsed>, new: Option<Unparsed>, change: OpaqueChange) -> Vec<Entry> {
    if [&old, &new].into_iter().flatten().all(|side| side.template) {
        return one(Status::Opaque {
            change,
            kind: OpaqueKind::Template,
        });
    }
    one(Status::Invalid {
        old: old.map(|side| side.message),
        new: new.map(|side| side.message),
    })
}

fn both<T>(old: io::Result<T>, new: io::Result<T>) -> Result<(T, T), Status> {
    match (old, new) {
        (Ok(old), Ok(new)) => Ok((old, new)),
        (old, new) => {
            let message = |e: io::Error| Error::Io(e).to_string();
            Err(Status::Invalid {
                old: old.err().map(message),
                new: new.err().map(message),
            })
        }
    }
}

// Block by block, so a large file is never held in memory.
fn same_bytes(old: &Path, new: &Path) -> Result<bool, Status> {
    let (mut old, mut new) = both(File::open(old), File::open(new))?;
    let (old_meta, new_meta) = both(old.metadata(), new.metadata())?;
    if old_meta.len() != new_meta.len() {
        return Ok(false);
    }
    loop {
        let (a, b) = both(next_block(&mut old), next_block(&mut new))?;
        if a != b {
            return Ok(false);
        }
        if a.is_empty() {
            return Ok(true);
        }
    }
}

fn next_block(file: &mut File) -> io::Result<Vec<u8>> {
    const BLOCK: u16 = u16::MAX;
    let mut block = Vec::with_capacity(BLOCK.into());
    file.take(BLOCK.into()).read_to_end(&mut block)?;
    Ok(block)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nodes(list: Vec<(&str, Node)>) -> Nodes {
        list.into_iter()
            .map(|(path, node)| (path.split('/').map(Into::into).collect(), node))
            .collect()
    }

    fn files(old: Vec<(&str, Node)>, new: Vec<(&str, Node)>) -> Vec<String> {
        diff_nodes(&nodes(old), &nodes(new), &DiffOptions::default())
            .entries
            .into_iter()
            .map(|e| format!("{} {:?}", e.file.unwrap_or_default(), e.status))
            .collect()
    }

    #[test]
    fn what_is_below_an_unlisted_directory_is_not_reported() {
        let failed = || Node::Failed("denied".into());
        assert_eq!(
            files(
                vec![("sub", failed()), ("sub-b", Node::Special)],
                vec![
                    ("sub/a", Node::Special),
                    ("sub/b/c", Node::Special),
                    ("sub-b", Node::Special),
                    ("sub2", Node::Special),
                ],
            ),
            [
                r#"sub Invalid { old: Some("denied"), new: None }"#,
                "sub2 Opaque { change: Added, kind: Special }",
            ]
        );
        // The other way round, and with a file of the same name.
        assert_eq!(
            files(vec![("sub/a", Node::Special)], vec![("sub", failed())],),
            [r#"sub Invalid { old: None, new: Some("denied") }"#]
        );
    }

    #[test]
    fn links_are_compared_by_target_and_never_against_files() {
        let link = |target: &str| Node::Link(target.into());
        assert_eq!(
            files(
                vec![("a", link("x")), ("b", link("x")), ("c", link("x"))],
                vec![("a", link("x")), ("b", link("y")), ("c", Node::Special)],
            ),
            [
                "b Opaque { change: Differs, kind: Symlink }",
                "c Opaque { change: Removed, kind: Symlink }",
                "c Opaque { change: Added, kind: Special }",
            ]
        );
    }
}
