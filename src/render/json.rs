//! Machine-readable JSON rendering of a diff.

use serde_json::{Map, Value as Json, json};

use crate::diff::{Change, ChangeKind, Diff};
use crate::path::Path;
use crate::set::{Entry, OpaqueChange, OpaqueKind, SetDiff, Status};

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

// The same shape as `render`, plus which file and document each change belongs to.
#[must_use]
pub fn render_set(set: &SetDiff, pretty: bool) -> String {
    let s = set.summary();
    let total = s.added + s.removed + s.changed + s.type_changed;

    let mut changes: Vec<Json> = Vec::new();
    let mut documents: Vec<Json> = Vec::new();
    let mut errors: Vec<Json> = Vec::new();
    for entry in set.entries() {
        for change in entry.status.changes() {
            let mut obj = labels(entry);
            insert_change(&mut obj, change);
            changes.push(Json::Object(obj));
        }
        for (side, message) in entry.errors() {
            let mut obj = labels(entry);
            obj.insert("side".into(), side.into());
            obj.insert("message".into(), message.into());
            errors.push(Json::Object(obj));
        }
        let mut obj = labels(entry);
        let status = match entry.status {
            Status::Added(_) => "added",
            Status::Removed(_) => "removed",
            Status::Modified(_) => "modified",
            Status::Invalid { .. } => "invalid",
            Status::Opaque { change, kind } => {
                let (status, change_kind) = match change {
                    OpaqueChange::Added => ("added", "added"),
                    OpaqueChange::Removed => ("removed", "removed"),
                    OpaqueChange::Differs => ("modified", "changed"),
                };
                let mut root = labels(entry);
                root.insert("path".into(), Path::root().to_string().into());
                root.insert("kind".into(), change_kind.into());
                root.insert("opaque".into(), opaque_name(kind).into());
                changes.push(Json::Object(root));
                status
            }
        };
        obj.insert("status".into(), status.into());
        if let Status::Opaque { kind, .. } = entry.status {
            obj.insert("opaque".into(), opaque_name(kind).into());
        }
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
            "errors": errors.len(),
        },
        "changes": changes,
        "documents": documents,
        "errors": errors,
    });
    write_json(&doc, pretty)
}

fn opaque_name(kind: OpaqueKind) -> &'static str {
    match kind {
        OpaqueKind::Bytes => "bytes",
        OpaqueKind::Template => "template",
        OpaqueKind::Symlink => "symlink",
        OpaqueKind::Special => "special",
    }
}

fn labels(entry: &Entry) -> Map<String, Json> {
    let mut obj = Map::new();
    if let Some(file) = &entry.file {
        obj.insert("file".into(), file.as_str().into());
    }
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
