//! Where records come from: one trait per dialect, and an in-memory adapter for tests.
//!
//! A deployment's three systems already exist, and none of them is going to be rewritten to suit a
//! projection. So each dialect is a seam: [`PlacementSource`], [`ReadinessSource`] and
//! [`PurposeSource`] are one read method each, returning the dialect's own raw records, and a
//! deployment implements whichever it can reach. [`RecordSources`] bundles the three for the
//! projection to read, and is implemented for any triple of the three, so wiring three adapters is a
//! tuple and wiring one adapter three times is also a tuple.
//!
//! The traits are read-only, and that is the whole contract: a source is asked for records and gives
//! them or fails. There is no write, no cursor and no revision, because a projection that could
//! write is a projection two readers can disagree about.
//!
//! # Why an adapter does not validate
//!
//! [`MemoryRecords`] stores what it is given and refuses only a duplicate identifier within a
//! dialect, which is a fact about one container rather than about the record. Field validation
//! happens in [`crate::dialect`], inside the projection, on purpose: an adapter is a window onto
//! another system's data, and a window that quietly repaired what it saw would hide exactly the
//! records a reader needs to know about. A test can therefore store a record the projection will
//! refuse, which is the only way to test that the refusal is reported instead of swallowed.

use std::fmt;

use crate::Error;
use crate::dialect::{PlacementRecord, PurposeRecord, ReadinessRecord};

/// Why a source could not be read.
///
/// A newtype: the sources are implemented outside this crate, and a database and an export file have
/// nothing in common to enumerate. [`SourceError::new`] is public so an implementation can build one.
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

/// Where placement records come from.
pub trait PlacementSource {
    /// Every placement record the source holds, in any order.
    ///
    /// Order does not matter: the projection sorts what it reads. "Nothing recorded yet" is an empty
    /// vector, not an error.
    ///
    /// # Errors
    ///
    /// [`SourceError`] when the source cannot be read.
    fn placements(&self) -> Result<Vec<PlacementRecord>, SourceError>;
}

/// Where readiness records come from.
pub trait ReadinessSource {
    /// Every readiness record the source holds, in any order.
    ///
    /// # Errors
    ///
    /// [`SourceError`] when the source cannot be read.
    fn readiness(&self) -> Result<Vec<ReadinessRecord>, SourceError>;
}

/// Where purpose records come from.
pub trait PurposeSource {
    /// Every purpose record the source holds, in any order.
    ///
    /// # Errors
    ///
    /// [`SourceError`] when the source cannot be read.
    fn purposes(&self) -> Result<Vec<PurposeRecord>, SourceError>;
}

impl<T: PlacementSource + ?Sized> PlacementSource for &T {
    fn placements(&self) -> Result<Vec<PlacementRecord>, SourceError> {
        (**self).placements()
    }
}

impl<T: ReadinessSource + ?Sized> ReadinessSource for &T {
    fn readiness(&self) -> Result<Vec<ReadinessRecord>, SourceError> {
        (**self).readiness()
    }
}

impl<T: PurposeSource + ?Sized> PurposeSource for &T {
    fn purposes(&self) -> Result<Vec<PurposeRecord>, SourceError> {
        (**self).purposes()
    }
}

/// The three dialects as one read surface, which is what the projection takes.
pub trait RecordSources {
    /// Every placement record, in any order.
    ///
    /// # Errors
    ///
    /// [`SourceError`] when the source cannot be read.
    fn placements(&self) -> Result<Vec<PlacementRecord>, SourceError>;

    /// Every readiness record, in any order.
    ///
    /// # Errors
    ///
    /// [`SourceError`] when the source cannot be read.
    fn readiness(&self) -> Result<Vec<ReadinessRecord>, SourceError>;

    /// Every purpose record, in any order.
    ///
    /// # Errors
    ///
    /// [`SourceError`] when the source cannot be read.
    fn purposes(&self) -> Result<Vec<PurposeRecord>, SourceError>;
}

/// Any triple of dialect sources is a record surface: a deployment wires three adapters.
impl<A, B, C> RecordSources for (A, B, C)
where
    A: PlacementSource,
    B: ReadinessSource,
    C: PurposeSource,
{
    fn placements(&self) -> Result<Vec<PlacementRecord>, SourceError> {
        self.0.placements()
    }

    fn readiness(&self) -> Result<Vec<ReadinessRecord>, SourceError> {
        self.1.readiness()
    }

    fn purposes(&self) -> Result<Vec<PurposeRecord>, SourceError> {
        self.2.purposes()
    }
}

/// The in-memory adapter: three vectors, so a test can run without a deployment.
///
/// Records are stored as given. The only refusal is a duplicate identifier inside one dialect, which
/// would otherwise be a silent overwrite and a view that depends on which of two records arrived
/// last.
#[derive(Debug, Default)]
pub struct MemoryRecords {
    placements: Vec<PlacementRecord>,
    readiness: Vec<ReadinessRecord>,
    purposes: Vec<PurposeRecord>,
}

impl MemoryRecords {
    /// An empty adapter.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Store a placement record.
    ///
    /// # Errors
    ///
    /// [`Error::DuplicateRecord`] when the adapter already holds a record under that identifier.
    pub fn insert_placement(&mut self, record: PlacementRecord) -> Result<(), Error> {
        if self.placements.iter().any(|held| held.id == record.id) {
            return Err(Error::DuplicateRecord(record.id));
        }
        self.placements.push(record);
        Ok(())
    }

    /// Store a readiness record.
    ///
    /// # Errors
    ///
    /// [`Error::DuplicateRecord`] when the adapter already holds a record under that identifier.
    pub fn insert_readiness(&mut self, record: ReadinessRecord) -> Result<(), Error> {
        if self.readiness.iter().any(|held| held.id == record.id) {
            return Err(Error::DuplicateRecord(record.id));
        }
        self.readiness.push(record);
        Ok(())
    }

    /// Store a purpose record.
    ///
    /// # Errors
    ///
    /// [`Error::DuplicateRecord`] when the adapter already holds a record under that identifier.
    pub fn insert_purpose(&mut self, record: PurposeRecord) -> Result<(), Error> {
        if self.purposes.iter().any(|held| held.id == record.id) {
            return Err(Error::DuplicateRecord(record.id));
        }
        self.purposes.push(record);
        Ok(())
    }

    /// How many placement records are held.
    #[must_use]
    pub fn placement_count(&self) -> usize {
        self.placements.len()
    }
}

impl PlacementSource for MemoryRecords {
    fn placements(&self) -> Result<Vec<PlacementRecord>, SourceError> {
        Ok(self.placements.clone())
    }
}

impl ReadinessSource for MemoryRecords {
    fn readiness(&self) -> Result<Vec<ReadinessRecord>, SourceError> {
        Ok(self.readiness.clone())
    }
}

impl PurposeSource for MemoryRecords {
    fn purposes(&self) -> Result<Vec<PurposeRecord>, SourceError> {
        Ok(self.purposes.clone())
    }
}

impl RecordSources for MemoryRecords {
    fn placements(&self) -> Result<Vec<PlacementRecord>, SourceError> {
        PlacementSource::placements(self)
    }

    fn readiness(&self) -> Result<Vec<ReadinessRecord>, SourceError> {
        ReadinessSource::readiness(self)
    }

    fn purposes(&self) -> Result<Vec<PurposeRecord>, SourceError> {
        PurposeSource::purposes(self)
    }
}
