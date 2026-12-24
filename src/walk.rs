//! Lists what a directory holds, without reading any file.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::fs::{self, FileType};
use std::io;
use std::path::{Path, PathBuf};

use globset::GlobSet;

use crate::error::Error;

// The components of a path relative to the root. Ordered component by component,
// so everything below a directory comes right after it.
pub(crate) type Key = Vec<OsString>;
pub(crate) type Nodes = BTreeMap<Key, Node>;

#[derive(Debug, PartialEq)]
pub(crate) enum Node {
    // A regular file, and where to read it.
    File(PathBuf),
    // A link that is not followed, and its target.
    Link(OsString),
    // A FIFO, socket or device.
    Special,
    // Could not be listed or examined.
    Failed(String),
}

struct Dir {
    path: PathBuf,
    key: Key,
}

// Every entry below `root` except directories themselves.
pub(crate) fn walk(root: &Path, exclude: Option<&GlobSet>) -> io::Result<Nodes> {
    let mut nodes = Nodes::new();
    let mut pending = vec![Dir {
        path: fs::canonicalize(root)?,
        key: Key::new(),
    }];
    while let Some(dir) = pending.pop() {
        let names = match list(&dir.path) {
            Ok(names) => names,
            Err(e) if dir.key.is_empty() => return Err(e),
            Err(e) => {
                nodes.insert(dir.key, failed(e));
                continue;
            }
        };
        for (name, file_type) in names {
            if is_internal(&name) {
                continue;
            }
            let path = dir.path.join(&name);
            let mut key = dir.key.clone();
            key.push(name);
            if exclude.is_some_and(|set| set.is_match(display(&key))) {
                continue;
            }
            let node = match file_type {
                Err(e) => failed(e),
                Ok(t) if t.is_dir() => {
                    pending.push(Dir { path, key });
                    continue;
                }
                Ok(t) if t.is_file() => Node::File(path),
                Ok(t) if t.is_symlink() => match fs::read_link(&path) {
                    Ok(target) => Node::Link(target.into_os_string()),
                    Err(e) => failed(e),
                },
                Ok(_) => Node::Special,
            };
            nodes.insert(key, node);
        }
    }
    Ok(nodes)
}

// The path as it is shown and matched: always with `/`.
pub(crate) fn display(key: &[OsString]) -> String {
    let parts: Vec<_> = key.iter().map(|part| part.to_string_lossy()).collect();
    parts.join("/")
}

// Sorted, because the order of `read_dir` is not fixed. The type is the entry's
// own: a link is never followed to find out.
fn list(dir: &Path) -> io::Result<Vec<(OsString, io::Result<FileType>)>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        names.push((entry.file_name(), entry.file_type()));
    }
    names.sort_by(|(a, _), (b, _)| a.cmp(b));
    Ok(names)
}

// Git's own data, and the versioned directories the kubelet mounts behind links.
fn is_internal(name: &OsStr) -> bool {
    name == ".git" || name.as_encoded_bytes().starts_with(b"..")
}

fn failed(e: io::Error) -> Node {
    Node::Failed(Error::Io(e).to_string())
}
