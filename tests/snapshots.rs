//! Characterization of the CLI's output: stdout, stderr and exit code per case.
//!
//! Regenerate with `CONFIGDIFF_BLESS=1 cargo test --test snapshots`, which writes
//! every snapshot and then fails on purpose, so it can never pass unnoticed in CI.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

struct Case {
    name: &'static str,
    files: &'static [(&'static str, &'static str)],
    stdin: Option<&'static str>,
    args: &'static [&'static str],
}

const JSON_PAIR: &[(&str, &str)] = &[
    (
        "a.json",
        r#"{"name": "api", "port": 8080, "debug": true, "tags": ["web", "http"]}"#,
    ),
    (
        "b.json",
        r#"{"name": "api", "port": 9090, "tags": ["web", "http", "tls"], "replicas": 3}"#,
    ),
];

const TYPE_CHANGE_PAIR: &[(&str, &str)] = &[
    ("a.toml", "port = 8080\n\n[limits]\ncpu = 2\nmemory = 512\n"),
    (
        "b.yaml",
        "port: \"8080\"\nlimits:\n  cpu: 2.0\n  memory: [256, 512]\n",
    ),
];

const SCALAR_LISTS: &[(&str, &str)] = &[
    (
        "a.json",
        r#"{"hosts": ["alpha", "beta", "gamma", "delta"]}"#,
    ),
    (
        "b.json",
        r#"{"hosts": ["alpha", "inserted", "beta", "GAMMA", "delta"]}"#,
    ),
];

const SMALL_CHANGE: &[(&str, &str)] = &[
    ("a.json", r#"{"port": 8080}"#),
    ("b.json", r#"{"port": 9090}"#),
];

const STREAMS: &[(&str, &str)] = &[
    (
        "a.yaml",
        "\
kind: Deployment
metadata: {name: web, namespace: default}
spec: {replicas: 2}
---
kind: ConfigMap
metadata: {name: app-7h2k9mt8b4}
data: {LOG_LEVEL: info}
---
kind: Service
metadata: {name: old}
",
    ),
    (
        "b.yaml",
        "\
kind: ConfigMap
metadata: {name: app-b5d2g8m4kf}
data: {LOG_LEVEL: debug}
---
kind: Deployment
metadata: {name: web, namespace: default}
spec: {replicas: 3}
---
kind: Service
metadata: {name: api}
",
    ),
];

const TWO_SERVICES: &str =
    "kind: Service\nmetadata: {name: api}\n---\nkind: Service\nmetadata: {name: web}\n";

const TREES: &[(&str, &str)] = &[
    (
        "old/Cargo.toml",
        "[package]\nname = \"api\"\nversion = \"1.0.0\"\n",
    ),
    (
        "new/Cargo.toml",
        "[package]\nname = \"api\"\nversion = \"1.1.0\"\n",
    ),
    ("old/chart/deploy.yaml", "replicas: {{ .Values.n }}\n"),
    ("new/chart/deploy.yaml", "replicas: {{ .Values.count }}\n"),
    (
        "old/k8s/app.yaml",
        "kind: Deployment\nmetadata: {name: web}\nspec: {replicas: 2}\n---\nkind: Service\nmetadata: {name: old}\n",
    ),
    (
        "new/k8s/app.yaml",
        "kind: Deployment\nmetadata: {name: web}\nspec: {replicas: 3}\n",
    ),
    ("old/legacy.ini", "[s]\na=1\n"),
    (
        "new/env/prod.json",
        r#"{"debug": false, "limits": {"cpu": 2}}"#,
    ),
    ("old/run.sh", "echo 1\n"),
    ("new/run.sh", "echo 2\n"),
    ("old/same.json", "{\"a\": 1}"),
    ("new/same.json", "{ \"a\": 1 }"),
];

const BROKEN_TREES: &[(&str, &str)] = &[
    ("old/a.json", "{"),
    ("new/a.json", "["),
    ("old/b.yaml", "a: 1\n"),
    ("new/b.yaml", "a: [1\n"),
    ("old/c.yaml", "a: 1\n"),
    ("new/c.yaml", "a: 2\n"),
];

const CASES: &[Case] = &[
    Case {
        name: "dirs_pretty",
        files: TREES,
        stdin: None,
        args: &["old", "new", "--color", "never"],
    },
    Case {
        name: "dirs_color",
        files: TREES,
        stdin: None,
        args: &["old", "new", "--color", "always"],
    },
    Case {
        name: "dirs_json",
        files: TREES,
        stdin: None,
        args: &["old", "new", "-o", "json", "--color", "never"],
    },
    Case {
        name: "dirs_broken",
        files: BROKEN_TREES,
        stdin: None,
        args: &["old", "new", "--color", "never"],
    },
    Case {
        name: "dirs_exclude",
        files: TREES,
        stdin: None,
        args: &[
            "old",
            "new",
            "--exclude",
            "k8s/",
            "--exclude",
            "*.sh",
            "--color",
            "never",
        ],
    },
    Case {
        name: "dirs_expand",
        files: TREES,
        stdin: None,
        args: &["old", "new", "--expand", "--color", "never"],
    },
    Case {
        name: "dirs_equal",
        files: &[("old/a.json", "{}"), ("new/a.json", "{ }")],
        stdin: None,
        args: &["old", "new", "--color", "never"],
    },
    Case {
        name: "dir_against_file",
        files: &[("old/a.json", "{}"), ("b.json", "{}")],
        stdin: None,
        args: &["old", "b.json", "--color", "never"],
    },
    Case {
        name: "stream_pretty",
        files: STREAMS,
        stdin: None,
        args: &["a.yaml", "b.yaml", "--color", "never"],
    },
    Case {
        name: "stream_color",
        files: STREAMS,
        stdin: None,
        args: &["a.yaml", "b.yaml", "--color", "always"],
    },
    Case {
        name: "stream_json",
        files: STREAMS,
        stdin: None,
        args: &["a.yaml", "b.yaml", "-o", "json", "--color", "never"],
    },
    Case {
        name: "stream_expand",
        files: STREAMS,
        stdin: None,
        args: &["a.yaml", "b.yaml", "--expand", "--color", "never"],
    },
    Case {
        name: "stream_trailing_marker",
        files: &[("a.yaml", "a: 1\n---\n"), ("b.yaml", "a: 2\n")],
        stdin: None,
        args: &["a.yaml", "b.yaml", "--color", "never"],
    },
    Case {
        name: "stream_vs_single",
        files: &[
            ("a.yaml", TWO_SERVICES),
            ("b.yaml", "kind: Service\nmetadata: {name: web}\n"),
        ],
        stdin: None,
        args: &["a.yaml", "b.yaml", "--color", "never"],
    },
    Case {
        name: "stream_vs_empty",
        files: &[("a.yaml", ""), ("b.yaml", TWO_SERVICES)],
        stdin: None,
        args: &["a.yaml", "b.yaml", "--color", "never"],
    },
    Case {
        name: "stream_broken_document",
        files: &[
            ("a.yaml", TWO_SERVICES),
            ("b.yaml", "a: 1\n---\nb: [1\n---\nc: 3\n"),
        ],
        stdin: None,
        args: &["a.yaml", "b.yaml", "--color", "never"],
    },
    Case {
        name: "documents_flag",
        files: &[
            ("a.yaml", "kind: Deployment\nmetadata: {name: web}\n"),
            ("b.yaml", "kind: Service\nmetadata: {name: web}\n"),
        ],
        stdin: None,
        args: &["a.yaml", "b.yaml", "--documents", "--color", "never"],
    },
    Case {
        name: "json_pretty",
        files: JSON_PAIR,
        stdin: None,
        args: &["a.json", "b.json", "--color", "never"],
    },
    Case {
        name: "json_output",
        files: JSON_PAIR,
        stdin: None,
        args: &["a.json", "b.json", "-o", "json", "--color", "never"],
    },
    Case {
        name: "type_change_pretty",
        files: TYPE_CHANGE_PAIR,
        stdin: None,
        args: &["a.toml", "b.yaml", "--color", "never"],
    },
    Case {
        name: "type_change_json",
        files: TYPE_CHANGE_PAIR,
        stdin: None,
        args: &["a.toml", "b.yaml", "-o", "json", "--color", "never"],
    },
    Case {
        name: "toml_yaml_cross",
        files: &[
            (
                "a.toml",
                "[[users]]\nid = 1\nname = \"ana\"\nrole = \"admin\"\n\n[[users]]\nid = 2\nname = \"bo\"\nrole = \"viewer\"\n",
            ),
            (
                "b.yaml",
                "users:\n  - id: 2\n    name: bo\n    role: editor\n  - id: 1\n    name: ana\n    role: admin\n",
            ),
        ],
        stdin: None,
        args: &["a.toml", "b.yaml", "--color", "never"],
    },
    Case {
        name: "ini_files",
        files: &[
            (
                "a.ini",
                "app = demo\n\n[server]\nhost = localhost\nport = 80\n",
            ),
            (
                "b.ini",
                "app = demo2\n\n[server]\nhost = localhost\nport = 443\n\n[log]\nlevel = info\nfile = out.log\n",
            ),
        ],
        stdin: None,
        args: &["a.ini", "b.ini", "--color", "never"],
    },
    Case {
        name: "env_files",
        files: &[
            (
                "a.env",
                "# settings\nexport PORT=8080\nNAME=\"my app\"\nTOKEN='abc'\n",
            ),
            (
                "b.env",
                "PORT=8080\n# renamed\nNAME='my new app'\nTOKEN=abc\nDEBUG=1\n",
            ),
        ],
        stdin: None,
        args: &["a.env", "b.env", "--color", "never"],
    },
    Case {
        name: "no_differences",
        files: &[
            (
                "a.toml",
                "name = \"api\"\nports = [80, 443]\n\n[db]\nhost = \"localhost\"\nport = 5432\n",
            ),
            (
                "b.json",
                r#"{"db": {"port": 5432, "host": "localhost"}, "ports": [80, 443], "name": "api"}"#,
            ),
        ],
        stdin: None,
        args: &["a.toml", "b.json", "--color", "never"],
    },
    Case {
        name: "subtree_summaries",
        files: &[
            ("a.yaml", "keep: 1\nold:\n  x: 1\n  y: 2\n"),
            (
                "b.yaml",
                "keep: 1\nnew:\n  a: 1\n  b: 2\n  c: 3\nlist: [1, 2]\n",
            ),
        ],
        stdin: None,
        args: &["a.yaml", "b.yaml", "--color", "never"],
    },
    Case {
        name: "one_key_one_item",
        files: &[
            ("a.json", "{}"),
            ("b.json", r#"{"object": {"k": 1}, "array": [1]}"#),
        ],
        stdin: None,
        args: &["a.json", "b.json", "--color", "never"],
    },
    Case {
        name: "expand",
        files: &[
            ("a.yaml", "keep: 1\n"),
            (
                "b.yaml",
                "keep: 1\nserver:\n  host: localhost\n  tls:\n    cert: a.pem\n    key: b.pem\n  ports: [80, 443]\n",
            ),
        ],
        stdin: None,
        args: &["a.yaml", "b.yaml", "--expand", "--color", "never"],
    },
    Case {
        name: "array_lcs",
        files: SCALAR_LISTS,
        stdin: None,
        args: &["a.json", "b.json", "--array", "lcs", "--color", "never"],
    },
    Case {
        name: "array_positional",
        files: SCALAR_LISTS,
        stdin: None,
        args: &[
            "a.json",
            "b.json",
            "--array",
            "positional",
            "--color",
            "never",
        ],
    },
    Case {
        name: "array_keyed",
        files: &[
            (
                "a.yaml",
                "steps:\n  - name: build\n    run: make\n  - name: test\n    run: make test\n",
            ),
            (
                "b.yaml",
                "steps:\n  - name: test\n    run: make check\n  - name: build\n    run: make\n  - name: ship\n    run: make ship\n",
            ),
        ],
        stdin: None,
        args: &[
            "a.yaml",
            "b.yaml",
            "--array-key",
            "name",
            "--color",
            "never",
        ],
    },
    Case {
        name: "ignore_globs",
        files: &[
            (
                "a.json",
                r#"{"updated_at": 1, "db": {"updated_at": 1, "deep": {"updated_at": 1, "size": 1}}, "meta": {"rev": 1, "by": "ana"}, "v": 1}"#,
            ),
            (
                "b.json",
                r#"{"updated_at": 2, "db": {"updated_at": 2, "deep": {"updated_at": 2, "size": 2}}, "meta": {"rev": 2, "by": "bo"}, "v": 2}"#,
            ),
        ],
        stdin: None,
        args: &[
            "a.json",
            "b.json",
            "--ignore",
            "**/updated_at",
            "--ignore",
            "meta/*",
            "--color",
            "never",
        ],
    },
    Case {
        name: "loose_numbers",
        files: &[
            ("a.json", r#"{"count": 1, "ratio": 0.5, "far": 1.5}"#),
            ("b.json", r#"{"count": 1.0, "ratio": 0.5004, "far": 1.6}"#),
        ],
        stdin: None,
        args: &[
            "a.json",
            "b.json",
            "--loose-numbers",
            "--float-tolerance",
            "0.001",
            "--color",
            "never",
        ],
    },
    Case {
        name: "fail_on_gate",
        files: &[("a.json", r#"{"a": 1}"#), ("b.json", r#"{"a": 1, "b": 2}"#)],
        stdin: None,
        args: &[
            "a.json",
            "b.json",
            "--fail-on",
            "removed",
            "--color",
            "never",
        ],
    },
    Case {
        name: "quiet",
        files: SMALL_CHANGE,
        stdin: None,
        args: &["a.json", "b.json", "--quiet", "--color", "never"],
    },
    Case {
        name: "exit_zero",
        files: SMALL_CHANGE,
        stdin: None,
        args: &["a.json", "b.json", "--exit-zero", "--color", "never"],
    },
    Case {
        name: "stdin_new",
        files: &[("a.json", r#"{"port": 8080}"#)],
        stdin: Some(r#"{"port": 9090}"#),
        args: &["a.json", "-", "--color", "never"],
    },
    Case {
        name: "yaml_doc_marker",
        files: &[
            ("a.yaml", "---\nport: 8080\n"),
            ("b.yaml", "---\nport: 9090\n"),
        ],
        stdin: None,
        args: &["a.yaml", "b.yaml", "--color", "never"],
    },
    Case {
        name: "yaml_empty_vs_doc",
        files: &[("a.yaml", ""), ("b.yaml", "a: 1\nb: 2\n")],
        stdin: None,
        args: &["a.yaml", "b.yaml", "--color", "never"],
    },
    Case {
        name: "yaml_comment_only",
        files: &[("a.yaml", "# only a comment\n"), ("b.yaml", "a: 1\nb: 2\n")],
        stdin: None,
        args: &["a.yaml", "b.yaml", "--color", "never"],
    },
    Case {
        name: "root_scalars",
        files: &[("a.yaml", "5\n"), ("b.yaml", "\"5\"\n")],
        stdin: None,
        args: &["a.yaml", "b.yaml", "--color", "never"],
    },
    Case {
        name: "special_keys",
        files: &[
            (
                "a.json",
                r#"{"with space": 1, "with.dot": {"in.ner": 1}, "año": "niño"}"#,
            ),
            (
                "b.json",
                r#"{"with space": 2, "with.dot": {"in.ner": 2}, "año": "niña"}"#,
            ),
        ],
        stdin: None,
        args: &["a.json", "b.json", "--color", "never"],
    },
    Case {
        name: "toml_datetime",
        files: &[
            ("a.toml", "released = 2026-01-02T03:04:05Z\n"),
            ("b.toml", "released = 2026-02-03T04:05:06Z\n"),
        ],
        stdin: None,
        args: &["a.toml", "b.toml", "--color", "never"],
    },
    Case {
        name: "color_always",
        files: &[
            ("a.json", r#"{"removed": 1, "changed": 1, "retyped": 1}"#),
            ("b.json", r#"{"changed": 2, "retyped": "1", "added": 1}"#),
        ],
        stdin: None,
        args: &["a.json", "b.json", "--color", "always"],
    },
    Case {
        name: "parse_error_json",
        files: &[("broken.json", r#"{"a": 1,}"#), ("ok.json", "{}")],
        stdin: None,
        args: &["broken.json", "ok.json", "--color", "never"],
    },
    Case {
        name: "parse_error_toml",
        files: &[("broken.toml", "a = [1,\n"), ("ok.toml", "")],
        stdin: None,
        args: &["broken.toml", "ok.toml", "--color", "never"],
    },
    Case {
        name: "parse_error_yaml",
        files: &[("broken.yaml", "a: [1\n"), ("ok.yaml", "a: 1\n")],
        stdin: None,
        args: &["broken.yaml", "ok.yaml", "--color", "never"],
    },
    Case {
        name: "unknown_format",
        files: &[("a.txt", "hello"), ("b.txt", "world")],
        stdin: None,
        args: &["a.txt", "b.txt", "--color", "never"],
    },
    Case {
        name: "invalid_ignore_glob",
        files: SMALL_CHANGE,
        stdin: None,
        args: &["a.json", "b.json", "--ignore", "[", "--color", "never"],
    },
    Case {
        name: "forced_format_both",
        files: &[("a.conf", "port: 8080\n"), ("b.conf", "port: 9090\n")],
        stdin: None,
        args: &["a.conf", "b.conf", "--format", "yaml", "--color", "never"],
    },
    Case {
        name: "forced_format_each",
        files: &[("a.conf", r#"{"port": 8080}"#), ("b.conf", "port: 9090\n")],
        stdin: None,
        args: &[
            "a.conf",
            "b.conf",
            "--old-format",
            "json",
            "--new-format",
            "yaml",
            "--color",
            "never",
        ],
    },
];

fn snapshot_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/snapshots")
        .join(format!("{name}.snap"))
}

// Runs a case in its own directory with relative file names, so no path leaks
// into the output.
fn run(case: &Case) -> String {
    let dir = std::env::temp_dir().join(format!(
        "configdiff_snap_{}_{}",
        std::process::id(),
        case.name
    ));
    if dir.exists() {
        std::fs::remove_dir_all(&dir).expect("clear case dir");
    }
    std::fs::create_dir_all(&dir).expect("create case dir");
    for (name, content) in case.files {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("create parent");
        std::fs::write(path, content).expect("write case file");
    }

    let mut child = Command::new(env!("CARGO_BIN_EXE_configdiff"))
        .args(case.args)
        .current_dir(&dir)
        .stdin(if case.stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn configdiff");
    if let Some(input) = case.stdin {
        // Dropping the handle closes the pipe, so the child sees end of input.
        let mut pipe = child.stdin.take().expect("piped stdin");
        pipe.write_all(input.as_bytes()).expect("write stdin");
    }
    let out = child.wait_with_output().expect("run configdiff");
    std::fs::remove_dir_all(&dir).expect("remove case dir");

    let code = out.status.code().expect("exit code");
    let stdout = String::from_utf8(out.stdout).expect("utf-8 stdout");
    let stderr = String::from_utf8(out.stderr).expect("utf-8 stderr");
    format!("exit: {code}\n--- stdout ---\n{stdout}\n--- stderr ---\n{stderr}\n")
}

#[test]
fn output_matches_the_snapshots() {
    // `--color auto` depends on the environment, so every case must be explicit.
    for case in CASES {
        assert!(
            case.args.contains(&"--color"),
            "case `{}` must pass --color",
            case.name
        );
    }

    if std::env::var_os("CONFIGDIFF_BLESS").is_some() {
        for case in CASES {
            let path = snapshot_path(case.name);
            std::fs::create_dir_all(path.parent().expect("snapshot dir"))
                .expect("create snapshot dir");
            std::fs::write(&path, run(case)).expect("write snapshot");
        }
        panic!(
            "blessed {} snapshots; rerun without CONFIGDIFF_BLESS",
            CASES.len()
        );
    }

    let mut failures = String::new();
    for case in CASES {
        let actual = run(case);
        match std::fs::read_to_string(snapshot_path(case.name)) {
            Ok(text) => {
                // A checkout may turn LF into CRLF; the real output is never touched.
                let expected = text.replace("\r\n", "\n");
                if expected != actual {
                    let _ = write!(
                        failures,
                        "\n=== {} ===\n<<< expected\n{expected}>>> actual\n{actual}",
                        case.name
                    );
                }
            }
            Err(_) => {
                let _ = write!(
                    failures,
                    "\n=== {} ===\nno readable snapshot; create it with CONFIGDIFF_BLESS=1\n>>> actual\n{actual}",
                    case.name
                );
            }
        }
    }
    assert!(
        failures.is_empty(),
        "output differs from the snapshots:\n{failures}"
    );
}
