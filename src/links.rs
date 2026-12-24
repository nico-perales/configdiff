//! Follows links only while they stay inside the compared directory.
//!
//! Opening a path that leaves it could reach the network (a UNC path, `/net`), so
//! a target is worked out one component at a time and nothing outside is touched.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf, Prefix};

const MAX_HOPS: usize = 40;

// A compared directory. Absolute links may spell it either way: canonical, or as
// the user did, which differs when it goes through a link (`/tmp` on macOS) or a
// short name (`C:\Users\RUNNER~1`).
pub(crate) struct Root {
    pub(crate) canonical: PathBuf,
    given: PathBuf,
}

impl Root {
    pub(crate) fn new(path: &Path) -> io::Result<Self> {
        Ok(Root {
            canonical: fs::canonicalize(path)?,
            given: std::path::absolute(path)?,
        })
    }
}

#[derive(Debug, PartialEq)]
enum Step {
    Up,
    Down(OsString),
}

// Where a link inside the root leads, or None if it leaves the root, is broken or
// goes through too many links. An error means that it could not be found out, which
// must not pass for any of those. `link` must be in a directory already known to be
// inside, and what comes back is neither a link nor reached through one.
pub(crate) fn resolve(root: &Root, link: &Path) -> io::Result<Option<PathBuf>> {
    let (Some(dir), Some(name)) = (link.parent(), link.file_name()) else {
        return Ok(None);
    };
    let mut current = dir.to_path_buf();
    let mut pending = vec![Step::Down(name.to_owned())];
    let mut hops = 0;
    while let Some(step) = pending.pop() {
        let name = match step {
            Step::Up if current == root.canonical => return Ok(None),
            Step::Up => {
                current.pop();
                continue;
            }
            Step::Down(name) => name,
        };
        let next = current.join(name);
        let metadata = match fs::symlink_metadata(&next) {
            Ok(metadata) => metadata,
            Err(e) if is_missing(&e) => return Ok(None),
            Err(e) => return Err(e),
        };
        if !metadata.is_symlink() {
            current = next;
            continue;
        }
        hops += 1;
        if hops > MAX_HOPS {
            return Ok(None);
        }
        let Some((from_root, steps)) = target_parts(&fs::read_link(&next)?, root) else {
            return Ok(None);
        };
        if from_root {
            current.clone_from(&root.canonical);
        }
        pending.extend(steps.into_iter().rev());
    }
    Ok(Some(current))
}

// Nothing can exist there. Windows has its own error for a name that it does not
// allow, such as `a?b`.
fn is_missing(e: &io::Error) -> bool {
    const ERROR_INVALID_NAME: i32 = 123;
    matches!(
        e.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
    ) || (cfg!(windows) && e.raw_os_error() == Some(ERROR_INVALID_NAME))
}

// What identifies the target of a link that is not followed. A link into the root
// by its absolute path is the same link on both sides, although the text differs.
pub(crate) fn identity(target: PathBuf, root: &Root) -> OsString {
    let Some((true, steps)) = target_parts(&target, root) else {
        return target.into_os_string();
    };
    let mut path = OsString::new();
    for step in steps {
        path.push("/");
        match step {
            Step::Up => path.push(".."),
            Step::Down(name) => path.push(name),
        }
    }
    path
}

// The steps to a target, and whether they start at the root and not at the link's
// directory. None for an absolute target that is not under the root.
fn target_parts(target: &Path, root: &Root) -> Option<(bool, Vec<Step>)> {
    // `\dir` and `C:dir` are not absolute for Rust, but they leave the directory.
    let anchored = matches!(
        target.components().next(),
        Some(Component::Prefix(_) | Component::RootDir)
    );
    let rest: Vec<Component> = if anchored {
        [&root.canonical, &root.given]
            .into_iter()
            .find_map(|base| strip_base(target, base))?
    } else {
        target.components().collect()
    };
    let mut steps = Vec::with_capacity(rest.len());
    for component in rest {
        match component {
            Component::CurDir => {}
            Component::ParentDir => steps.push(Step::Up),
            Component::Normal(name) if is_plain(Path::new(name)) => {
                steps.push(Step::Down(name.to_owned()));
            }
            _ => return None,
        }
    }
    Some((anchored, steps))
}

fn strip_base<'a>(target: &'a Path, base: &Path) -> Option<Vec<Component<'a>>> {
    let mut rest = target.components();
    for expected in base.components() {
        if !same_component(rest.next()?, expected) {
            return None;
        }
    }
    Some(rest.collect())
}

// `C:` and `\\?\C:` are the same drive. Any other prefix may reach the network or
// a device, so it never counts as inside, not even if the root itself has it.
fn same_component(a: Component, b: Component) -> bool {
    let drive = |component| match component {
        Component::Prefix(prefix) => match prefix.kind() {
            Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => {
                Some(letter.to_ascii_uppercase())
            }
            _ => None,
        },
        _ => None,
    };
    match (a, b) {
        (Component::Prefix(_), _) => drive(a).is_some() && drive(a) == drive(b),
        _ => a == b,
    }
}

// Whether joining the name to a directory gives one of its entries. On Windows
// `c:x` would replace the directory instead.
fn is_plain(name: &Path) -> bool {
    let mut components = name.components();
    matches!(components.next(), Some(Component::Normal(only)) if only == name)
        && components.next().is_none()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(target: &str, root: &Root) -> Option<(bool, String)> {
        let (from_root, steps) = target_parts(Path::new(target), root)?;
        let names: Vec<String> = steps
            .into_iter()
            .map(|step| match step {
                Step::Up => "..".to_owned(),
                Step::Down(name) => name.into_string().expect("utf-8"),
            })
            .collect();
        Some((from_root, names.join("/")))
    }

    fn check(root: &Root, inside: &[&str], relative: &[(&str, &str)], outside: &[&str]) {
        for target in inside {
            assert_eq!(parts(target, root), Some((true, "a".into())), "{target}");
        }
        for (target, steps) in relative {
            assert_eq!(
                parts(target, root),
                Some((false, (*steps).into())),
                "{target}"
            );
        }
        for target in outside {
            assert_eq!(parts(target, root), None, "{target}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn only_targets_under_the_root_are_inside() {
        let root = Root {
            canonical: r"\\?\C:\long name\root".into(),
            given: r"C:\LONGNA~1\root".into(),
        };
        check(
            &root,
            &[
                r"C:\long name\root\a",
                r"\\?\C:\long name\root\a",
                r"c:\long name\root\a",
                r"C:/long name/root/a",
                r"C:\LONGNA~1\root\a",
            ],
            &[(r"..\a", "../a"), (r"a\.\b", "a/b"), ("a/b", "a/b")],
            &[
                r"C:\long name\root2\a",
                r"C:\long name",
                r"D:\long name\root\a",
                r"\long name\root\a",
                r"C:a",
                r"\\srv\share\x",
                "//srv/share/x",
                r"\\?\UNC\srv\share\x",
                r"\\.\pipe\x",
                r"\\?\Volume{1234}\x",
                // Joined to a directory, `c:b` would replace it.
                r"a\c:b",
                r"C:\long name\root\c:b",
                // Not a separator in a verbatim path, but one once joined.
                r"\\?\C:\long name\root\a/b",
            ],
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_network_root_does_not_make_network_targets_inside() {
        let root = Root {
            canonical: r"\\?\UNC\srv\share\root".into(),
            given: r"\\srv\share\root".into(),
        };
        check(
            &root,
            &[],
            &[("a", "a")],
            &[r"\\srv\share\root\a", r"\\?\UNC\srv\share\root\a"],
        );
    }

    #[cfg(unix)]
    #[test]
    fn only_targets_under_the_root_are_inside() {
        let root = Root {
            canonical: "/private/tmp/root".into(),
            given: "/tmp/root".into(),
        };
        check(
            &root,
            &["/private/tmp/root/a", "/tmp/root/a", "/tmp//root/./a"],
            &[("../a", "../a"), ("a/./b", "a/b")],
            &["/tmp/root2/a", "/tmp", "/", "/net/x", "/dev/stdin"],
        );
    }
}
