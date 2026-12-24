//! Renderers turning a Diff into output (pretty / json).

pub mod json;
pub mod pretty;

// `Entry` cannot be built outside the crate, so the file-level entries are
// rendered here from hand-made sets.
#[cfg(test)]
mod tests {
    use serde_json::Value as Json;

    use super::{json, pretty};
    use crate::diff::whole_added;
    use crate::set::{Entry, OpaqueChange, OpaqueKind, SetDiff, Status};
    use crate::{Diff, DiffOptions, Format, Summary, Value, diff, parse};

    fn changes(old: &str, new: &str) -> Diff {
        let parsed = |text| parse(text, Format::Yaml).expect("valid yaml");
        diff(&parsed(old), &parsed(new), &DiffOptions::default())
    }

    fn entry(file: &str, status: Status) -> Entry {
        Entry {
            file: Some(file.to_owned()),
            document: None,
            old_document: None,
            status,
        }
    }

    fn opaque(file: &str, change: OpaqueChange, kind: OpaqueKind) -> Entry {
        entry(file, Status::Opaque { change, kind })
    }

    fn invalid(file: &str, old: Option<&str>, new: Option<&str>) -> Entry {
        let status = Status::Invalid {
            old: old.map(str::to_owned),
            new: new.map(str::to_owned),
        };
        entry(file, status)
    }

    fn set(entries: Vec<Entry>) -> SetDiff {
        SetDiff { entries }
    }

    fn spec_example() -> SetDiff {
        set(vec![
            Entry {
                document: Some("Deployment default/web".into()),
                ..entry(
                    "k8s/app.yaml",
                    Status::Modified(changes("spec: {replicas: 2}", "spec: {replicas: 3}")),
                )
            },
            Entry {
                document: Some("ConfigMap default/app-config-b5d2g8m4kf".into()),
                old_document: Some("ConfigMap default/app-config-7h2k9mt8b4".into()),
                ..entry(
                    "k8s/app.yaml",
                    Status::Modified(changes(
                        "{data: {LOG_LEVEL: info}, metadata: {name: app-config-7h2k9mt8b4}}",
                        "{data: {LOG_LEVEL: debug}, metadata: {name: app-config-b5d2g8m4kf}}",
                    )),
                )
            },
            Entry {
                document: Some("Service default/api".into()),
                ..entry(
                    "k8s/svc.yaml",
                    Status::Added(whole_added(
                        &Value::String("api".into()),
                        &DiffOptions::default(),
                    )),
                )
            },
            opaque("scripts/run.sh", OpaqueChange::Differs, OpaqueKind::Bytes),
            opaque(
                "chart/templates/deploy.yaml",
                OpaqueChange::Differs,
                OpaqueKind::Template,
            ),
            invalid("chart/broken.yaml", None, Some("YAML parse error: boom")),
        ])
    }

    #[test]
    fn file_entries_render_as_in_the_spec() {
        let expected = "\
~ k8s/app.yaml :: Deployment default/web
    ~ spec.replicas: 2 -> 3
~ k8s/app.yaml :: ConfigMap default/app-config-7h2k9mt8b4 -> ConfigMap default/app-config-b5d2g8m4kf
    ~ data.LOG_LEVEL: \"info\" -> \"debug\"
    ~ metadata.name: \"app-config-7h2k9mt8b4\" -> \"app-config-b5d2g8m4kf\"
+ k8s/svc.yaml :: Service default/api
~ scripts/run.sh (not a config format; contents differ)
~ chart/templates/deploy.yaml (template, compared as text; contents differ)
x chart/broken.yaml (could not be read or parsed; see stderr)

6 changes in 5 files
1 file could not be compared
";
        assert_eq!(pretty::render_set(&spec_example(), false), expected);
    }

    #[test]
    fn every_opaque_note_has_its_wording() {
        use OpaqueChange::{Added, Differs, Removed};
        use OpaqueKind::{Bytes, Special, Symlink, Template};
        for (kind, differs, alone) in [
            (
                Bytes,
                "(not a config format; contents differ)",
                "(not a config format)",
            ),
            (
                Template,
                "(template, compared as text; contents differ)",
                "(template, compared as text)",
            ),
            (
                Symlink,
                "(symlink outside the compared directory; target differs)",
                "(symlink outside the compared directory)",
            ),
            (Special, "(special file)", "(special file)"),
        ] {
            for (change, line) in [
                (Added, format!("+ f {alone}\n")),
                (Removed, format!("- f {alone}\n")),
                (Differs, format!("~ f {differs}\n")),
            ] {
                let out = pretty::render_set(&set(vec![opaque("f", change, kind)]), false);
                assert_eq!(out, format!("{line}\n1 change in 1 file\n"));
            }
        }
    }

    #[test]
    fn a_file_without_a_document_label_shows_only_its_path() {
        let one = set(vec![entry(
            "a.toml",
            Status::Modified(changes("a: 1", "a: 2")),
        )]);
        assert_eq!(
            pretty::render_set(&one, false),
            "~ a.toml\n    ~ a: 1 -> 2\n\n1 change in 1 file\n"
        );
    }

    #[test]
    fn file_names_are_escaped_everywhere() {
        let bad = set(vec![invalid("a\u{1b}[31m.yaml", Some("boom"), None)]);
        assert_eq!(
            pretty::render_errors(&bad),
            ["a\\u{1b}[31m.yaml (old): boom"]
        );
        assert!(!pretty::render_set(&bad, false).contains('\u{1b}'));

        // A parser may quote the offending line, over several lines.
        let quoted = set(vec![invalid("a.toml", None, Some("bad\n1 | \u{1b}[31m"))]);
        assert_eq!(
            pretty::render_errors(&quoted),
            ["a.toml (new): bad\n1 | \\u{1b}[31m"]
        );

        // macOS may store an accent as a character of its own; it is harmless.
        let accent = set(vec![invalid("cafe\u{301} 'x'.yaml", Some("boom"), None)]);
        assert_eq!(
            pretty::render_errors(&accent),
            ["cafe\u{301} 'x'.yaml (old): boom"]
        );
    }

    #[test]
    fn both_broken_sides_are_reported() {
        let both = set(vec![invalid("a.yaml", Some("first"), Some("second"))]);
        assert_eq!(
            pretty::render_errors(&both),
            ["a.yaml (old): first", "a.yaml (new): second"]
        );
        let doc: Json = serde_json::from_str(&json::render_set(&both, true)).unwrap();
        assert_eq!(
            doc["errors"],
            serde_json::json!([
                { "file": "a.yaml", "side": "old", "message": "first" },
                { "file": "a.yaml", "side": "new", "message": "second" },
            ])
        );
        assert_eq!(doc["summary"]["errors"], 2);
        assert_eq!(doc["summary"]["documents"], 1);
        assert_eq!(doc["changes"], serde_json::json!([]));
    }

    #[test]
    fn set_json_reports_files_opaque_entries_and_errors() {
        let text = json::render_set(&spec_example(), false);
        let doc: Json = serde_json::from_str(&text).unwrap();
        assert_eq!(
            doc["changes"][0],
            serde_json::json!({ "file": "k8s/app.yaml", "document": "Deployment default/web",
                    "path": "spec.replicas", "kind": "changed", "old": 2, "new": 3 })
        );
        assert_eq!(
            doc["changes"][4],
            serde_json::json!({ "file": "scripts/run.sh", "path": "(root)", "kind": "changed",
                    "opaque": "bytes" })
        );
        assert_eq!(
            doc["documents"][1],
            serde_json::json!({ "file": "k8s/app.yaml",
                    "document": "ConfigMap default/app-config-b5d2g8m4kf",
                    "old_document": "ConfigMap default/app-config-7h2k9mt8b4",
                    "status": "modified" })
        );
        assert_eq!(
            doc["documents"][3],
            serde_json::json!({ "file": "scripts/run.sh", "status": "modified", "opaque": "bytes" })
        );
        assert_eq!(
            doc["documents"][5],
            serde_json::json!({ "file": "chart/broken.yaml", "status": "invalid" })
        );
        assert_eq!(doc["summary"]["documents"], 6);
        assert_eq!(doc["summary"]["errors"], 1);
        // `file` leads every object, so the output reads from general to specific.
        assert!(text.contains(r#"{"file":"k8s/app.yaml","document":"Deployment default/web","#));
    }

    #[test]
    fn opaque_entries_count_in_the_summary() {
        let mut entries = vec![
            opaque("a", OpaqueChange::Added, OpaqueKind::Bytes),
            opaque("b", OpaqueChange::Removed, OpaqueKind::Symlink),
            opaque("c", OpaqueChange::Differs, OpaqueKind::Template),
        ];
        assert!(!set(entries.clone()).has_errors());
        entries.push(invalid("d", Some("boom"), None));
        let all = set(entries);
        let expected = Summary {
            added: 1,
            removed: 1,
            changed: 1,
            type_changed: 0,
        };
        assert_eq!(all.summary(), expected);
        assert!(all.has_errors());
    }
}
