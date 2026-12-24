//! Multi-document streams: reading, pairing and rendering, through the public API.

use configdiff::{
    ChangeKind, DiffOptions, Format, SetDiff, Status, Value, diff_streams, parse, parse_auto,
    parse_stream, parse_stream_auto,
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
    let set = diff_streams(&[list.clone()], items, &DiffOptions::default());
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
