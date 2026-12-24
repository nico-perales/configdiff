//! Multi-document streams: reading, pairing and rendering, through the public API.

use configdiff::{Format, Value, parse, parse_auto, parse_stream, parse_stream_auto};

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
