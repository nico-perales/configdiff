//! Machine-readable JSON rendering of a diff.

use serde_json::{Map, Value as Json, json};

use crate::diff::{Change, ChangeKind, Diff};
use crate::set::{Entry, SetDiff, Status};

#[must_use]
pub fn render(diff: &Diff, pretty: bool) -> String {
    let s = diff.summary();
    let total = s.added + s.removed + s.changed + s.type_changed;

    let changes: Vec<Json> = diff.changes().iter().map(change_to_json).collect();

    let doc = json!({
        "summary": {
            "added": s.added,
            "removed": s.removed,
            "changed": s.changed,
            "type_changed": s.type_changed,
            "total": total,
        },
        "changes": changes,
    });

    write_json(&doc, pretty)
}

// The same shape as `render`, plus which document each change belongs to.
#[must_use]
pub fn render_set(set: &SetDiff, pretty: bool) -> String {
    let s = set.summary();
    let total = s.added + s.removed + s.changed + s.type_changed;

    let mut changes: Vec<Json> = Vec::new();
    let mut documents: Vec<Json> = Vec::new();
    for entry in set.entries() {
        for change in entry.status.diff().changes() {
            let mut obj = labels(entry);
            insert_change(&mut obj, change);
            changes.push(Json::Object(obj));
        }
        let status = match entry.status {
            Status::Added(_) => "added",
            Status::Removed(_) => "removed",
            Status::Modified(_) => "modified",
        };
        let mut obj = labels(entry);
        obj.insert("status".into(), status.into());
        documents.push(Json::Object(obj));
    }

    let doc = json!({
        "summary": {
            "added": s.added,
            "removed": s.removed,
            "changed": s.changed,
            "type_changed": s.type_changed,
            "total": total,
            "documents": documents.len(),
            "errors": 0,
        },
        "changes": changes,
        "documents": documents,
        "errors": [],
    });
    write_json(&doc, pretty)
}

fn labels(entry: &Entry) -> Map<String, Json> {
    let mut obj = Map::new();
    if let Some(document) = &entry.document {
        obj.insert("document".into(), document.as_str().into());
    }
    if let Some(old) = &entry.old_document {
        obj.insert("old_document".into(), old.as_str().into());
    }
    obj
}

fn write_json(doc: &Json, pretty: bool) -> String {
    if pretty {
        serde_json::to_string_pretty(doc).unwrap_or_default()
    } else {
        serde_json::to_string(doc).unwrap_or_default()
    }
}

fn change_to_json(change: &Change) -> Json {
    let mut obj = Map::new();
    insert_change(&mut obj, change);
    Json::Object(obj)
}

fn insert_change(obj: &mut Map<String, Json>, change: &Change) {
    obj.insert("path".into(), Json::String(change.path.to_string()));
    match &change.kind {
        ChangeKind::Added { new } => {
            obj.insert("kind".into(), "added".into());
            obj.insert("new".into(), to_json(new));
        }
        ChangeKind::Removed { old } => {
            obj.insert("kind".into(), "removed".into());
            obj.insert("old".into(), to_json(old));
        }
        ChangeKind::Changed { old, new } => {
            obj.insert("kind".into(), "changed".into());
            obj.insert("old".into(), to_json(old));
            obj.insert("new".into(), to_json(new));
        }
        ChangeKind::TypeChanged { old, new } => {
            obj.insert("kind".into(), "type_changed".into());
            obj.insert("old_type".into(), old.type_name().into());
            obj.insert("new_type".into(), new.type_name().into());
            obj.insert("old".into(), to_json(old));
            obj.insert("new".into(), to_json(new));
        }
    }
}

fn to_json(value: &crate::Value) -> Json {
    serde_json::to_value(value).unwrap_or(Json::Null)
}
