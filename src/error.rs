//! The crate's error type.

// The message already carries the full detail, so no variant exposes `source()`;
// otherwise callers that print the whole chain would show it twice.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error("could not determine format for {0}: pass one explicitly")]
    UnknownFormat(String),

    #[error("JSON parse error: {0}")]
    Json(serde_json::Error),

    #[error("{}", toml_message(.0))]
    Toml(toml::de::Error),

    #[error("YAML parse error: {0}")]
    Yaml(serde_norway::Error),

    #[error("INI parse error: {0}")]
    Ini(ini::ParseError),

    #[error("{0}")]
    Glob(globset::Error),

    #[error("I/O error: {0}")]
    Io(std::io::Error),

    #[error("cannot read directory {0}: {1}")]
    Directory(String, std::io::Error),
}

// `toml` writes its own prefix, but only when the error has a position.
fn toml_message(e: &toml::de::Error) -> String {
    let message = e.to_string();
    let message = message.trim_end();
    if message.starts_with("TOML parse error") {
        message.to_owned()
    } else {
        format!("TOML parse error: {message}")
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::Json(e)
    }
}

impl From<toml::de::Error> for Error {
    fn from(e: toml::de::Error) -> Self {
        Error::Toml(e)
    }
}

impl From<serde_norway::Error> for Error {
    fn from(e: serde_norway::Error) -> Self {
        Error::Yaml(e)
    }
}

impl From<ini::ParseError> for Error {
    fn from(e: ini::ParseError) -> Self {
        Error::Ini(e)
    }
}

impl From<globset::Error> for Error {
    fn from(e: globset::Error) -> Self {
        Error::Glob(e)
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}
