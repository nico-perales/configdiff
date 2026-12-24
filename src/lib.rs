//! configdiff: semantic diff for config files (TOML/YAML/JSON/INI/.env).

mod diff;
mod dirs;
mod documents;
mod error;
mod links;
mod options;
mod parse;
mod path;
mod set;
mod value;
mod walk;

pub mod render;

pub use diff::{Change, ChangeKind, Diff, Summary, diff};
pub use dirs::{DirOptions, diff_dirs};
pub use documents::{diff_documents_str, diff_streams};
pub use error::Error;
pub use options::{ArrayStrategy, DiffOptions};
pub use parse::{Format, parse, parse_auto, parse_stream, parse_stream_auto};
pub use path::{Path, Segment};
pub use set::{Entry, OpaqueChange, OpaqueKind, SetDiff, Status};
pub use value::{Map, Value};

// Parse two documents (inferring format when not given) and diff them.
pub fn diff_str(
    old: &str,
    new: &str,
    old_format: Option<Format>,
    new_format: Option<Format>,
    opts: &DiffOptions,
) -> Result<Diff, Error> {
    let old = parse_auto(old, old_format)?;
    let new = parse_auto(new, new_format)?;
    Ok(diff(&old, &new, opts))
}
