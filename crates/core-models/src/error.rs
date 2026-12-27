//! The one refusal type, with a stable code a caller can branch on without reading the message.

use std::error::Error as StdError;
use std::fmt;

/// What went wrong, as a value.
///
/// The reference raises `ValueError` and pydantic's `ValidationError` for every one of these, and
/// the message is the only thing a caller can inspect. A message is not something to branch on, so
/// each refusal carries a code beside it: the message stays exactly as the reference writes it
/// (with the deployment vocabulary substituted), and the code is the stable part.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Code {
    /// The key string was empty or absent (`CompositeKey.from_str`, models.py L70).
    EmptyKey,
    /// The key string carries neither `:` nor `::` (models.py L79).
    InvalidKeyFormat,
    /// The key string was only delimiters (models.py L93).
    MissingKeyParts,
    /// A domain, resource type or instance was blank, or a domain or resource type was not text
    /// (`_validate_non_empty`, models.py L44-49).
    BlankKeySegment,
    /// The node identity does not start with an accepted prefix (`_validate_node_id`, L238-250).
    InvalidIdentity,
    /// The actor does not start with an accepted prefix (`_validate_actor`, L252-260).
    InvalidActor,
    /// A state urn was asked for with no kind or no name part (`build_state_urn`, L277-285).
    EmptyUrn,
    /// A state urn part contained a delimiter (`build_state_urn`, L282-284).
    InvalidUrnPart,
    /// The urn is not a record urn under the profile's root and kind (`parse_chat_record_urn`,
    /// L308-313).
    UnparsableRecordUrn,
    /// The record urn's name has no `domain.slug` (models.py L316).
    IncompleteRecordUrn,
    /// The locator is not a state locator under the profile's scheme (`parse_id`, L320-331).
    UnparsableLocator,
    /// A state event's `state_key` could not be parsed (`StateEventDispatcher.dispatch`,
    /// factory.py L155-164).
    UnparsableStateKey,
    /// A document does not have the shape a node needs (`to_infra_node`, L462-469, which turns
    /// every validation failure into an absent node).
    InvalidNodeShape,
}

impl Code {
    /// The stable code, for a caller that has to branch on the reason.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::EmptyKey => "key-empty",
            Self::InvalidKeyFormat => "key-format",
            Self::MissingKeyParts => "key-parts",
            Self::BlankKeySegment => "key-segment",
            Self::InvalidIdentity => "identity",
            Self::InvalidActor => "actor",
            Self::EmptyUrn => "urn-empty",
            Self::InvalidUrnPart => "urn-part",
            Self::UnparsableRecordUrn => "record-urn",
            Self::IncompleteRecordUrn => "record-urn-name",
            Self::UnparsableLocator => "locator",
            Self::UnparsableStateKey => "state-key",
            Self::InvalidNodeShape => "node-shape",
        }
    }
}

/// A refusal: a stable code and the message the reference would have raised.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    code: Code,
    message: String,
}

impl Error {
    /// Build a refusal.
    pub fn new(code: Code, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    /// The stable code.
    #[must_use]
    pub fn code(&self) -> Code {
        self.code
    }

    /// The message.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl StdError for Error {}
