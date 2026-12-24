//! The configdiff command-line interface.

use std::io::{IsTerminal, Read, Write};
use std::path::Path as FsPath;
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use clap::{Parser, ValueEnum};

use configdiff::render::{json, pretty};
use configdiff::{
    ArrayStrategy, Change, ChangeKind, Diff, DiffOptions, Format, OpaqueChange, SetDiff, Status,
    Value, diff, diff_streams, parse_stream_auto,
};

#[derive(Debug, Parser)]
#[command(name = "configdiff", version, about, long_about = None)]
#[allow(clippy::struct_excessive_bools)]
struct Cli {
    /// The original file (use `-` for stdin; only one input can be `-`).
    old: String,

    /// The updated file (use `-` for stdin; only one input can be `-`).
    new: String,

    /// Force the format of both inputs.
    #[arg(short, long, value_enum)]
    format: Option<FormatArg>,

    /// Force the format of the OLD input (overrides `--format`).
    #[arg(long, value_enum)]
    old_format: Option<FormatArg>,

    /// Force the format of the NEW input (overrides `--format`).
    #[arg(long, value_enum)]
    new_format: Option<FormatArg>,

    /// Output format.
    #[arg(short, long, value_enum, default_value_t = OutputArg::Pretty)]
    output: OutputArg,

    /// When to colorize pretty output.
    #[arg(long, value_enum, default_value_t = ColorArg::Auto)]
    color: ColorArg,

    /// Ignore paths matching this glob (repeatable).
    #[arg(long = "ignore", value_name = "GLOB")]
    ignore: Vec<String>,

    /// Array diffing strategy.
    #[arg(long = "array", value_enum, default_value_t = ArrayArg::Auto)]
    array: ArrayArg,

    /// Key field for matching array-of-table elements (repeatable). Implies keyed.
    #[arg(long = "array-key", value_name = "KEY")]
    array_key: Vec<String>,

    /// Treat each input as a set of documents, even with one per side.
    #[arg(long)]
    documents: bool,

    /// Treat integers and floats with equal value as equal (`1` == `1.0`).
    #[arg(long)]
    loose_numbers: bool,

    /// Absolute tolerance when comparing floating-point numbers.
    #[arg(long, value_name = "EPSILON")]
    float_tolerance: Option<f64>,

    /// Expand added/removed subtrees, reporting each leaf on its own line.
    #[arg(long)]
    expand: bool,

    /// Only exit non-zero on these change kinds (repeatable).
    #[arg(long = "fail-on", value_enum, value_name = "KIND")]
    fail_on: Vec<FailKind>,

    /// Suppress output; communicate only through the exit code.
    #[arg(short, long)]
    quiet: bool,

    /// Always exit 0, even when the documents differ.
    #[arg(long)]
    exit_zero: bool,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum FormatArg {
    Json,
    Toml,
    Yaml,
    Ini,
    Env,
}

impl From<FormatArg> for Format {
    fn from(f: FormatArg) -> Self {
        match f {
            FormatArg::Json => Format::Json,
            FormatArg::Toml => Format::Toml,
            FormatArg::Yaml => Format::Yaml,
            FormatArg::Ini => Format::Ini,
            FormatArg::Env => Format::Dotenv,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum FailKind {
    Added,
    Removed,
    Changed,
    TypeChanged,
}

impl FailKind {
    fn matches(self, kind: &ChangeKind) -> bool {
        matches!(
            (self, kind),
            (FailKind::Added, ChangeKind::Added { .. })
                | (FailKind::Removed, ChangeKind::Removed { .. })
                | (FailKind::Changed, ChangeKind::Changed { .. })
                | (FailKind::TypeChanged, ChangeKind::TypeChanged { .. })
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum OutputArg {
    Pretty,
    Json,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum ColorArg {
    Auto,
    Always,
    Never,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum ArrayArg {
    Auto,
    Lcs,
    Positional,
    Keyed,
}

impl From<ArrayArg> for ArrayStrategy {
    fn from(a: ArrayArg) -> Self {
        match a {
            ArrayArg::Auto => ArrayStrategy::Auto,
            ArrayArg::Lcs => ArrayStrategy::Lcs,
            ArrayArg::Positional => ArrayStrategy::Positional,
            ArrayArg::Keyed => ArrayStrategy::Keyed,
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(&cli) {
        Ok(differs) => {
            if differs && !cli.exit_zero {
                ExitCode::from(1)
            } else {
                ExitCode::SUCCESS
            }
        }
        Err(err) => {
            eprintln!("configdiff: {err:#}");
            ExitCode::from(2)
        }
    }
}

// Runs the diff; returns Ok(true) when the documents differ.
fn run(cli: &Cli) -> Result<bool> {
    if cli.old == "-" && cli.new == "-" {
        bail!("only one input can be read from stdin");
    }

    let old_src = read_input(&cli.old)?;
    let new_src = read_input(&cli.new)?;

    let old_fmt = resolve_format(cli.old_format.or(cli.format), &cli.old);
    let new_fmt = resolve_format(cli.new_format.or(cli.format), &cli.new);

    let old = parse_stream_auto(&old_src, old_fmt)
        .with_context(|| format!("failed to parse {}", label(&cli.old)))?;
    let new = parse_stream_auto(&new_src, new_fmt)
        .with_context(|| format!("failed to parse {}", label(&cli.new)))?;

    let opts = build_options(cli)?;
    let outcome = if cli.documents || is_set(&old) || is_set(&new) {
        Outcome::Set(diff_streams(&old, &new, &opts))
    } else {
        Outcome::Single(diff(&only_document(old), &only_document(new), &opts))
    };

    if !cli.quiet {
        let rendered = match cli.output {
            OutputArg::Pretty => outcome.pretty(use_color(cli.color)),
            OutputArg::Json => outcome.json() + "\n",
        };
        let mut stdout = std::io::stdout().lock();
        if let Err(e) = stdout.write_all(rendered.as_bytes()) {
            if e.kind() != std::io::ErrorKind::BrokenPipe {
                return Err(e).context("failed to write output");
            }
        }
    }

    Ok(outcome.should_fail(&cli.fail_on))
}

// Null documents (an empty file, a trailing `---`) do not make a set.
fn is_set(stream: &[Value]) -> bool {
    stream.iter().filter(|v| **v != Value::Null).count() > 1
}

fn only_document(stream: Vec<Value>) -> Value {
    stream
        .into_iter()
        .find(|v| *v != Value::Null)
        .unwrap_or(Value::Null)
}

enum Outcome {
    Single(Diff),
    Set(SetDiff),
}

impl Outcome {
    fn pretty(&self, color: bool) -> String {
        match self {
            Outcome::Single(d) => pretty::render(d, color),
            Outcome::Set(set) => pretty::render_set(set, color),
        }
    }

    fn json(&self) -> String {
        match self {
            Outcome::Single(d) => json::render(d, true),
            Outcome::Set(set) => json::render_set(set, true),
        }
    }

    // No gates => any change counts; with gates => only listed kinds count.
    fn should_fail(&self, fail_on: &[FailKind]) -> bool {
        let gated = |changes: &[Change]| {
            changes
                .iter()
                .any(|c| fail_on.iter().any(|k| k.matches(&c.kind)))
        };
        match self {
            Outcome::Single(d) if fail_on.is_empty() => !d.is_empty(),
            Outcome::Single(d) => gated(d.changes()),
            Outcome::Set(set) if fail_on.is_empty() => !set.is_empty(),
            Outcome::Set(set) => set.entries().iter().any(|entry| match &entry.status {
                Status::Added(d) | Status::Removed(d) | Status::Modified(d) => gated(d.changes()),
                Status::Opaque { change, .. } => match change {
                    OpaqueChange::Added => fail_on.contains(&FailKind::Added),
                    OpaqueChange::Removed => fail_on.contains(&FailKind::Removed),
                    OpaqueChange::Differs => fail_on.contains(&FailKind::Changed),
                    _ => true,
                },
                // `Status` may grow; an unknown one must not pass a gate unnoticed.
                _ => true,
            }),
        }
    }
}

fn build_options(cli: &Cli) -> Result<DiffOptions> {
    // `--array-key` on its own implies keyed matching (the strategy is left at
    // its default), so the user need not also pass `--array keyed`.
    let strategy = if !cli.array_key.is_empty() && cli.array == ArrayArg::Auto {
        ArrayStrategy::Keyed
    } else {
        cli.array.into()
    };

    let opts = DiffOptions::default()
        .numbers_loose(cli.loose_numbers)
        .float_tolerance(cli.float_tolerance)
        .array_strategy(strategy)
        .array_keys(cli.array_key.clone())
        .expand(cli.expand)
        .ignore(&cli.ignore)
        .context("invalid --ignore pattern")?;

    Ok(opts)
}

// Reads a file, or stdin when spec is `-`.
fn read_input(spec: &str) -> Result<String> {
    if spec == "-" {
        let mut buf = String::new();
        std::io::stdin()
            .read_to_string(&mut buf)
            .context("failed to read from stdin")?;
        Ok(buf)
    } else {
        std::fs::read_to_string(spec).with_context(|| format!("failed to read {spec}"))
    }
}

fn resolve_format(explicit: Option<FormatArg>, spec: &str) -> Option<Format> {
    explicit.map(Into::into).or_else(|| {
        if spec == "-" {
            None
        } else {
            Format::from_path(FsPath::new(spec))
        }
    })
}

fn label(spec: &str) -> String {
    if spec == "-" {
        "<stdin>".to_owned()
    } else {
        spec.to_owned()
    }
}

fn use_color(when: ColorArg) -> bool {
    match when {
        ColorArg::Always => true,
        ColorArg::Never => false,
        ColorArg::Auto => std::env::var_os("NO_COLOR").is_none() && std::io::stdout().is_terminal(),
    }
}
