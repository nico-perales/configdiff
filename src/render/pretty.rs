//! Human-readable, optionally colored rendering of a diff.

use std::fmt::Write as _;

use anstyle::{AnsiColor, Color, Style};

use crate::diff::{Change, ChangeKind, Diff, Summary};
use crate::set::{Entry, SetDiff, Status};

const ADDED: Style = Style::new().fg_color(Some(Color::Ansi(AnsiColor::Green)));
const REMOVED: Style = Style::new().fg_color(Some(Color::Ansi(AnsiColor::Red)));
const CHANGED: Style = Style::new().fg_color(Some(Color::Ansi(AnsiColor::Yellow)));
const TYPE_CHANGED: Style = Style::new().fg_color(Some(Color::Ansi(AnsiColor::Magenta)));
const DIM: Style = Style::new().dimmed();
const BOLD: Style = Style::new().bold();

#[must_use]
pub fn render(diff: &Diff, color: bool) -> String {
    let mut out = String::new();

    if diff.is_empty() {
        paint(&mut out, DIM, "no differences", color);
        out.push('\n');
        return out;
    }

    for change in diff.changes() {
        render_change(&mut out, change, color);
        out.push('\n');
    }

    out.push('\n');
    render_summary(&mut out, &diff.summary(), color);
    out.push('\n');
    out
}

// One header per document, with its changes indented below.
#[must_use]
pub fn render_set(set: &SetDiff, color: bool) -> String {
    if set.is_empty() {
        return render(&Diff::default(), color);
    }

    let mut out = String::new();
    for entry in set.entries() {
        render_header(&mut out, entry, color);
        out.push('\n');
        let whole = matches!(entry.status, Status::Added(_) | Status::Removed(_));
        for change in entry.status.diff().changes() {
            // The header alone already says that a whole document came or went.
            if whole && change.path.is_root() {
                continue;
            }
            out.push_str("    ");
            render_change(&mut out, change, color);
            out.push('\n');
        }
    }

    let changes = total(&set.summary());
    let documents = set.entries().len();
    let _ = writeln!(
        out,
        "\n{changes} change{} in {documents} document{}",
        plural(changes),
        plural(documents)
    );
    out
}

fn render_header(out: &mut String, entry: &Entry, color: bool) {
    let (style, sign) = match entry.status {
        Status::Added(_) => (ADDED, "+ "),
        Status::Removed(_) => (REMOVED, "- "),
        Status::Modified(_) => (CHANGED, "~ "),
    };
    paint(out, style, sign, color);
    if let Some(old) = &entry.old_document {
        paint(out, BOLD, &printable(old), color);
        out.push(' ');
        paint(out, DIM, "->", color);
        out.push(' ');
    }
    if let Some(document) = &entry.document {
        paint(out, BOLD, &printable(document), color);
    }
}

// Labels come from the input, so nothing in them may reach the terminal raw.
fn printable(label: &str) -> String {
    let mut out = String::with_capacity(label.len());
    for c in label.chars() {
        if matches!(c, '\'' | '"' | '\\') {
            out.push(c);
        } else {
            out.extend(c.escape_debug());
        }
    }
    out
}

fn total(s: &Summary) -> usize {
    s.added + s.removed + s.changed + s.type_changed
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

fn render_change(out: &mut String, change: &Change, color: bool) {
    let path = if change.path.is_root() {
        "(root)".to_owned()
    } else {
        change.path.to_string()
    };

    match &change.kind {
        ChangeKind::Added { new } => {
            paint(out, ADDED, "+ ", color);
            paint(out, BOLD, &path, color);
            let _ = write!(out, ": {new}");
        }
        ChangeKind::Removed { old } => {
            paint(out, REMOVED, "- ", color);
            paint(out, BOLD, &path, color);
            let _ = write!(out, ": {old}");
        }
        ChangeKind::Changed { old, new } => {
            paint(out, CHANGED, "~ ", color);
            paint(out, BOLD, &path, color);
            let _ = write!(out, ": {old} ");
            paint(out, DIM, "->", color);
            let _ = write!(out, " {new}");
        }
        ChangeKind::TypeChanged { old, new } => {
            paint(out, TYPE_CHANGED, "! ", color);
            paint(out, BOLD, &path, color);
            out.push_str(": ");
            paint(out, DIM, old.type_name(), color);
            let _ = write!(out, " {old} ");
            paint(out, DIM, "->", color);
            out.push(' ');
            paint(out, DIM, new.type_name(), color);
            let _ = write!(out, " {new}");
        }
    }
}

fn render_summary(out: &mut String, s: &Summary, color: bool) {
    let total = total(s);
    let _ = write!(out, "{total} change{}: ", plural(total));

    let mut parts: Vec<(Style, String)> = Vec::new();
    if s.added > 0 {
        parts.push((ADDED, format!("+{}", s.added)));
    }
    if s.removed > 0 {
        parts.push((REMOVED, format!("-{}", s.removed)));
    }
    if s.changed > 0 {
        parts.push((CHANGED, format!("~{}", s.changed)));
    }
    if s.type_changed > 0 {
        parts.push((TYPE_CHANGED, format!("!{}", s.type_changed)));
    }

    for (i, (style, text)) in parts.iter().enumerate() {
        if i > 0 {
            out.push_str("  ");
        }
        paint(out, *style, text, color);
    }
}

fn paint(out: &mut String, style: Style, text: &str, color: bool) {
    if color {
        let _ = write!(out, "{style}{text}{style:#}");
    } else {
        out.push_str(text);
    }
}
