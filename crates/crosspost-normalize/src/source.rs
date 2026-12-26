//! Where a capability table comes from.
//!
//! The table is the operator's data. This crate owns no filesystem and reads no environment, so a
//! deployment implements [`CapabilitySource`] over whatever it configures - a checked-in document,
//! a policy service, a database - and hands the entries to [`crate::Normalizer::table_from_source`].
//! [`MemoryCapabilities`] exists so a test can run without a source, and so a caller can assemble
//! entries before it has one.
//!
//! A source is read once per table. A source that answers differently on a second read is a
//! deployment's business; what this crate promises is that one table produces one plan.

use std::fmt;

use crate::Capability;

/// Why a capability source could not answer.
///
/// A source failure is a failure to read the table, so it is an [`crate::Error::Source`] and no
/// dispatch is produced: a plan from half a table would be a plan that silently skipped targets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceError {
    message: String,
}

impl SourceError {
    /// A source failure with an operator-readable description.
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    /// The description the source gave.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for SourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for SourceError {}

/// A source of capability entries.
///
/// One method, because a capability table is read whole: a source that offered entries one at a
/// time could be read while it changed, and the table would then be a mixture of two configurations.
pub trait CapabilitySource {
    /// Every entry the source currently holds.
    ///
    /// # Errors
    ///
    /// [`SourceError`] when the source cannot answer. A partial answer must be a failure, not a
    /// short list: the caller cannot tell a deployment with two targets from one that lost three.
    fn entries(&self) -> Result<Vec<Capability>, SourceError>;
}

/// Entries held in memory: a source for a test, and a staging area for a caller.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MemoryCapabilities {
    entries: Vec<Capability>,
}

impl MemoryCapabilities {
    /// An empty set of entries.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A set of entries, in the order given. Duplicates are found when the table is built.
    #[must_use]
    pub fn with(entries: Vec<Capability>) -> Self {
        Self { entries }
    }

    /// Add one entry.
    pub fn insert(&mut self, capability: Capability) {
        self.entries.push(capability);
    }

    /// How many entries are held.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether no entries are held.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

impl CapabilitySource for MemoryCapabilities {
    fn entries(&self) -> Result<Vec<Capability>, SourceError> {
        Ok(self.entries.clone())
    }
}
