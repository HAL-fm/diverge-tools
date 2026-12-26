//! Where a mapping document comes from.
//!
//! The reference read a path from the environment's filesystem and treated a missing file as "not
//! customised". Both of those are ambient authority, so they are a trait here: a caller supplies a source, a
//! source says whether it is present, and the crate never touches a path.

use std::fmt;

/// Why a source could not be read.
///
/// A newtype rather than an enum: the source is implemented outside this crate, and a filesystem and a
/// database have nothing in common to enumerate. [`SourceError::new`] is public so an implementation can
/// build one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceError(String);

impl SourceError {
    /// Wrap a description.
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }

    /// The description.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SourceError {}

/// A place a mapping document can be read from.
///
/// The distinction that matters is between *absent* and *unreadable*: a deployment that has not configured a
/// map is not a failure (`Ok(None)`), while a file that exists and cannot be read, or a database that is
/// down, is (`Err`). The reference drew the same line with `os.IsNotExist`, and getting it wrong is how a
/// broken configuration silently falls back to a table the operator did not write.
pub trait MapSource {
    /// A name for error reports.
    fn name(&self) -> &str;

    /// The document's text, or `None` when this source is not present.
    ///
    /// # Errors
    ///
    /// [`SourceError`] when the source is present but unreadable.
    fn read(&self) -> Result<Option<String>, SourceError>;
}

/// A source that holds its document in memory: a fixture, a command-line flag, a value fetched by a caller
/// that owns the I/O.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextSource {
    name: String,
    text: Option<String>,
}

impl TextSource {
    /// A source holding a document.
    #[must_use]
    pub fn new(name: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            text: Some(text.into()),
        }
    }

    /// A source that is not present — the "no map configured" case.
    #[must_use]
    pub fn absent(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            text: None,
        }
    }
}

impl MapSource for TextSource {
    fn name(&self) -> &str {
        &self.name
    }

    fn read(&self) -> Result<Option<String>, SourceError> {
        Ok(self.text.clone())
    }
}
