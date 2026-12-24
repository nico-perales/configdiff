//! Multi-document streams: reading, pairing and rendering, through the public API.

use proptest::prelude::*;

use configdiff::{
    ChangeKind, DiffOptions, Error, Format, SetDiff, Status, Value, diff, diff_documents_str,
    diff_streams, parse, parse_auto, parse_stream, parse_stream_auto, render,
};

fn stream(text: &str) -> Vec<Value> {
    parse_stream(text, Format::Yaml).expect("valid yaml stream")
}

#[test]
fn a_stream_keeps_every_document_including_nulls() {
    for (text, nulls) in [
        ("", &[true][..]),
        ("# c\n", &[true]),
        ("---\n", &[true]),
        ("a: 1\n---\nb: 2\n", &[false, false]),
        ("a: 1\n---\n", &[false, true]),
        (
            "---\n# Source: a.yaml\n---\n# Source: b.yaml\na: 1\n",
            &[true, false],
        ),
    ] {
        let found: Vec<bool> = stream(text).iter().map(|v| *v == Value::Null).collect();
        assert_eq!(found, nulls, "{text:?}");
    }
}

#[test]
fn a_stream_stops_at_the_first_error() {
    let e = parse_stream("a: 1\n---\nb: [1\n---\nc: 3\n", Format::Yaml).unwrap_err();
    let message = e.to_string();
    assert!(message.starts_with("YAML parse error: "), "{message}");
    assert!(message.contains("line 4"), "{message}");
}

#[test]
fn a_stream_ignores_a_leading_bom() {
    let text = "a: 1\n---\nb: 2\n";
    assert_eq!(stream(&format!("\u{feff}{text}")), stream(text));
}

#[test]
fn other_formats_are_a_single_document() {
    for (format, text) in [
        (Format::Json, r#"{"a":1}"#),
        (Format::Toml, "a = 1"),
        (Format::Ini, "[s]\na=1"),
        (Format::Dotenv, "A=1"),
    ] {
        assert_eq!(
            parse_stream(text, format).unwrap(),
            vec![parse(text, format).unwrap()],
            "{format}"
        );
    }
}

#[test]
fn a_single_yaml_document_reads_the_same_as_parse() {
    for text in [
        "a: 1\n",
        "",
        "a: 1\n...\n",
        "a: [1\n",
        "a: !Ref x\n",
        "a: {{ x }}\n",
    ] {
        let as_stream = parse_stream(text, Format::Yaml).map_err(|e| e.to_string());
        let as_one = parse(text, Format::Yaml).map_err(|e| e.to_string());
        assert_eq!(as_stream, as_one.map(|v| vec![v]), "{text:?}");
    }
}

#[test]
fn stream_formats_are_guessed_like_single_documents() {
    let docs = parse_stream_auto("---\na: 1\n---\nb: 2\n", None).unwrap();
    assert_eq!(docs.len(), 2);
    assert_eq!(
        parse_stream_auto("hello", None).unwrap_err().to_string(),
        parse_auto("hello", None).unwrap_err().to_string()
    );
}

/// A resource with a `v` field, so two versions of it can differ. `name` may be
/// `namespace/name`.
fn k8s(kind: &str, name: &str, v: i64) -> Value {
    let metadata = match name.split_once('/') {
        Some((namespace, name)) => format!(r#"{{"namespace":"{namespace}","name":"{name}"}}"#),
        None => format!(r#"{{"name":"{name}"}}"#),
    };
    json(&format!(
        r#"{{"kind":"{kind}","metadata":{metadata},"v":{v}}}"#
    ))
}

fn json(text: &str) -> Value {
    parse(text, Format::Json).expect("valid json")
}

/// One line per entry: its status sign and its label, old one first if it changed.
fn outline(set: &SetDiff) -> Vec<String> {
    set.entries()
        .iter()
        .map(|entry| {
            let sign = match entry.status {
                Status::Added(_) => '+',
                Status::Removed(_) => '-',
                Status::Modified(_) => '~',
                _ => '?',
            };
            let label = entry.document.as_deref().unwrap_or("<none>");
            match &entry.old_document {
                Some(old) => format!("{sign} {old} -> {label}"),
                None => format!("{sign} {label}"),
            }
        })
        .collect()
}

fn pair_up(old: &[Value], new: &[Value]) -> Vec<String> {
    outline(&diff_streams(old, new, &DiffOptions::default()))
}

#[test]
fn resources_pair_by_identity() {
    assert_eq!(
        pair_up(
            &[k8s("Deployment", "ns/web", 1)],
            &[k8s("Deployment", "ns/web", 2)]
        ),
        ["~ Deployment ns/web"]
    );
    assert_eq!(
        pair_up(
            &[k8s("Deployment", "a/web", 1)],
            &[k8s("Deployment", "b/web", 2)]
        ),
        ["- Deployment a/web", "+ Deployment b/web"]
    );
}

#[test]
fn reordering_identical_resources_is_not_a_change() {
    let [a, b, c] = ["a", "b", "ns/c"].map(|name| k8s("Service", name, 1));
    let set = diff_streams(
        &[a.clone(), b.clone(), c.clone()],
        &[c, a, b],
        &DiffOptions::default(),
    );
    assert!(set.is_empty(), "got: {:?}", outline(&set));
}

#[test]
fn api_version_is_not_part_of_the_identity() {
    let old =
        json(r#"{"apiVersion":"apps/v1beta1","kind":"Deployment","metadata":{"name":"web"}}"#);
    let new = json(r#"{"apiVersion":"apps/v1","kind":"Deployment","metadata":{"name":"web"}}"#);
    let set = diff_streams(&[old], &[new], &DiffOptions::default());
    assert_eq!(outline(&set), ["~ Deployment web"]);
    let Status::Modified(diff) = &set.entries()[0].status else {
        panic!("expected a modified entry");
    };
    assert_eq!(diff.len(), 1);
    assert_eq!(diff.changes()[0].path.to_string(), "apiVersion");
}

#[test]
fn duplicates_pair_in_order_and_are_numbered() {
    let web = |v| k8s("Deployment", "ns/web", v);
    // `outline` would show `old -> new` if the two sides had different labels.
    assert_eq!(
        pair_up(&[web(1), web(1)], &[web(2)]),
        ["~ Deployment ns/web #1", "- Deployment ns/web #2"]
    );
    assert_eq!(
        pair_up(&[web(1)], &[web(2), web(2)]),
        ["~ Deployment ns/web #1", "+ Deployment ns/web #2"]
    );
}

#[test]
fn documents_without_identity_pair_in_order() {
    assert_eq!(
        pair_up(
            &[json(r#"{"a":1}"#), json(r#"{"b":1}"#)],
            &[json(r#"{"a":2}"#)]
        ),
        ["~ document 1", "- document 2"]
    );
}

#[test]
fn numbering_counts_null_documents() {
    assert_eq!(
        pair_up(&[Value::Null, json(r#"{"a":1}"#)], &[json(r#"{"a":2}"#)]),
        ["~ document 2 -> document 1"]
    );
}

/// The label of a lone document, seen as an addition.
fn label_of(document: &str) -> String {
    pair_up(&[], &[json(document)]).join(", ")
}

#[test]
fn an_empty_namespace_counts_as_absent() {
    for (namespace, label) in [
        ("null", "+ Deployment web"),
        (r#""""#, "+ Deployment web"),
        ("5", "+ document 1"),
    ] {
        assert_eq!(
            label_of(&format!(
                r#"{{"kind":"Deployment","metadata":{{"name":"web","namespace":{namespace}}}}}"#
            )),
            label
        );
    }
}

#[test]
fn a_non_string_name_or_kind_gives_no_identity() {
    for document in [
        r#"{"kind":"Deployment","metadata":{"name":5}}"#,
        r#"{"kind":5,"metadata":{"name":"web"}}"#,
        r#"{"kind":"Deployment","metadata":{"name":""}}"#,
        r#"{"kind":"","metadata":{"name":"web"}}"#,
        r#"{"kind":"Deployment","metadata":"web"}"#,
        r#"{"kind":"Deployment"}"#,
        r#"["kind"]"#,
    ] {
        assert_eq!(label_of(document), "+ document 1", "{document}");
    }
}

#[test]
fn a_list_is_replaced_by_its_items() {
    let list = json(
        r#"{"kind":"List","items":[
            {"kind":"Service","metadata":{"name":"a"}},
            {"kind":"Service","metadata":{"name":"b"}}
        ]}"#,
    );
    let items = list.as_object().unwrap()["items"].as_array().unwrap();
    let set = diff_streams(std::slice::from_ref(&list), items, &DiffOptions::default());
    assert!(set.is_empty(), "got: {:?}", outline(&set));

    assert_eq!(
        label_of(r#"{"kind":"List","items":[null,{"a":1}]}"#),
        "+ document 1, item 2"
    );
}

#[test]
fn only_a_list_with_an_items_array_is_expanded() {
    for document in [
        r#"{"kind":"ConfigMapList","items":[{"a":1},{"b":2}]}"#,
        r#"{"kind":"List","items":5}"#,
        r#"{"kind":"List"}"#,
    ] {
        assert_eq!(label_of(document), "+ document 1", "{document}");
    }
    // Only one level: a list inside a list stays whole.
    assert_eq!(
        label_of(r#"{"kind":"List","items":[{"kind":"List","items":[{"a":1},{"b":2}]}]}"#),
        "+ document 1, item 1"
    );
}

#[test]
fn entries_follow_the_old_order_then_the_new_one() {
    let service = |name, v| k8s("Service", name, v);
    assert_eq!(
        pair_up(
            &[service("a", 1), service("b", 1), service("c", 1)],
            &[service("d", 2), service("c", 2), service("a", 2)]
        ),
        ["~ Service a", "- Service b", "~ Service c", "+ Service d"]
    );
}

#[test]
fn added_and_removed_documents_hold_the_whole_value() {
    let web = k8s("Service", "web", 1);
    let documents = std::slice::from_ref(&web);

    let set = diff_streams(&[], documents, &DiffOptions::default());
    let Status::Added(added) = &set.entries()[0].status else {
        panic!("expected an added entry");
    };
    assert_eq!(added.len(), 1);
    assert!(added.changes()[0].path.is_root());
    assert_eq!(
        added.changes()[0].kind,
        ChangeKind::Added { new: web.clone() }
    );

    let opts = DiffOptions::default().expand(true).ignore(["v"]).unwrap();
    let set = diff_streams(documents, &[], &opts);
    let Status::Removed(removed) = &set.entries()[0].status else {
        panic!("expected a removed entry");
    };
    let paths: Vec<String> = removed
        .changes()
        .iter()
        .map(|c| c.path.to_string())
        .collect();
    assert_eq!(paths, ["kind", "metadata.name"]);
}

#[test]
fn a_pair_with_only_ignored_changes_has_no_entry() {
    let (old, new) = ([k8s("Service", "a", 1)], [k8s("Service", "a", 2)]);
    let opts = DiffOptions::default().ignore(["v"]).unwrap();
    assert!(diff_streams(&old, &new, &opts).is_empty());

    // The root itself is never matched against the globs, so a whole document
    // that appears is still reported.
    let opts = DiffOptions::default().ignore(["*"]).unwrap();
    assert!(diff_streams(&old, &new, &opts).is_empty());
    assert_eq!(outline(&diff_streams(&[], &new, &opts)), ["+ Service a"]);
    assert_eq!(outline(&diff_streams(&old, &[], &opts)), ["- Service a"]);
}

#[test]
fn summary_adds_up_every_entry() {
    let old = [
        json(r#"{"kind":"Service","metadata":{"name":"a"},"x":1,"y":1}"#),
        k8s("Service", "gone", 1),
    ];
    let new = [
        json(r#"{"kind":"Service","metadata":{"name":"a"},"x":2,"y":2}"#),
        k8s("Service", "fresh", 1),
    ];
    let summary = diff_streams(&old, &new, &DiffOptions::default()).summary();
    assert_eq!(
        (
            summary.added,
            summary.removed,
            summary.changed,
            summary.type_changed
        ),
        (1, 1, 2, 0)
    );
}

#[test]
fn a_namespace_missing_on_one_side_still_pairs() {
    let (bare, full) = ("web", "default/web");
    assert_eq!(
        pair_up(&[k8s("Deployment", bare, 1)], &[k8s("Deployment", full, 2)]),
        ["~ Deployment web -> Deployment default/web"]
    );
    assert_eq!(
        pair_up(&[k8s("Deployment", full, 1)], &[k8s("Deployment", bare, 2)]),
        ["~ Deployment default/web -> Deployment web"]
    );
}

#[test]
fn an_ambiguous_namespace_does_not_pair() {
    let one = [k8s("Deployment", "web", 1)];
    let two = [k8s("Deployment", "a/web", 1), k8s("Deployment", "b/web", 1)];
    assert_eq!(
        pair_up(&one, &two),
        [
            "- Deployment web",
            "+ Deployment a/web",
            "+ Deployment b/web"
        ]
    );
    assert_eq!(
        pair_up(&two, &one),
        [
            "- Deployment a/web",
            "- Deployment b/web",
            "+ Deployment web"
        ]
    );
}

#[test]
fn leftover_duplicates_do_not_reach_later_passes() {
    let web = k8s("Deployment", "web", 1);
    assert_eq!(
        pair_up(&[web.clone(), web], &[k8s("Deployment", "default/web", 1)]),
        [
            "- Deployment web #1",
            "- Deployment web #2",
            "+ Deployment default/web"
        ]
    );
}

#[test]
fn kustomize_hash_suffixes_pair() {
    for (kind, old, new) in [
        ("ConfigMap", "app-7h2k9mt8b4", "app-b5d2g8m4kf"),
        ("ConfigMap", "app-7h2k9mt8b4", "app"),
        ("ConfigMap", "app", "app-7h2k9mt8b4"),
        ("ConfigMap", "app-prod-7h2k9mt8b4", "app-prod-b5d2g8m4kf"),
        ("ConfigMap", "ns/app-7h2k9mt8b4", "ns/app-b5d2g8m4kf"),
        ("ConfigMap", "app-7h2k9mt8b4", "ns/app-b5d2g8m4kf"),
        ("Secret", "app-7h2k9mt8b4", "app-b5d2g8m4kf"),
    ] {
        assert_eq!(
            pair_up(&[k8s(kind, old, 1)], &[k8s(kind, new, 2)]),
            [format!("~ {kind} {old} -> {kind} {new}")]
        );
    }
}

#[test]
fn kustomize_pairing_is_strict() {
    let hashed = "app-7h2k9mt8b4";
    for (kind, old, new) in [
        // Several candidates, on either side.
        (
            "ConfigMap",
            &[hashed][..],
            &["app-b5d2g8m4kf", "app-2c4d6f8b9k"][..],
        ),
        (
            "ConfigMap",
            &["app-b5d2g8m4kf", "app-2c4d6f8b9k"],
            &[hashed],
        ),
        // Nine characters, and one outside the hash alphabet.
        ("ConfigMap", &["app-7h2k9mt8b"], &["app-b5d2g8m4kf"]),
        ("ConfigMap", &["app-7h2k9mt8ba"], &["app-b5d2g8m4kf"]),
        // Kustomize only hashes ConfigMaps and Secrets.
        ("Deployment", &[hashed], &["app-b5d2g8m4kf"]),
        ("ConfigMap", &["a/app-7h2k9mt8b4"], &["b/app-b5d2g8m4kf"]),
        ("ConfigMap", &["-7h2k9mt8b4"], &["-b5d2g8m4kf"]),
    ] {
        let docs = |names: &[&str]| -> Vec<Value> {
            names.iter().map(|name| k8s(kind, name, 1)).collect()
        };
        let expected: Vec<String> = old
            .iter()
            .map(|name| format!("- {kind} {name}"))
            .chain(new.iter().map(|name| format!("+ {kind} {name}")))
            .collect();
        assert_eq!(pair_up(&docs(old), &docs(new)), expected);
    }
}

#[test]
fn an_exact_name_wins_over_the_hash() {
    let config = |name, v| k8s("ConfigMap", name, v);
    assert_eq!(
        pair_up(
            &[config("app-7h2k9mt8b4", 1)],
            &[config("app-b5d2g8m4kf", 2), config("app-7h2k9mt8b4", 2)]
        ),
        ["~ ConfigMap app-7h2k9mt8b4", "+ ConfigMap app-b5d2g8m4kf"]
    );
}

#[test]
fn odd_names_do_not_panic() {
    // The last two have a two-byte character right where the suffix is cut.
    for name in ["-", "ñ2456789bc", "ñ2456789bcd"] {
        assert_eq!(
            pair_up(&[k8s("ConfigMap", name, 1)], &[k8s("ConfigMap", "app", 1)]),
            [format!("- ConfigMap {name}"), "+ ConfigMap app".to_owned()]
        );
    }
    assert_eq!(
        pair_up(
            &[k8s("ConfigMap", "ñ-7h2k9mt8b4", 1)],
            &[k8s("ConfigMap", "ñ-b5d2g8m4kf", 1)]
        ),
        ["~ ConfigMap ñ-7h2k9mt8b4 -> ConfigMap ñ-b5d2g8m4kf"]
    );
}

/// Few kinds, names and namespaces, so that documents collide often.
fn arb_resource() -> impl Strategy<Value = Value> {
    let kind = prop::sample::select(vec!["ConfigMap", "Secret", "Deployment"]);
    let name = prop::sample::select(vec![
        "app",
        "app-7h2k9mt8b4",
        "app-b5d2g8m4kf",
        "app-2c4d6f8b9k",
        "web",
    ]);
    let namespace = prop::sample::select(vec!["", "a/", "b/"]);
    (kind, namespace, name, 0..3i64)
        .prop_map(|(kind, namespace, name, v)| k8s(kind, &format!("{namespace}{name}"), v))
}

fn arb_stream() -> impl Strategy<Value = Vec<Value>> {
    let document = prop_oneof![
        6 => arb_resource(),
        1 => Just(Value::Null),
        2 => (0..3i64).prop_map(|n| json(&format!(r#"{{"a":{n}}}"#))),
    ];
    prop::collection::vec(document, 0..10)
}

/// A stream of resources with unique identities, and the same one shuffled.
fn arb_shuffled() -> impl Strategy<Value = (Vec<Value>, Vec<Value>)> {
    prop::collection::vec(arb_resource(), 0..12)
        .prop_map(|docs| {
            let mut seen = std::collections::HashSet::new();
            docs.into_iter()
                .filter(|doc| {
                    let object = doc.as_object().unwrap();
                    let metadata = object["metadata"].as_object().unwrap();
                    let namespace = metadata.get("namespace").map(ToString::to_string);
                    let identity = (
                        object["kind"].to_string(),
                        namespace,
                        metadata["name"].to_string(),
                    );
                    seen.insert(identity)
                })
                .collect::<Vec<_>>()
        })
        .prop_flat_map(|docs| (Just(docs.clone()), Just(docs).prop_shuffle()))
}

fn sorted_entries(old: &[Value], new: &[Value]) -> Vec<String> {
    let set = diff_streams(old, new, &DiffOptions::default());
    let mut entries: Vec<String> = set.entries().iter().map(|e| format!("{e:?}")).collect();
    entries.sort();
    entries
}

proptest! {
    /// A stream never differs from itself, repeated and null documents included.
    #[test]
    fn a_stream_never_differs_from_itself(docs in arb_stream()) {
        let set = diff_streams(&docs, &docs, &DiffOptions::default());
        prop_assert!(set.is_empty(), "got: {:?}", outline(&set));
    }

    /// With unique identities, the order of the documents changes nothing.
    #[test]
    fn order_does_not_matter_when_identities_are_unique(
        (old, old_shuffled) in arb_shuffled(),
        (new, new_shuffled) in arb_shuffled(),
    ) {
        prop_assert_eq!(
            sorted_entries(&old, &new),
            sorted_entries(&old_shuffled, &new_shuffled)
        );
    }

    /// One plain document per side reports exactly what `diff` does.
    #[test]
    fn one_plain_document_per_side_matches_diff(
        a in prop::collection::btree_map("[a-d]", 0..3i64, 0..4),
        b in prop::collection::btree_map("[a-d]", 0..3i64, 0..4),
    ) {
        let [a, b] = [a, b].map(|m| json(&serde_json::to_string(&m).unwrap()));
        let plain = diff(&a, &b, &DiffOptions::default());
        let set = diff_streams(&[a], &[b], &DiffOptions::default());
        let changes: Vec<_> = set
            .entries()
            .iter()
            .flat_map(|entry| match &entry.status {
                Status::Modified(d) => d.changes().to_vec(),
                other => panic!("unexpected status: {other:?}"),
            })
            .collect();
        prop_assert_eq!(changes, plain.into_changes());
    }
}

const OLD_STREAM: &str = "\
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
";

const NEW_STREAM: &str = "\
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
";

fn diff_text(old: &str, new: &str, opts: &DiffOptions) -> SetDiff {
    diff_streams(&stream(old), &stream(new), opts)
}

fn pretty(old: &str, new: &str, opts: &DiffOptions) -> String {
    render::pretty::render_set(&diff_text(old, new, opts), false)
}

#[test]
fn set_output_groups_changes_by_document() {
    assert_eq!(
        pretty(OLD_STREAM, NEW_STREAM, &DiffOptions::default()),
        r#"~ Deployment default/web
    ~ spec.replicas: 2 -> 3
~ ConfigMap app-7h2k9mt8b4 -> ConfigMap app-b5d2g8m4kf
    ~ metadata.name: "app-7h2k9mt8b4" -> "app-b5d2g8m4kf"
    ~ data.LOG_LEVEL: "info" -> "debug"
- Service old
+ Service api

5 changes in 4 documents
"#
    );
}

#[test]
fn set_summary_uses_the_singular() {
    let out = pretty("a: 1\n", "a: 2\n", &DiffOptions::default());
    assert_eq!(
        out,
        "~ document 1\n    ~ a: 1 -> 2\n\n1 change in 1 document\n"
    );
}

#[test]
fn an_empty_set_prints_no_differences() {
    let set = SetDiff::default();
    let plain = diff(&Value::Null, &Value::Null, &DiffOptions::default());
    for color in [false, true] {
        assert_eq!(
            render::pretty::render_set(&set, color),
            render::pretty::render(&plain, color)
        );
    }
}

#[test]
fn expanded_documents_list_their_leaves() {
    let service = "kind: Service\nmetadata: {name: api}\n";
    let opts = DiffOptions::default().expand(true);
    assert_eq!(
        pretty("", service, &opts),
        r#"+ Service api
    + kind: "Service"
    + metadata.name: "api"

2 changes in 1 document
"#
    );
}

#[test]
fn a_changed_root_is_shown_under_its_document() {
    assert_eq!(
        pretty("5\n", "a: 1\nb: 2\n", &DiffOptions::default()),
        "~ document 1\n    ! (root): integer 5 -> object {2 keys}\n\n1 change in 1 document\n"
    );
}

#[test]
fn control_characters_in_labels_are_escaped() {
    let old = json(r#"{"kind":"Service","metadata":{"name":"we\u001b[31mb"}}"#);
    let set = diff_streams(&[old], &[], &DiffOptions::default());
    assert_eq!(
        render::pretty::render_set(&set, false).lines().next(),
        Some(r"- Service we\u{1b}[31mb")
    );
}

#[test]
fn set_json_is_a_superset_of_the_plain_one() {
    let web = |replicas| {
        format!(
            "kind: Deployment\nmetadata: {{name: web, namespace: default}}\nspec: {{replicas: {replicas}}}\n"
        )
    };
    let set = diff_text(&web(2), &web(3), &DiffOptions::default());
    assert_eq!(
        render::json::render_set(&set, false),
        concat!(
            r#"{"summary":{"added":0,"removed":0,"changed":1,"type_changed":0,"total":1,"documents":1,"errors":0},"#,
            r#""changes":[{"document":"Deployment default/web","path":"spec.replicas","kind":"changed","old":2,"new":3}],"#,
            r#""documents":[{"document":"Deployment default/web","status":"modified"}],"errors":[]}"#
        )
    );
}

#[test]
fn set_json_reports_renamed_added_and_removed_documents() {
    let set = diff_text(OLD_STREAM, NEW_STREAM, &DiffOptions::default());
    let out: serde_json::Value =
        serde_json::from_str(&render::json::render_set(&set, true)).expect("valid json");

    let documents = out["documents"].as_array().unwrap();
    let statuses: Vec<_> = documents.iter().map(|d| d["status"].clone()).collect();
    assert_eq!(statuses, ["modified", "modified", "removed", "added"]);
    assert_eq!(documents[1]["old_document"], "ConfigMap app-7h2k9mt8b4");
    assert_eq!(documents[1]["document"], "ConfigMap app-b5d2g8m4kf");
    assert!(documents[0].get("old_document").is_none());

    let changes = out["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 5);
    assert_eq!(changes[1]["old_document"], "ConfigMap app-7h2k9mt8b4");
    let added = changes.last().unwrap();
    assert_eq!(added["document"], "Service api");
    assert_eq!(added["path"], "(root)");
    assert_eq!(added["kind"], "added");
    assert_eq!(added["new"]["metadata"]["name"], "api");
}

#[test]
fn documents_can_be_compared_from_text() {
    let opts = DiffOptions::default();
    let yaml = Some(Format::Yaml);
    assert_eq!(
        diff_documents_str(OLD_STREAM, NEW_STREAM, yaml, yaml, &opts).unwrap(),
        diff_text(OLD_STREAM, NEW_STREAM, &opts)
    );
    assert!(matches!(
        diff_documents_str("hello", OLD_STREAM, None, yaml, &opts),
        Err(Error::UnknownFormat(_))
    ));
}

#[test]
fn a_list_with_other_fields_is_not_expanded() {
    // Expanding it would drop `extra`, and the change would go unnoticed.
    let list = |extra: u8| {
        format!("kind: List\nextra: {extra}\nitems:\n- kind: A\n  metadata: {{name: x}}\n")
    };
    let set = diff_streams(
        &stream(&list(1)),
        &stream(&list(2)),
        &DiffOptions::default(),
    );
    let out = render::pretty::render_set(&set, false);
    assert_eq!(
        out,
        "~ document 1\n    ~ extra: 1 -> 2\n\n1 change in 1 document\n"
    );
}
