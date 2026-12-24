//! The result of comparing two sets of documents.

use crate::diff::{Diff, Summary};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SetDiff {
    pub(crate) entries: Vec<Entry>,
}

// One document that differs. `old_document` is set only when the label changed.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Entry {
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

    #[must_use]
    pub fn summary(&self) -> Summary {
        let mut total = Summary::default();
        for entry in &self.entries {
            let s = entry.status.diff().summary();
            total.added += s.added;
            total.removed += s.removed;
            total.changed += s.changed;
            total.type_changed += s.type_changed;
        }
        total
    }
}

impl Status {
    pub(crate) fn diff(&self) -> &Diff {
        match self {
            Status::Added(diff) | Status::Removed(diff) | Status::Modified(diff) => diff,
        }
    }
}
