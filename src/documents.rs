//! Pairs the documents of two streams and diffs each pair.

use std::collections::HashMap;
use std::fmt::Write as _;

use crate::diff::{diff, whole_added, whole_removed};
use crate::options::DiffOptions;
use crate::set::{Entry, SetDiff, Status};
use crate::value::Value;

#[must_use]
pub fn diff_streams(old: &[Value], new: &[Value], opts: &DiffOptions) -> SetDiff {
    let mut old = prepare(old);
    let mut new = prepare(new);
    let mut pairing = Pairing::new(old.len(), new.len());
    pairing.by_identity(&mut old, &mut new);
    pairing.by_order(&old, &new);

    let mut entries = Vec::new();
    for (doc, slot) in old.iter().zip(&pairing.old) {
        if let Slot::Paired(j) = *slot {
            let changes = diff(doc.value, new[j].value, opts);
            if !changes.is_empty() {
                let (label, old_label) = (new[j].label(), doc.label());
                entries.push(Entry {
                    old_document: (old_label != label).then_some(old_label),
                    document: Some(label),
                    status: Status::Modified(changes),
                });
            }
        } else {
            let changes = whole_removed(doc.value, opts);
            if !changes.is_empty() {
                entries.push(lone_entry(doc, Status::Removed(changes)));
            }
        }
    }
    for (doc, slot) in new.iter().zip(&pairing.new) {
        if !matches!(slot, Slot::Paired(_)) {
            let changes = whole_added(doc.value, opts);
            if !changes.is_empty() {
                entries.push(lone_entry(doc, Status::Added(changes)));
            }
        }
    }
    SetDiff { entries }
}

fn lone_entry(doc: &Doc, status: Status) -> Entry {
    Entry {
        document: Some(doc.label()),
        old_document: None,
        status,
    }
}

// What makes a Kubernetes resource the same one on both sides. `apiVersion` is
// left out on purpose, so an upgrade shows as a change and not as a new resource.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Identity<'a> {
    kind: &'a str,
    namespace: Option<&'a str>,
    name: &'a str,
}

struct Doc<'a> {
    value: &'a Value,
    identity: Option<Identity<'a>>,
    // 1-based position in the stream, and inside a `List` when it came from one.
    position: usize,
    item: Option<usize>,
    // 1-based position among the documents that share its identity, if any do.
    duplicate: Option<usize>,
}

impl<'a> Doc<'a> {
    fn new(value: &'a Value, position: usize, item: Option<usize>) -> Self {
        Doc {
            value,
            identity: identity_of(value),
            position,
            item,
            duplicate: None,
        }
    }

    fn label(&self) -> String {
        let Some(id) = &self.identity else {
            return match self.item {
                Some(item) => format!("document {}, item {item}", self.position),
                None => format!("document {}", self.position),
            };
        };
        let mut label = match id.namespace {
            Some(namespace) => format!("{} {namespace}/{}", id.kind, id.name),
            None => format!("{} {}", id.kind, id.name),
        };
        if let Some(k) = self.duplicate {
            let _ = write!(label, " #{k}");
        }
        label
    }
}

// Drops null documents and replaces each `List` by its items.
fn prepare(stream: &[Value]) -> Vec<Doc<'_>> {
    let mut docs = Vec::with_capacity(stream.len());
    for (i, value) in stream.iter().enumerate() {
        if let Some(items) = list_items(value) {
            for (j, item) in items.iter().enumerate() {
                if *item != Value::Null {
                    docs.push(Doc::new(item, i + 1, Some(j + 1)));
                }
            }
        } else if *value != Value::Null {
            docs.push(Doc::new(value, i + 1, None));
        }
    }
    docs
}

fn list_items(value: &Value) -> Option<&[Value]> {
    let object = value.as_object()?;
    if non_empty_str(object.get("kind"))? != "List" {
        return None;
    }
    object.get("items")?.as_array()
}

fn identity_of(value: &Value) -> Option<Identity<'_>> {
    let object = value.as_object()?;
    let metadata = object.get("metadata")?.as_object()?;
    // Helm renders an unset value as null or "", and Kubernetes reads both as
    // absent; any other type is not a namespace.
    let namespace = match metadata.get("namespace") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.as_str()).filter(|s| !s.is_empty()),
        Some(_) => return None,
    };
    Some(Identity {
        kind: non_empty_str(object.get("kind"))?,
        namespace,
        name: non_empty_str(metadata.get("name"))?,
    })
}

fn non_empty_str(value: Option<&Value>) -> Option<&str> {
    match value {
        Some(Value::String(s)) if !s.is_empty() => Some(s),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Slot {
    // Still looking for a partner.
    Open,
    // Left over from a group of duplicates: it stays alone.
    Closed,
    // Index of its partner on the other side.
    Paired(usize),
}

struct Pairing {
    old: Vec<Slot>,
    new: Vec<Slot>,
}

impl Pairing {
    fn new(old: usize, new: usize) -> Self {
        Pairing {
            old: vec![Slot::Open; old],
            new: vec![Slot::Open; new],
        }
    }

    fn pair(&mut self, i: usize, j: usize) {
        self.old[i] = Slot::Paired(j);
        self.new[j] = Slot::Paired(i);
    }

    // Same kind, namespace and name. An identity repeated on either side pairs in
    // order within its group, and what is left over never reaches later passes.
    fn by_identity(&mut self, old: &mut [Doc], new: &mut [Doc]) {
        let mut groups: HashMap<Identity, (Vec<usize>, Vec<usize>)> = HashMap::new();
        for (i, doc) in old.iter().enumerate() {
            if let Some(id) = doc.identity {
                groups.entry(id).or_default().0.push(i);
            }
        }
        for (j, doc) in new.iter().enumerate() {
            if let Some(id) = doc.identity {
                groups.entry(id).or_default().1.push(j);
            }
        }
        for (olds, news) in groups.into_values() {
            if olds.len() > 1 || news.len() > 1 {
                for (k, &i) in olds.iter().enumerate() {
                    old[i].duplicate = Some(k + 1);
                    self.old[i] = Slot::Closed;
                }
                for (k, &j) in news.iter().enumerate() {
                    new[j].duplicate = Some(k + 1);
                    self.new[j] = Slot::Closed;
                }
            }
            for (&i, &j) in olds.iter().zip(&news) {
                self.pair(i, j);
            }
        }
    }

    // Documents without an identity: the first with the first, and so on.
    fn by_order(&mut self, old: &[Doc], new: &[Doc]) {
        let anonymous = |docs: &[Doc]| -> Vec<usize> {
            (0..docs.len())
                .filter(|&i| docs[i].identity.is_none())
                .collect()
        };
        for (i, j) in anonymous(old).into_iter().zip(anonymous(new)) {
            self.pair(i, j);
        }
    }
}
