//! End-to-end tests for the `configdiff` binary, covering exit codes and I/O.
//!
//! Cargo exposes the built binary's path via the `CARGO_BIN_EXE_<name>` env var,
//! so these run against the real executable with no extra dependencies.

use std::io::Write;
use std::process::{Command, Stdio};

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_configdiff"))
}

/// Writes `content` to a uniquely named temp file with the given extension and
/// returns its path.
fn temp_file(name: &str, content: &str) -> std::path::PathBuf {
    let mut path = std::env::temp_dir();
    path.push(format!("configdiff_test_{}_{name}", std::process::id()));
    std::fs::write(&path, content).expect("write temp file");
    path
}

#[test]
fn exit_zero_when_equal() {
    let a = temp_file("eq_a.json", r#"{"a":1,"b":2}"#);
    let b = temp_file("eq_b.json", r#"{"b":2,"a":1}"#);
    let status = bin()
        .arg(&a)
        .arg(&b)
        .arg("--color")
        .arg("never")
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(0));
}

#[test]
fn exit_one_when_different() {
    let a = temp_file("df_a.json", r#"{"a":1}"#);
    let b = temp_file("df_b.json", r#"{"a":2}"#);
    let status = bin()
        .arg(&a)
        .arg(&b)
        .arg("--color")
        .arg("never")
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(1));
}

#[test]
fn exit_two_on_parse_error() {
    let a = temp_file("er_a.json", "{ not valid");
    let b = temp_file("er_b.json", "{}");
    let out = bin()
        .arg(&a)
        .arg(&b)
        .arg("--format")
        .arg("json")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("configdiff:"));
}

#[test]
fn exit_zero_flag_forces_success_despite_changes() {
    let a = temp_file("ez_a.json", r#"{"a":1}"#);
    let b = temp_file("ez_b.json", r#"{"a":2}"#);
    let status = bin()
        .arg(&a)
        .arg(&b)
        .arg("--exit-zero")
        .arg("--quiet")
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(0));
}

#[test]
fn quiet_suppresses_output() {
    let a = temp_file("q_a.json", r#"{"a":1}"#);
    let b = temp_file("q_b.json", r#"{"a":2}"#);
    let out = bin().arg(&a).arg(&b).arg("--quiet").output().unwrap();
    assert!(out.stdout.is_empty());
    assert_eq!(out.status.code(), Some(1));
}

#[test]
fn reads_new_document_from_stdin() {
    let a = temp_file("si_a.toml", "port = 8080\n");
    let mut child = bin()
        .arg(&a)
        .arg("-")
        .arg("--format")
        .arg("toml")
        .arg("--color")
        .arg("never")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"port = 9090\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("port"), "output was: {stdout}");
}

#[test]
fn json_output_is_machine_readable() {
    let a = temp_file("jo_a.json", r#"{"a":1}"#);
    let b = temp_file("jo_b.json", r#"{"a":2}"#);
    let out = bin()
        .arg(&a)
        .arg(&b)
        .arg("-o")
        .arg("json")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let parsed: serde_json::Value = serde_json::from_str(stdout.trim()).expect("valid json output");
    assert_eq!(parsed["summary"]["total"], 1);
}

#[test]
fn fail_on_removed_ignores_a_pure_addition() {
    let a = temp_file("fo1_a.json", r#"{"a":1}"#);
    let b = temp_file("fo1_b.json", r#"{"a":1,"c":3}"#);
    // A key was added, but we only fail on removals: exit 0.
    let out = bin()
        .arg(&a)
        .arg(&b)
        .arg("--fail-on")
        .arg("removed")
        .arg("--color")
        .arg("never")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    // The change is still printed even though it does not trigger failure.
    assert!(String::from_utf8_lossy(&out.stdout).contains('c'));
}

#[test]
fn fail_on_matches_a_relevant_change() {
    let a = temp_file("fo2_a.json", r#"{"a":1,"b":2}"#);
    let b = temp_file("fo2_b.json", r#"{"a":1}"#);
    // `b` was removed and we fail on removals: exit 1.
    let status = bin()
        .arg(&a)
        .arg(&b)
        .arg("--fail-on")
        .arg("removed")
        .arg("--quiet")
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(1));
}

#[test]
fn ini_and_env_formats_are_supported() {
    let a = temp_file("ie_a.ini", "[s]\nk = old\n");
    let b = temp_file("ie_b.ini", "[s]\nk = new\n");
    let status = bin()
        .arg(&a)
        .arg(&b)
        .arg("--color")
        .arg("never")
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(1));
}

#[test]
fn parse_error_is_reported_once() {
    let a = temp_file("po_broken.json", r#"{"a": 1,}"#);
    let b = temp_file("po_ok.json", "{}");
    let out = bin().arg(&a).arg(&b).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(
        stderr.matches("trailing comma at line 1 column 9").count(),
        1,
        "{stderr}"
    );
}

#[test]
fn a_bom_does_not_make_a_difference() {
    for (ext, text) in [("json", r#"{"a":1}"#), ("env", "PORT=1\n")] {
        let bom = temp_file(&format!("bom.{ext}"), &format!("\u{feff}{text}"));
        let plain = temp_file(&format!("plain.{ext}"), text);
        let out = bin()
            .arg(&bom)
            .arg(&plain)
            .arg("--color")
            .arg("never")
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(0), "{ext}: {out:?}");
        assert_eq!(String::from_utf8_lossy(&out.stdout), "no differences\n");
    }
}

#[test]
fn both_inputs_from_stdin_is_an_error() {
    let mut child = bin()
        .args(["-", "-", "--format", "yaml"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // The process may exit without reading, so a broken pipe here is fine.
    let _ = child.stdin.take().unwrap().write_all(b"a: 1\n");
    let out = child.wait_with_output().unwrap();
    assert_eq!(
        String::from_utf8_lossy(&out.stderr),
        "configdiff: only one input can be read from stdin\n"
    );
    assert!(out.stdout.is_empty());
    assert_eq!(out.status.code(), Some(2));
}

const DEPLOYMENT: &str = "kind: Deployment\nmetadata: {name: web}\n";
const SERVICE: &str = "kind: Service\nmetadata: {name: web}\n";

#[test]
fn documents_flag_is_opt_in_for_single_documents() {
    let a = temp_file("od_a.yaml", DEPLOYMENT);
    let b = temp_file("od_b.yaml", SERVICE);
    let out = bin()
        .arg(&a)
        .arg(&b)
        .args(["--color", "never"])
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "~ kind: \"Deployment\" -> \"Service\"\n\n1 change: ~1\n"
    );
}

#[test]
fn a_list_is_only_expanded_in_set_mode() {
    let list = |port| {
        format!(
            "kind: List\nitems:\n  - kind: Service\n    metadata: {{name: web}}\n    port: {port}\n"
        )
    };
    let a = temp_file("li_a.yaml", &list(80));
    let b = temp_file("li_b.yaml", &list(443));
    let run = |extra: &[&str]| {
        let out = bin()
            .arg(&a)
            .arg(&b)
            .args(["--color", "never"])
            .args(extra)
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let plain = run(&[]);
    assert!(plain.starts_with("- items[0]: "), "{plain}");
    assert_eq!(
        run(&["--documents"]),
        "~ Service web\n    ~ port: 80 -> 443\n\n1 change in 1 document\n"
    );
}

#[test]
fn fail_on_looks_inside_every_document() {
    let a = temp_file("fd_a.yaml", DEPLOYMENT);
    let b = temp_file("fd_b.yaml", &format!("{DEPLOYMENT}---\n{SERVICE}"));
    for (kind, code) in [("removed", 0), ("added", 1)] {
        let out = bin()
            .arg(&a)
            .arg(&b)
            .args(["--color", "never", "--fail-on", kind])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(code), "{kind}: {out:?}");
        assert!(String::from_utf8_lossy(&out.stdout).starts_with("+ Service web\n"));
    }
}

#[test]
fn a_stream_can_come_from_stdin() {
    let a = temp_file("ss_a.yaml", DEPLOYMENT);
    let mut child = bin()
        .arg(&a)
        .args(["-", "--color", "never"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(format!("---\n{SERVICE}---\n{DEPLOYMENT}").as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stdout).starts_with("+ Service web\n"));
}

/// A fresh directory for one test, with these files in it.
fn temp_tree(name: &str, files: &[(&str, &str)]) -> std::path::PathBuf {
    let base = std::env::temp_dir().join(format!("configdiff_tree_{}_{name}", std::process::id()));
    for (path, content) in files {
        let path = base.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }
    base
}

#[test]
fn directory_argument_errors() {
    let tree = temp_tree("args", &[("old/a.json", "{}"), ("new/b.json", "{}")]);
    let format_error = |flag: &str| {
        format!("{flag} does not apply to directories: each file's format comes from its name")
    };
    for (args, message) in [
        (
            &["old", "new/b.json"][..],
            "cannot compare a directory with a file: old is a directory and new/b.json is not"
                .to_owned(),
        ),
        (
            &["old/a.json", "new"],
            "cannot compare a directory with a file: new is a directory and old/a.json is not"
                .to_owned(),
        ),
        (
            &["old", "-"],
            "cannot compare a directory with standard input".to_owned(),
        ),
        (
            &["-", "new"],
            "cannot compare a directory with standard input".to_owned(),
        ),
        (&["old", "new", "-f", "json"], format_error("--format")),
        (
            &["old", "new", "--old-format", "json"],
            format_error("--old-format"),
        ),
        (
            &["old", "new", "--new-format", "json"],
            format_error("--new-format"),
        ),
        (
            &["old/a.json", "new/b.json", "--exclude", "x"],
            "--exclude only applies to directories".to_owned(),
        ),
    ] {
        let out = bin().current_dir(&tree).args(args).output().unwrap();
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            format!("configdiff: {message}\n"),
            "{args:?}"
        );
        assert!(out.stdout.is_empty(), "{args:?}");
        assert_eq!(out.status.code(), Some(2), "{args:?}");
    }

    let out = bin()
        .current_dir(&tree)
        .args(["old", "new", "--exclude", "a{"])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.starts_with("configdiff: invalid --exclude pattern: "),
        "{stderr}"
    );
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn a_missing_path_next_to_a_directory_is_named() {
    let tree = temp_tree("missing", &[("old/a.json", "{}")]);
    for args in [["old", "nowhere"], ["nowhere", "old"]] {
        let out = bin().current_dir(&tree).args(args).output().unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.starts_with("configdiff: failed to read nowhere: "),
            "{stderr}"
        );
        assert_eq!(out.status.code(), Some(2));
    }
}

#[test]
fn broken_files_always_exit_with_two() {
    let tree = temp_tree("broken", &[("old/a.json", "{}"), ("new/a.json", "{")]);
    for extra in [
        &[][..],
        &["--exit-zero"],
        &["--fail-on", "removed"],
        &["--quiet"],
        &["--quiet", "--exit-zero"],
    ] {
        let out = bin()
            .current_dir(&tree)
            .args(["old", "new"])
            .args(extra)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2), "{extra:?}");
        assert_eq!(
            out.stdout.is_empty(),
            extra.contains(&"--quiet"),
            "{extra:?}"
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.starts_with("configdiff: a.json (new): JSON parse error: "),
            "{stderr}"
        );
    }
}

#[test]
fn fail_on_counts_opaque_files() {
    let tree = temp_tree(
        "opaque",
        &[
            ("changed/old/a.sh", "1"),
            ("changed/new/a.sh", "2"),
            ("added/old/same", ""),
            ("added/new/same", ""),
            ("added/new/a.sh", "1"),
            ("removed/new/same", ""),
            ("removed/old/same", ""),
            ("removed/old/a.sh", "1"),
        ],
    );
    let kinds = ["added", "removed", "changed", "type-changed"];
    for happened in &kinds[..3] {
        for gate in kinds {
            let out = bin()
                .current_dir(tree.join(happened))
                .args(["old", "new", "--fail-on", gate])
                .output()
                .unwrap();
            let expected = i32::from(*happened == gate);
            assert_eq!(out.status.code(), Some(expected), "{happened} {gate}");
        }
    }
}

#[test]
fn set_mode_honours_the_exit_and_ignore_flags() {
    let a = temp_file("sf_a.yaml", &format!("{DEPLOYMENT}---\n{SERVICE}v: 1\n"));
    let b = temp_file("sf_b.yaml", &format!("{DEPLOYMENT}---\n{SERVICE}v: 2\n"));
    let report = "~ Service web\n    ~ v: 1 -> 2\n\n1 change in 1 document\n";
    for (extra, code, stdout) in [
        (&[][..], 1, report),
        (&["--exit-zero"], 0, report),
        (&["--quiet"], 1, ""),
        (&["--ignore", "v"], 0, "no differences\n"),
    ] {
        let out = bin()
            .arg(&a)
            .arg(&b)
            .args(["--color", "never"])
            .args(extra)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(code), "{extra:?}");
        assert_eq!(String::from_utf8_lossy(&out.stdout), stdout, "{extra:?}");
    }
}
