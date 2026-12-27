//! The typed refusals: one variant and one stable code per way the crate can say no.
//!
//! A refusal is a value, never a panic. Verification in particular runs over documents that
//! arrived from somewhere else, so every shape it cannot read is a variant here rather than an
//! index out of bounds, a `None` sorted against a string, or an exception with no type.

use std::fmt;

/// Why a value could not be canonicalised, a chain could not be sealed, or a document could not
/// be read.
///
/// Every variant carries a stable [`code`](Self::code). A consumer routes on the code; the
/// [`Display`](fmt::Display) text is for a human reading a log line and is not a contract.
#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    /// A float was present in a value that was about to be hashed or written.
    ///
    /// The reference's docstring excludes floats and its serialiser then writes them anyway, in
    /// Python's `repr` form, which no other implementation reproduces. The type is refused here
    /// instead: a hash over a float is a hash over one language's formatting of it.
    FloatRefused {
        /// The float that was refused.
        value: f64,
    },
    /// Text offered as an integer was not JSON's integer form: `-?[0-9]+`.
    NotAnInteger {
        /// The text that was offered.
        text: String,
    },
    /// A value nests deeper than the crate's `MAX_DEPTH`, so writing it would recurse without a
    /// bound.
    TooDeep {
        /// The bound that was exceeded.
        limit: usize,
    },
    /// The same urn was added to one manifest twice.
    DuplicateUrn {
        /// The urn that was already present.
        urn: String,
    },
    /// A previous hash was not sixty-four lowercase hex characters.
    ///
    /// The reference checked the length only, so `z` repeated sixty-four times was accepted as a
    /// link and hashed into a chain. A link that is not a digest is refused by
    /// [`entry_hash`](crate::entry_hash), and a document that carries one is a
    /// [`BreakKind::Link`](crate::BreakKind::Link) because it cannot equal the running hash.
    PrevHashNotHex {
        /// The value that was offered as a previous hash.
        prev_hash: String,
    },
    /// The document handed to [`crate::verify`] or [`Manifest::differs_from`] is not an object.
    ///
    /// [`Manifest::differs_from`]: crate::Manifest::differs_from
    DocumentNotAnObject,
    /// The document has no `entries` field.
    ///
    /// The reference read a missing field as an empty list, so a document that was never a
    /// manifest walked one row and compared its head.
    EntriesMissing,
    /// The document's `entries` field is present and is not an array.
    ///
    /// Includes the object case, which the reference iterated as a list of key strings and
    /// reported as an empty chain, and the null case, which raised.
    EntriesNotAnArray,
    /// An entry is not an object.
    EntryNotAnObject {
        /// The entry's position in the document's own order.
        index: usize,
    },
    /// An entry's `urn` is present and is not a string.
    ///
    /// The reference sorted `None` against `str` and raised `TypeError`; a null urn is refused
    /// here instead, and only an *absent* urn is read as an unnamed row.
    UrnNotAString {
        /// The entry's position in the document's own order.
        index: usize,
    },
    /// A row in a previously seen document has no `urn` at all, so a diff cannot name it.
    ///
    /// A diff compares urns. The reference keyed such a row under `None` and raised `TypeError`
    /// while sorting the answer, so the case is refused before any comparison is made.
    UrnMissing {
        /// The entry's position in the previous document's own order.
        index: usize,
    },
}

impl Error {
    /// A stable code for this refusal.
    ///
    /// A consumer routes on this string, and a log line carries it. It does not change between
    /// releases of a minor version.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::FloatRefused { .. } => "float_refused",
            Self::NotAnInteger { .. } => "not_an_integer",
            Self::TooDeep { .. } => "too_deep",
            Self::DuplicateUrn { .. } => "duplicate_urn",
            Self::PrevHashNotHex { .. } => "prev_hash_not_hex",
            Self::DocumentNotAnObject => "document_not_an_object",
            Self::EntriesMissing => "entries_missing",
            Self::EntriesNotAnArray => "entries_not_an_array",
            Self::EntryNotAnObject { .. } => "entry_not_an_object",
            Self::UrnNotAString { .. } => "urn_not_a_string",
            Self::UrnMissing { .. } => "urn_missing",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FloatRefused { value } => write!(
                f,
                "a float is not permitted in a canonical document, and {value:?} is one: the \
                 reference's float formatting is Python's `repr`, which no other implementation \
                 reproduces"
            ),
            Self::NotAnInteger { text } => {
                write!(f, "{text:?} is not an integer in JSON's form -?[0-9]+")
            }
            Self::TooDeep { limit } => write!(f, "a value nests deeper than {limit} levels"),
            Self::DuplicateUrn { urn } => {
                write!(
                    f,
                    "duplicate urn {urn:?}: a manifest holds one entry per urn"
                )
            }
            Self::PrevHashNotHex { prev_hash } => write!(
                f,
                "{prev_hash:?} is not a previous hash: a link is sixty-four lowercase hex \
                 characters"
            ),
            Self::DocumentNotAnObject => f.write_str("a document is a JSON object"),
            Self::EntriesMissing => f.write_str("a document has an `entries` array"),
            Self::EntriesNotAnArray => f.write_str("`entries` is an array, not something else"),
            Self::EntryNotAnObject { index } => {
                write!(f, "entry {index} is not an object")
            }
            Self::UrnNotAString { index } => write!(
                f,
                "entry {index} has a `urn` that is not a string: an entry either omits its urn or \
                 names itself with text"
            ),
            Self::UrnMissing { index } => {
                write!(
                    f,
                    "entry {index} of the previous document names no urn to diff"
                )
            }
        }
    }
}

impl std::error::Error for Error {}
