//! The result of comparing two sets of documents.

use crate::diff::{Change, Diff, Summary};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SetDiff {
    pub(crate) entries: Vec<Entry>,
}

// One document or file that differs, or a file that could not be compared. `file`
// is set only when comparing directories, and `old_document` only when the label
// changed.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Entry {
    pub file: Option<String>,
    pub document: Option<String>,
    pub old_document: Option<String>,
    pub status: Status,
}

#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Status {
    Added(Diff),
    Removed(Diff),
    Modified(Diff),
    // Compared without looking at its values.
    Opaque {
        change: OpaqueChange,
        kind: OpaqueKind,
    },
    // Could not be read or parsed; the message of each side that failed.
    Invalid {
        old: Option<String>,
        new: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum OpaqueChange {
    Added,
    Removed,
    Differs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum OpaqueKind {
    // Not a config format: compared byte by byte.
    Bytes,
    // Does not parse and holds `{{`: compared as text.
    Template,
    // A link that is not followed: compared by its target.
    Symlink,
    // A FIFO, socket or device: never read.
    Special,
}

impl SetDiff {
    #[must_use]
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    // Whether some file could not be compared, so the result is incomplete.
    #[must_use]
    pub fn has_errors(&self) -> bool {
        self.entries
            .iter()
            .any(|entry| matches!(entry.status, Status::Invalid { .. }))
    }

    // Opaque entries count as one change each; invalid ones as none.
    #[must_use]
    pub fn summary(&self) -> Summary {
        let mut total = Summary::default();
        for entry in &self.entries {
            match &entry.status {
                Status::Added(diff) | Status::Removed(diff) | Status::Modified(diff) => {
                    let s = diff.summary();
                    total.added += s.added;
                    total.removed += s.removed;
                    total.changed += s.changed;
                    total.type_changed += s.type_changed;
                }
                Status::Opaque { change, .. } => match change {
                    OpaqueChange::Added => total.added += 1,
                    OpaqueChange::Removed => total.removed += 1,
                    OpaqueChange::Differs => total.changed += 1,
                },
                Status::Invalid { .. } => {}
            }
        }
        total
    }
}

impl Entry {
    // The message of each side that failed, old first.
    pub(crate) fn errors(&self) -> impl Iterator<Item = (&'static str, &str)> {
        let (old, new) = match &self.status {
            Status::Invalid { old, new } => (old.as_deref(), new.as_deref()),
            _ => (None, None),
        };
        old.map(|m| ("old", m))
            .into_iter()
            .chain(new.map(|m| ("new", m)))
    }
}

impl Status {
    pub(crate) fn changes(&self) -> &[Change] {
        match self {
            Status::Added(diff) | Status::Removed(diff) | Status::Modified(diff) => diff.changes(),
            Status::Opaque { .. } | Status::Invalid { .. } => &[],
        }
    }
}
