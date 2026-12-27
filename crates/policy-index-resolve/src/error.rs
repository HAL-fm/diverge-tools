//! The typed refusals: one variant and one stable code per way the crate can say no.
//!
//! A refusal is a value, never a panic, and never an exception whose type depends on which wrong
//! shape arrived. The reference raised `AttributeError` for a list root and the parser's own
//! `ComposerError` for a multi-document file; both are shapes, and here every shape is a variant
//! that names the source it came from.
//!
//! The variants are declared in rank order, and the derived ordering is the selection order: when
//! several faults are present, [`Refusal::least`] reports the first by variant and then by its own
//! fields. Nothing is compared as rendered text, so which fault is reported cannot depend on the
//! language, the locale or the order the caller listed its documents in.

use std::fmt;

/// Why a policy index could not be built, or a policy could not be resolved.
///
/// Every variant carries a stable [`code`](Self::code) for a consumer to route on. Its
/// [`Display`](fmt::Display) text is for a human reading a log line and is not a contract.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Refusal {
    /// A source is not a mapping, and not falsy, so it is not a policy document.
    DocumentNotMapping {
        /// The source name, as it was supplied.
        source: String,
    },
    /// A source name is empty, so a refusal or a finding could not name it.
    UnnamedSource,
    /// The fallback id is empty, and no policy may declare an empty id.
    ///
    /// An empty fallback would designate nothing while reading like a designation, which is the
    /// kind of silent default this crate exists to refuse.
    FallbackUnnamed,
    /// One source name arrived twice, so which document the name denotes is ambiguous.
    DuplicateSource {
        /// The name supplied twice.
        source: String,
    },
    /// A document declares no id at all.
    IdMissing {
        /// The source name, as it was supplied.
        source: String,
    },
    /// A document declares an empty id.
    IdEmpty {
        /// The source name, as it was supplied.
        source: String,
    },
    /// A document declares an id whose value is not text.
    ///
    /// This is a deliberate deviation: the reference accepted an integer or boolean id and keyed
    /// the index by that value, so a later text lookup could never find it. An id that a text
    /// lookup cannot address is not an id, so it is refused here with its type named.
    IdNotText {
        /// The source name, as it was supplied.
        source: String,
        /// The type of the value that was declared.
        found: &'static str,
    },
    /// Two documents declare the same id, so the index cannot say which policy is in force.
    ///
    /// `first` and `second` are in sorted source order, whichever order the documents arrived in.
    DuplicateId {
        /// The id declared twice.
        id: String,
        /// The earlier source name in sorted order.
        first: String,
        /// The later source name in sorted order.
        second: String,
    },
    /// No policy declares the requested id and no policy declares the fallback id.
    NoPolicyAndNoFallback {
        /// The id that was requested.
        requested: String,
        /// The designated fallback id.
        fallback: String,
    },
    /// A strict resolution would have fallen back, and strict mode refuses to.
    StrictFallback {
        /// The id that was requested.
        requested: String,
        /// The designated fallback id.
        fallback: String,
    },
}

impl Refusal {
    /// A stable code for this refusal.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::DocumentNotMapping { .. } => "document_not_mapping",
            Self::UnnamedSource => "source_unnamed",
            Self::FallbackUnnamed => "fallback_unnamed",
            Self::DuplicateSource { .. } => "duplicate_source",
            Self::IdMissing { .. } => "id_missing",
            Self::IdEmpty { .. } => "id_empty",
            Self::IdNotText { .. } => "id_not_text",
            Self::DuplicateId { .. } => "duplicate_id",
            Self::NoPolicyAndNoFallback { .. } => "no_policy_and_no_fallback",
            Self::StrictFallback { .. } => "strict_fallback",
        }
    }

    /// Its place in the selection order: a lower rank is reported first when several are present.
    #[must_use]
    pub const fn rank(&self) -> u8 {
        match self {
            Self::DocumentNotMapping { .. } => 0,
            Self::UnnamedSource => 1,
            Self::FallbackUnnamed => 2,
            Self::DuplicateSource { .. } => 3,
            Self::IdMissing { .. } => 4,
            Self::IdEmpty { .. } => 5,
            Self::IdNotText { .. } => 6,
            Self::DuplicateId { .. } => 7,
            Self::NoPolicyAndNoFallback { .. } => 8,
            Self::StrictFallback { .. } => 9,
        }
    }

    /// The one fault to report out of several: the lowest rank, then the least by its own fields.
    ///
    /// The comparison is the derived ordering over variant and fields - content, not a rendering -
    /// so the same set of faults always answers the same way.
    #[must_use]
    pub fn least(faults: Vec<Self>) -> Option<Self> {
        faults.into_iter().min()
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DocumentNotMapping { source } => write!(
                f,
                "policy source {source:?} is not a mapping, so it is not a policy document"
            ),
            Self::UnnamedSource => {
                f.write_str("a policy source has no name, so no refusal or finding can name it")
            }
            Self::FallbackUnnamed => {
                f.write_str("the fallback id is empty, and no policy may declare an empty id")
            }
            Self::DuplicateSource { source } => {
                write!(f, "one policy source name {source:?} was supplied twice")
            }
            Self::IdMissing { source } => {
                write!(f, "policy source {source:?} declares no tenant_id")
            }
            Self::IdEmpty { source } => {
                write!(f, "policy source {source:?} declares an empty tenant_id")
            }
            Self::IdNotText { source, found } => write!(
                f,
                "policy source {source:?} declares a tenant_id of type {found}; an id is text"
            ),
            Self::DuplicateId { id, first, second } => write!(
                f,
                "duplicate tenant_id {id:?} declared by both {first:?} and {second:?}"
            ),
            Self::NoPolicyAndNoFallback {
                requested,
                fallback,
            } => write!(
                f,
                "no policy declares tenant_id {requested:?}, and no fallback {fallback:?} exists"
            ),
            Self::StrictFallback {
                requested,
                fallback,
            } => write!(
                f,
                "no policy declares tenant_id {requested:?}; refusing to fall back to {fallback:?} in strict mode"
            ),
        }
    }
}

impl std::error::Error for Refusal {}
