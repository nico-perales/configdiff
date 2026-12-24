//! Lists what a directory holds, without reading any file.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::fs::{self, FileType};
use std::io;
use std::path::{Path, PathBuf};

use globset::GlobSet;

use crate::error::Error;
use crate::links::{Root, identity, resolve};

// Per side. A few dozen links that cross each other can lead to billions of paths
// without a single cycle; pnpm lays out `node_modules` like that.
const MAX_LINKED_DIRS: usize = 10_000;

// The components of a path relative to the root. Ordered component by component,
// so everything below a directory comes right after it.
pub(crate) type Key = Vec<OsString>;
pub(crate) type Nodes = BTreeMap<Key, Node>;

#[derive(Debug, PartialEq)]
pub(crate) enum Node {
    // A regular file, and where to read it. Never a link, nor reached through one.
    File(PathBuf),
    // A link that is not followed, and its target.
    Link(OsString),
    // A FIFO, socket or device.
    Special,
    // Could not be listed or examined.
    Failed(String),
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Exclude {
    pub(crate) any: Option<GlobSet>,
    // Patterns written with a trailing separator: only for directories, so that
    // `*/` does not hide a file.
    pub(crate) dirs: Option<GlobSet>,
}

struct Dir {
    path: PathBuf,
    key: Key,
    // Index of the directory it was found in.
    parent: Option<usize>,
    // Whether a link was followed on the way here.
    linked: bool,
}

// Every entry below `root` except directories themselves.
pub(crate) fn walk(root: &Path, exclude: &Exclude) -> io::Result<Nodes> {
    let root = Root::new(root)?;
    let mut nodes = Nodes::new();
    let mut linked_dirs = 0;
    let mut dirs = vec![Dir {
        path: root.canonical.clone(),
        key: Key::new(),
        parent: None,
        linked: false,
    }];
    let mut next = 0;
    while next < dirs.len() {
        let current = next;
        next += 1;
        let (dir, dir_key) = (dirs[current].path.clone(), dirs[current].key.clone());
        let names = match list(&dir) {
            Ok(names) => names,
            Err(e) if dir_key.is_empty() => return Err(e),
            Err(e) => {
                nodes.insert(dir_key, failed(e));
                continue;
            }
        };
        for (name, file_type) in names {
            if is_internal(&name) {
                continue;
            }
            let path = dir.join(&name);
            let mut key = dir_key.clone();
            key.push(name);
            let excluded_by =
                |set: &Option<GlobSet>| set.as_ref().is_some_and(|s| s.is_match(display(&key)));
            if excluded_by(&exclude.any) {
                continue;
            }
            let found = match file_type {
                Ok(t) if t.is_symlink() => follow(&root, &path, &dirs, current),
                Ok(t) => Ok(Found::new(path, t, dirs[current].linked)),
                Err(e) => Err(e),
            };
            match found {
                Ok(Found::Node(node)) => {
                    nodes.insert(key, node);
                }
                Err(e) => {
                    nodes.insert(key, failed(e));
                }
                Ok(Found::Dir { .. }) if excluded_by(&exclude.dirs) => {}
                Ok(Found::Dir { path, linked }) => {
                    linked_dirs += usize::from(linked);
                    if linked_dirs > MAX_LINKED_DIRS {
                        return Err(io::Error::other(
                            "more than 10,000 directories reached through links; \
                             exclude some of them",
                        ));
                    }
                    dirs.push(Dir {
                        path,
                        key,
                        parent: Some(current),
                        linked,
                    });
                }
            }
        }
    }
    Ok(nodes)
}

enum Found {
    Dir { path: PathBuf, linked: bool },
    Node(Node),
}

impl Found {
    fn new(path: PathBuf, file_type: FileType, linked: bool) -> Self {
        if file_type.is_dir() {
            Found::Dir { path, linked }
        } else if file_type.is_file() {
            Found::Node(Node::File(path))
        } else {
            Found::Node(Node::Special)
        }
    }
}

// Follows a link only if it stays inside the root and does not lead back to one of
// the directories it was found through.
fn follow(root: &Root, link: &Path, dirs: &[Dir], current: usize) -> io::Result<Found> {
    let target = fs::read_link(link)?;
    if let Some(path) = resolve(root, link)? {
        let file_type = fs::symlink_metadata(&path)?.file_type();
        if !(file_type.is_dir() && is_open(dirs, current, &path)) {
            return Ok(Found::new(path, file_type, true));
        }
    }
    Ok(Found::Node(Node::Link(identity(target, root))))
}

fn is_open(dirs: &[Dir], current: usize, path: &Path) -> bool {
    std::iter::successors(Some(&dirs[current]), |dir| dir.parent.map(|i| &dirs[i]))
        .any(|dir| dir.path == path)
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
