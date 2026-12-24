//! Comparing two directories, through the public API and a real file system.
//!
//! Only the standard library here, so the file can be type-checked for other
//! platforms without their dependencies.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use configdiff::{DiffOptions, DirOptions, Error, SetDiff, Status, diff_dirs, render};

/// A temporary directory holding `old/` and `new/`, removed on drop.
struct Tree(PathBuf);

impl Tree {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let base = std::env::temp_dir().join(format!("configdiff_dirs_{}_{n}", std::process::id()));
        fs::create_dir_all(base.join("old")).expect("create old");
        fs::create_dir_all(base.join("new")).expect("create new");
        Tree(base)
    }

    fn path(&self, relative: &str) -> PathBuf {
        relative.split('/').fold(self.0.clone(), |p, c| p.join(c))
    }

    fn write(&self, relative: &str, content: impl AsRef<[u8]>) -> &Self {
        let path = self.path(relative);
        fs::create_dir_all(path.parent().expect("parent")).expect("create parent");
        fs::write(path, content).expect("write file");
        self
    }

    fn both(&self, relative: &str, content: impl AsRef<[u8]>) -> &Self {
        self.write(&format!("old/{relative}"), &content);
        self.write(&format!("new/{relative}"), &content)
    }

    fn diff_with(&self, opts: &DiffOptions, dir_opts: &DirOptions) -> Result<SetDiff, Error> {
        diff_dirs(&self.path("old"), &self.path("new"), opts, dir_opts)
    }

    fn diff(&self) -> SetDiff {
        self.diff_with(&DiffOptions::default(), &DirOptions::default())
            .expect("comparable directories")
    }

    fn outline(&self) -> Vec<String> {
        outline(&self.diff())
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn outline(set: &SetDiff) -> Vec<String> {
    set.entries()
        .iter()
        .map(|entry| {
            let file = entry.file.as_deref().expect("a file");
            let name = match &entry.document {
                Some(document) => format!("{file} :: {document}"),
                None => file.to_owned(),
            };
            match &entry.status {
                Status::Added(_) => format!("+ {name}"),
                Status::Removed(_) => format!("- {name}"),
                Status::Modified(_) => format!("~ {name}"),
                Status::Opaque { change, kind } => format!("{change:?} {kind:?} {name}"),
                Status::Invalid { old, new } => {
                    format!("x {name} old={} new={}", old.is_some(), new.is_some())
                }
                _ => format!("? {name}"),
            }
        })
        .collect()
}

fn excluding(patterns: &[&str]) -> DirOptions {
    DirOptions::default()
        .exclude(patterns)
        .expect("valid patterns")
}

#[test]
fn identical_trees_have_no_differences() {
    let tree = Tree::new();
    tree.both("a.yaml", "a: 1\n")
        .both("sub/broken.yaml", "a: [1\n")
        .both("sub/logo.png", [0u8, 159, 146, 150]);
    assert!(tree.diff().is_empty(), "got: {:?}", tree.outline());
}

#[test]
fn files_are_paired_by_relative_path() {
    let tree = Tree::new();
    tree.write("old/a/x.json", r#"{"n":1}"#)
        .write("new/a/x.json", r#"{"n":2}"#)
        .write("old/a/gone.toml", "a = 1")
        .write("new/b/deep/fresh.ini", "[s]\na=1")
        .both("same.yaml", "a: 1");
    assert_eq!(
        tree.outline(),
        ["- a/gone.toml", "~ a/x.json", "+ b/deep/fresh.ini"]
    );
}

#[test]
fn unknown_formats_are_compared_by_bytes() {
    let tree = Tree::new();
    let long = vec![b'x'; 200_000];
    let mut last_byte = long.clone();
    last_byte[199_999] = b'y';
    tree.both("same.bin", &long)
        .write("old/last.bin", &long)
        .write("new/last.bin", &last_byte)
        .write("old/size.sh", "echo")
        .write("new/size.sh", "echo 1")
        .write("old/gone", "x")
        .write("new/fresh", "x");
    assert_eq!(
        tree.outline(),
        [
            "Added Bytes fresh",
            "Removed Bytes gone",
            "Differs Bytes last.bin",
            "Differs Bytes size.sh",
        ]
    );
}

#[test]
fn formatting_only_changes_are_not_differences() {
    let tree = Tree::new();
    tree.write("old/a.toml", "a = 1\nb = 2\n")
        .write("new/a.toml", "# comment\nb   = 2\na = 1\n");
    assert!(tree.diff().is_empty(), "got: {:?}", tree.outline());
}

const TWO: &str = "kind: A\nmetadata: {name: x}\nv: 1\n---\nkind: B\nmetadata: {name: y}\n";

#[test]
fn streams_inside_a_directory_are_paired() {
    let tree = Tree::new();
    tree.write("old/app.yaml", TWO)
        .write(
            "new/app.yaml",
            "kind: B\nmetadata: {name: y}\n---\nkind: A\nmetadata: {name: x}\nv: 2\n",
        )
        .write("new/more.yaml", TWO)
        .write("old/one.yaml", "kind: A\nmetadata: {name: x}\nv: 1\n")
        .write("new/one.yaml", "kind: A\nmetadata: {name: x}\nv: 2\n");
    assert_eq!(
        tree.outline(),
        [
            "~ app.yaml :: A x",
            "+ more.yaml :: A x",
            "+ more.yaml :: B y",
            // One document per side needs no label.
            "~ one.yaml",
        ]
    );
}

#[test]
fn a_file_on_one_side_is_always_reported() {
    let empty_list = "kind: List\nitems: []\n";
    let tree = Tree::new();
    tree.write("new/empty.yaml", "")
        .write("old/list.yaml", empty_list)
        .write("new/lists.yaml", format!("{empty_list}---\n{empty_list}"));
    assert_eq!(
        tree.outline(),
        ["+ empty.yaml", "- list.yaml", "+ lists.yaml"]
    );
}

#[test]
fn broken_files_are_reported_and_the_rest_continues() {
    let tree = Tree::new();
    tree.write("old/a.yaml", "a: 1\n")
        .write("new/a.yaml", "a: [1\n")
        .write("old/b.json", "{")
        .write("new/b.json", "[")
        .write("old/c.toml", "a = 1")
        .write("new/c.toml", b"a = \"\xff\"")
        .write("new/d.json", "{")
        .write("old/z.yaml", "a: 1\n")
        .write("new/z.yaml", "a: 2\n");
    let set = tree.diff();
    assert_eq!(
        outline(&set),
        [
            "x a.yaml old=false new=true",
            "x b.json old=true new=true",
            "x c.toml old=false new=true",
            "x d.json old=false new=true",
            "~ z.yaml",
        ]
    );
    assert!(set.has_errors());
    let errors = render::pretty::render_errors(&set);
    assert!(
        errors[0].starts_with("a.yaml (new): YAML parse error: "),
        "{errors:?}"
    );
    assert!(
        errors[3].starts_with("c.toml (new): not valid UTF-8: "),
        "{errors:?}"
    );
}

#[test]
fn templates_are_compared_as_text() {
    let template = "a: {{ .Values.a }}\n{{- if x }}\n";
    let tree = Tree::new();
    tree.write("old/both.yaml", template)
        .write("new/both.yaml", format!("{template}b: 1\n"))
        .write("old/one.yaml", "a: 1\n")
        .write("new/one.yaml", template)
        .write("new/fresh.yaml", template)
        .write("old/mixed.yaml", template)
        .write("new/mixed.yaml", "a: [1\n");
    assert_eq!(
        tree.outline(),
        [
            "Differs Template both.yaml",
            "Added Template fresh.yaml",
            "x mixed.yaml old=true new=true",
            "Differs Template one.yaml",
        ]
    );
}

#[test]
fn internal_entries_are_skipped() {
    let tree = Tree::new();
    tree.write("new/.git/config.yaml", "a: 1")
        .write("new/sub/.git", "gitdir: elsewhere")
        .write("new/..data/a.yaml", "a: 1")
        .write("new/.gitignore", "target")
        .write("new/.env", "A=1");
    assert_eq!(tree.outline(), ["+ .env", "Added Bytes .gitignore"]);
}

#[test]
fn excluded_paths_are_not_walked() {
    let tree = Tree::new();
    tree.write("new/node_modules/a.json", "{")
        .write("new/web/node_modules/a.json", "{")
        .write("new/Cargo.lock", "x")
        .write("new/web/yarn.lock", "x")
        .write("new/web/a.json", "{}");
    let set = tree
        .diff_with(
            &DiffOptions::default(),
            &excluding(&["**/node_modules", "*.lock"]),
        )
        .unwrap();
    assert_eq!(outline(&set), ["+ web/a.json"]);
}

#[test]
fn a_trailing_slash_in_exclude_is_accepted() {
    let tree = Tree::new();
    tree.write("new/docs/a.json", "{}")
        .write("new/keep.json", "{}");
    for pattern in ["docs", "docs/", "./docs", "./docs/"] {
        let set = tree
            .diff_with(&DiffOptions::default(), &excluding(&[pattern]))
            .unwrap();
        assert_eq!(outline(&set), ["+ keep.json"], "{pattern}");
    }
    let invalid = DirOptions::default().exclude(["a{"]);
    assert!(matches!(invalid, Err(Error::Glob(_))));
}

#[test]
fn a_file_against_a_directory_is_a_removal_and_additions() {
    let tree = Tree::new();
    tree.write("old/conf.json", "{}")
        .write("new/conf.json/a.json", "{}")
        .write("new/conf.json/b.json", "{}");
    assert_eq!(
        tree.outline(),
        ["- conf.json", "+ conf.json/a.json", "+ conf.json/b.json"]
    );
}

#[test]
fn ignore_and_expand_apply_to_every_file() {
    let tree = Tree::new();
    tree.write("old/a.json", r#"{"v":1}"#)
        .write("new/a.json", r#"{"v":2}"#)
        .write("new/b.json", r#"{"v":1,"w":{"x":2}}"#);
    let opts = DiffOptions::default().expand(true).ignore(["v"]).unwrap();
    let set = tree.diff_with(&opts, &DirOptions::default()).unwrap();
    assert_eq!(
        render::pretty::render_set(&set, false),
        "+ b.json\n    + w.x: 2\n\n1 change in 1 file\n"
    );
}

#[test]
fn a_missing_root_is_an_error() {
    let tree = Tree::new();
    let missing = tree.path("nowhere");
    for (old, new) in [
        (missing.clone(), tree.path("new")),
        (tree.path("old"), missing.clone()),
    ] {
        let result = diff_dirs(&old, &new, &DiffOptions::default(), &DirOptions::default());
        let Err(Error::Directory(path, _)) = &result else {
            panic!("got: {result:?}");
        };
        assert_eq!(Path::new(path), missing);
    }
}

#[cfg(unix)]
#[test]
fn an_unreadable_directory_hides_what_is_below() {
    use std::os::unix::fs::PermissionsExt;

    let tree = Tree::new();
    tree.both("sub/a.json", "{}").both("z.json", "{}");
    let sub = tree.path("new/sub");
    fs::set_permissions(&sub, fs::Permissions::from_mode(0o000)).unwrap();
    let skipped = fs::read_dir(&sub).is_ok();
    let found = tree.outline();
    fs::set_permissions(&sub, fs::Permissions::from_mode(0o755)).unwrap();
    if skipped {
        eprintln!("skipped: this user can read everything");
        return;
    }
    assert_eq!(found, ["x sub old=false new=true"]);
}

#[cfg(unix)]
#[test]
fn special_files_are_never_read() {
    let tree = Tree::new();
    for path in ["old/both.yaml", "new/both.yaml", "new/fresh.yaml"] {
        let status = std::process::Command::new("mkfifo")
            .arg(tree.path(path))
            .status()
            .expect("run mkfifo");
        assert!(status.success());
    }
    assert_eq!(tree.outline(), ["Added Special fresh.yaml"]);
}
