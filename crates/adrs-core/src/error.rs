//! Error types for adrs-core.

use std::path::PathBuf;

/// A boxed error kept as the source of [`Error::TemplateError`] and
/// [`Error::ConfigError`].
pub type BoxError = Box<dyn std::error::Error + Send + Sync + 'static>;

/// Result type alias using the library's error type.
pub type Result<T> = std::result::Result<T, Error>;

/// Errors that can occur when working with ADRs.
///
/// Messages describe what went wrong and leave out front-end advice such as
/// which command to run; the CLI and the MCP server add their own.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The ADR directory was not found.
    #[error("ADR directory not found")]
    AdrDirNotFound,

    /// The ADR directory already exists.
    #[error("ADR directory already exists: {0}")]
    AdrDirExists(PathBuf),

    /// An ADR was not found.
    #[error("ADR not found: {0}")]
    AdrNotFound(String),

    /// Multiple ADRs matched a query.
    #[error("Multiple ADRs match '{query}': {matches:?}")]
    AmbiguousAdr {
        /// The query string that matched more than one ADR.
        query: String,
        /// Human-readable identifiers of the ADRs that matched.
        matches: Vec<String>,
    },

    /// Invalid ADR number.
    #[error("Invalid ADR number: {0}")]
    InvalidNumber(String),

    /// Invalid ADR format (parsing failed).
    #[error("Invalid ADR format in {path}: {reason}")]
    InvalidFormat {
        /// Path to the ADR file that failed to parse.
        path: PathBuf,
        /// Why parsing failed.
        reason: String,
    },

    /// Missing required field in ADR.
    #[error("Missing required field '{field}' in {path}")]
    MissingField {
        /// Path to the ADR file missing the field.
        path: PathBuf,
        /// Name of the required field that was missing.
        field: String,
    },

    /// Invalid status value.
    #[error("Invalid status: {0}")]
    InvalidStatus(String),

    /// A link that can't be made, such as an ADR linked to itself.
    #[error("Invalid link: {0}")]
    InvalidLink(String),

    /// `Repository::renumber`'s `from` number matched more than one record
    /// and no file was given to disambiguate.
    #[error(
        "ADR {number} is ambiguous: {} records are numbered {number} ({candidates:?})",
        candidates.len()
    )]
    AmbiguousRenumberSource {
        /// The ambiguous source number.
        number: u32,
        /// Paths of every record numbered `number`.
        candidates: Vec<String>,
    },

    /// `Repository::renumber`'s `file` did not match any record numbered `from`.
    #[error("{file} does not match any ADR numbered {number}. Candidates: {candidates:?}")]
    RenumberFileMismatch {
        /// The source number `file` was expected to disambiguate.
        number: u32,
        /// The file path given.
        file: PathBuf,
        /// Paths of every record numbered `number`.
        candidates: Vec<String>,
    },

    /// `Repository::renumber`'s `to` number is already used by another record.
    #[error(
        "ADR {to} is already used by '{occupant_title}' ({occupant_path}); try {suggestion} instead"
    )]
    RenumberTargetOccupied {
        /// The requested destination number.
        to: u32,
        /// Title of the record currently occupying `to`.
        occupant_title: String,
        /// Path of the record currently occupying `to`.
        occupant_path: PathBuf,
        /// The smallest free number, offered as a suggestion.
        suggestion: u32,
    },

    /// Template not found.
    #[error("Template not found: {0}")]
    TemplateNotFound(String),

    /// A template could not be parsed or rendered.
    #[error("Template error: {message}")]
    TemplateError {
        /// What was being done when the error occurred.
        message: String,
        /// The underlying error, if any.
        #[source]
        source: Option<BoxError>,
    },

    /// The configuration is invalid or could not be read or written.
    #[error("Configuration error: {message}")]
    ConfigError {
        /// What is wrong with the configuration.
        message: String,
        /// The underlying error, if any.
        #[source]
        source: Option<BoxError>,
    },

    /// I/O error.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// YAML parsing error.
    #[error("YAML error: {0}")]
    Yaml(#[from] serde_norway::Error),

    /// TOML parsing error.
    #[error("TOML error: {0}")]
    Toml(#[from] toml::de::Error),
}

impl Error {
    /// A configuration error with no underlying source.
    pub(crate) fn config(message: impl Into<String>) -> Self {
        Self::ConfigError {
            message: message.into(),
            source: None,
        }
    }

    /// A configuration error caused by `source`.
    pub(crate) fn config_from(
        message: impl Into<String>,
        source: impl std::error::Error + Send + Sync + 'static,
    ) -> Self {
        Self::ConfigError {
            message: message.into(),
            source: Some(Box::new(source)),
        }
    }

    /// A template error caused by `source`.
    pub(crate) fn template_from(
        message: impl Into<String>,
        source: impl std::error::Error + Send + Sync + 'static,
    ) -> Self {
        Self::TemplateError {
            message: message.into(),
            source: Some(Box::new(source)),
        }
    }
}
