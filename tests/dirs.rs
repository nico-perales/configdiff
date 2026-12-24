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
}

#[test]
fn a_trailing_slash_in_exclude_never_hides_a_file() {
    let tree = Tree::new();
    tree.write("new/build.json", "{}")
        .write("new/build/a.json", "{}")
        .write("new/sub/b.json", "{}");
    link_dir(&tree, "new/build_link", "new/sub");
    for (pattern, left) in [
        ("*/", &["+ build.json"][..]),
        ("**/", &["+ build.json"]),
        ("build*/", &["+ build.json", "+ sub/b.json"]),
        (
            "build.json/",
            &[
                "+ build/a.json",
                "+ build.json",
                "+ build_link/b.json",
                "+ sub/b.json",
            ],
        ),
    ] {
        let set = tree
            .diff_with(&DiffOptions::default(), &excluding(&[pattern]))
            .unwrap();
        assert_eq!(outline(&set), left, "{pattern}");
    }
}

#[test]
fn an_invalid_exclude_pattern_is_an_error() {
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

/// Takes away the right to read a directory, and gives it back on drop.
struct Unreadable(PathBuf);

impl Unreadable {
    fn new(path: PathBuf) -> Self {
        let dir = Unreadable(path);
        dir.set_readable(false);
        dir
    }

    #[cfg(unix)]
    fn set_readable(&self, yes: bool) {
        use std::os::unix::fs::PermissionsExt;
        let mode = if yes { 0o755 } else { 0o000 };
        fs::set_permissions(&self.0, fs::Permissions::from_mode(mode)).expect("chmod");
    }

    #[cfg(windows)]
    fn set_readable(&self, yes: bool) {
        // S-1-1-0 is Everyone, whatever the language of the system.
        let change = if yes {
            ["/remove:d", "*S-1-1-0"]
        } else {
            ["/deny", "*S-1-1-0:(OI)(CI)(RX)"]
        };
        let out = std::process::Command::new("icacls")
            .arg(&self.0)
            .args(change)
            .output()
            .expect("run icacls");
        assert!(out.status.success(), "{out:?}");
    }

    // An administrator may read it all the same, and then there is nothing to test.
    fn is_effective(&self) -> bool {
        let effective = fs::read_dir(&self.0).is_err();
        if !effective {
            eprintln!("skipped: this user can read everything");
        }
        effective
    }
}

impl Drop for Unreadable {
    fn drop(&mut self) {
        self.set_readable(true);
    }
}

#[test]
fn an_unreadable_directory_hides_what_is_below() {
    let tree = Tree::new();
    tree.both("sub/a.json", "{}").both("z.json", "{}");
    let sub = Unreadable::new(tree.path("new/sub"));
    if sub.is_effective() {
        assert_eq!(tree.outline(), ["x sub old=false new=true"]);
    }
}

#[test]
fn a_link_that_cannot_be_examined_is_an_error() {
    let tree = Tree::new();
    tree.write("old/private/sub/a.json", r#"{"v":1}"#)
        .write("new/private/sub/a.json", r#"{"v":2}"#);
    link_dir(&tree, "old/link", "old/private/sub");
    link_dir(&tree, "new/link", "new/private/sub");
    let new = Unreadable::new(tree.path("new/private"));
    if !new.is_effective() {
        return;
    }
    assert_eq!(
        tree.outline(),
        ["x link old=false new=true", "x private old=false new=true"]
    );
    // Not even when neither side can be read: that is not "no differences".
    let _old = Unreadable::new(tree.path("old/private"));
    let set = tree
        .diff_with(&DiffOptions::default(), &excluding(&["private"]))
        .unwrap();
    assert_eq!(outline(&set), ["x link old=true new=true"]);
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

/// Links `link` to the directory `target`, both relative to the tree, by its
/// absolute path: a junction on Windows, which needs no privileges.
fn link_dir(tree: &Tree, link: &str, target: &str) {
    let (link, target) = (tree.path(link), tree.path(target));
    fs::create_dir_all(link.parent().unwrap()).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).expect("create symlink");
    #[cfg(windows)]
    {
        let out = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()
            .expect("run mklink");
        assert!(out.status.success(), "{out:?}");
    }
}

#[test]
fn a_link_inside_the_root_is_followed() {
    let tree = Tree::new();
    tree.write("old/sub/a.yaml", "a: 1")
        .write("new/sub/a.yaml", "a: 2");
    link_dir(&tree, "old/link", "old/sub");
    link_dir(&tree, "new/link", "new/sub");
    assert_eq!(tree.outline(), ["~ link/a.yaml", "~ sub/a.yaml"]);
}

#[test]
fn a_link_outside_the_root_is_opaque() {
    let tree = Tree::new();
    tree.write("elsewhere/secret.yaml", "a: 1")
        .write("other/x.yaml", "a: 1");
    link_dir(&tree, "old/same", "elsewhere");
    link_dir(&tree, "new/same", "elsewhere");
    link_dir(&tree, "old/moved", "elsewhere");
    link_dir(&tree, "new/moved", "other");
    link_dir(&tree, "new/fresh", "elsewhere");
    assert_eq!(
        tree.outline(),
        ["Added Symlink fresh", "Differs Symlink moved"]
    );
}

#[test]
fn a_broken_link_is_opaque() {
    let tree = Tree::new();
    fs::create_dir(tree.path("new/target")).unwrap();
    link_dir(&tree, "new/link", "new/target");
    fs::remove_dir(tree.path("new/target")).unwrap();
    assert_eq!(tree.outline(), ["Added Symlink link"]);
}

#[test]
fn a_link_cycle_is_opaque() {
    let tree = Tree::new();
    tree.write("new/sub/a.yaml", "a: 1");
    link_dir(&tree, "new/sub/to_root", "new");
    link_dir(&tree, "new/sub/to_self", "new/sub");
    assert_eq!(
        tree.outline(),
        [
            "+ sub/a.yaml",
            "Added Symlink sub/to_root",
            "Added Symlink sub/to_self"
        ]
    );
}

#[test]
fn equivalent_absolute_links_are_equal() {
    let tree = Tree::new();
    tree.both("sub/a.yaml", "a: 1");
    link_dir(&tree, "old/sub/up", "old");
    link_dir(&tree, "new/sub/up", "new");
    assert!(tree.diff().is_empty(), "got: {:?}", tree.outline());
}

#[test]
fn too_many_linked_directories_are_an_error() {
    // Two ways to each next directory, and no cycle: about a million paths.
    let tree = Tree::new();
    for i in 0..20 {
        fs::create_dir(tree.path(&format!("new/d{i:02}"))).unwrap();
    }
    for i in 0..19 {
        for name in ["a", "b"] {
            let next = format!("new/d{:02}", i + 1);
            link_dir(&tree, &format!("new/d{i:02}/{name}"), &next);
        }
    }
    let result = tree.diff_with(&DiffOptions::default(), &DirOptions::default());
    let message = result.expect_err("a limit").to_string();
    assert!(
        message
            .ends_with("more than 10,000 directories reached through links; exclude some of them"),
        "{message}"
    );
}

#[cfg(windows)]
#[test]
fn an_unc_symlink_is_never_opened() {
    let tree = Tree::new();
    let link = tree.path("new/x.yaml");
    // Creating a symlink needs a privilege that not every account has.
    if let Err(e) = std::os::windows::fs::symlink_file(r"\\127.0.0.1\nope\x.yaml", link) {
        assert_eq!(e.raw_os_error(), Some(1314), "{e}");
        eprintln!("skipped: this user cannot create symlinks");
        return;
    }
    assert_eq!(tree.outline(), ["Added Symlink x.yaml"]);
}

#[cfg(unix)]
mod symlinks {
    use std::os::unix::fs::symlink;

    use super::*;

    #[test]
    fn relative_targets_are_resolved_from_the_link() {
        let tree = Tree::new();
        tree.write("new/sub/a.yaml", "a: 1")
            .write("outside.yaml", "a: 1");
        for (link, target) in [
            ("in.yaml", "sub/a.yaml"),
            ("sub/up.yaml", "../sub/./a.yaml"),
            // The name of the link decides the format.
            ("plain", "sub/a.yaml"),
            // Leaves the root, even if only to come back.
            ("back.yaml", "../new/sub/a.yaml"),
            ("out.yaml", "../outside.yaml"),
            ("broken.yaml", "nowhere.yaml"),
            ("through_file.yaml", "sub/a.yaml/x"),
        ] {
            symlink(target, tree.path(&format!("new/{link}"))).unwrap();
        }
        assert_eq!(
            tree.outline(),
            [
                "Added Symlink back.yaml",
                "Added Symlink broken.yaml",
                "+ in.yaml",
                "Added Symlink out.yaml",
                "Added Bytes plain",
                "+ sub/a.yaml",
                "+ sub/up.yaml",
                "Added Symlink through_file.yaml",
            ]
        );
    }

    #[test]
    fn a_link_to_itself_or_a_long_chain_is_opaque() {
        let tree = Tree::new();
        symlink("b.yaml", tree.path("new/a.yaml")).unwrap();
        symlink("a.yaml", tree.path("new/b.yaml")).unwrap();
        // l00 goes through 41 links and l01 through 40.
        tree.write("new/l41.yaml", "a: 1");
        for i in 0..41 {
            let link = tree.path(&format!("new/l{i:02}.yaml"));
            symlink(format!("l{:02}.yaml", i + 1), link).unwrap();
        }
        let found = tree.outline();
        assert_eq!(
            found[..4],
            [
                "Added Symlink a.yaml",
                "Added Symlink b.yaml",
                "Added Symlink l00.yaml",
                "+ l01.yaml",
            ]
        );
        assert_eq!(found.len(), 44);
    }

    #[test]
    fn a_mounted_config_map_is_compared_by_content() {
        let tree = Tree::new();
        for (side, value) in [("old", 1), ("new", 2)] {
            tree.write(
                &format!("{side}/..2026_x/config.yaml"),
                format!("a: {value}"),
            );
            symlink("..2026_x", tree.path(&format!("{side}/..data"))).unwrap();
            let link = tree.path(&format!("{side}/config.yaml"));
            symlink("..data/config.yaml", link).unwrap();
        }
        assert_eq!(tree.outline(), ["~ config.yaml"]);
    }

    #[test]
    fn a_link_to_a_special_file_is_never_read() {
        let tree = Tree::new();
        symlink("/dev/zero", tree.path("new/zero.yaml")).unwrap();
        assert_eq!(tree.outline(), ["Added Symlink zero.yaml"]);
    }
}
