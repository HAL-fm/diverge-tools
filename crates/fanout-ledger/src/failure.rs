//! What went wrong, whether it is worth another attempt, and where the attempt stopped.
//!
//! The vocabulary of "transient" is not in this crate. A marker list is supplied by the caller, and
//! a failure that nobody classified lands on the permanent side, because retrying an unclassified
//! fault is how one bad write becomes a storm.

use std::fmt;

use crate::{MARKER_MAX_BYTES, Refusal};

/// Whether another attempt at the same write could succeed.
///
/// Two classes and no third: a failure either is worth retrying or it is not. "Unknown" is not a
/// class, because a caller reading one would have to decide, and the whole point of the marker table
/// is that this crate decides once, the same way, for every target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Class {
    /// Another attempt might succeed.
    Transient,
    /// Another attempt will fail the same way.
    Permanent,
}

impl Class {
    /// The class's stable name: `"transient"` or `"permanent"`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Transient => "transient",
            Self::Permanent => "permanent",
        }
    }

    /// Whether this class is worth another attempt.
    #[must_use]
    pub const fn is_transient(self) -> bool {
        matches!(self, Self::Transient)
    }
}

impl fmt::Display for Class {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Where an attempt stopped.
///
/// An attempt has two halves - obtain a writer for the target, then write through it - and they fail
/// for different reasons that an operator needs to tell apart. A target that refuses the write is a
/// statement about the target; no writer for the target is a statement about the wiring.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Stage {
    /// No writer could be obtained for the target, so the target was never asked.
    Writer,
    /// A writer was obtained and the write itself failed.
    Write,
}

impl Stage {
    /// The stage's stable name: `"writer"` or `"write"`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Writer => "writer",
            Self::Write => "write",
        }
    }
}

impl fmt::Display for Stage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One failed attempt, as the writer reported it.
///
/// The detail is free text and is what the marker table is matched against. The class is optional:
/// a writer that knows its own failure is transient or permanent says so, and a declaration always
/// beats the marker table (see [`Markers::classify`]). A writer that does not say leaves the decision
/// to the markers, and a failure no marker names is [`Class::Permanent`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    detail: String,
    declared: Option<Class>,
}

impl Failure {
    /// A failure the writer did not classify.
    #[must_use]
    pub fn unclassified(detail: impl Into<String>) -> Self {
        Self {
            detail: detail.into(),
            declared: None,
        }
    }

    /// A failure the writer classified itself.
    #[must_use]
    pub fn declared(detail: impl Into<String>, class: Class) -> Self {
        Self {
            detail: detail.into(),
            declared: Some(class),
        }
    }

    /// A failure the writer knows is worth another attempt.
    #[must_use]
    pub fn transient(detail: impl Into<String>) -> Self {
        Self::declared(detail, Class::Transient)
    }

    /// A failure the writer knows another attempt will not fix.
    #[must_use]
    pub fn permanent(detail: impl Into<String>) -> Self {
        Self::declared(detail, Class::Permanent)
    }

    /// What the writer said happened.
    #[must_use]
    pub fn detail(&self) -> &str {
        &self.detail
    }

    /// The class the writer declared, when it declared one.
    #[must_use]
    pub const fn declared_class(&self) -> Option<Class> {
        self.declared
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.declared {
            Some(class) => write!(f, "{} (declared): {}", class, self.detail),
            None => f.write_str(&self.detail),
        }
    }
}

/// A failure and the class the rule gave it.
///
/// Carries the marker that matched, when one did, so the reason a failure was retried is in the
/// value and not in a log line somebody has to find. A declaration leaves `matched` empty, because
/// the marker table was never consulted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Classification {
    class: Class,
    matched: Option<String>,
}

impl Classification {
    /// The class the rule reached.
    #[must_use]
    pub const fn class(&self) -> Class {
        self.class
    }

    /// The marker that decided it, when a marker did.
    #[must_use]
    pub fn matched(&self) -> Option<&str> {
        self.matched.as_deref()
    }

    /// Whether this classification is worth another attempt.
    #[must_use]
    pub const fn is_transient(&self) -> bool {
        self.class.is_transient()
    }
}

impl fmt::Display for Classification {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (&self.matched, self.class) {
            (Some(marker), _) => write!(f, "{}: matched marker {marker:?}", self.class),
            (None, Class::Permanent) => write!(f, "permanent: nothing classified it"),
            (None, Class::Transient) => write!(f, "transient: declared by the writer"),
        }
    }
}

/// The failure vocabulary, supplied by the caller.
///
/// Empty is a legitimate list: it says no failure is retried unless the writer declares it, which is
/// what a caller that wants no inferred retries at all supplies. A marker is stored lowercased, and
/// the detail is lowercased before it is searched, so the comparison is case-insensitive on both
/// sides and the caller does not have to guess which case the target will use.
///
/// A marker is a substring, not a word: `"503"` matches `"upstream answered 503"`, and `"timed out"`
/// matches `"upstream timed out after 30s"`. A caller that wants a narrower marker wants a narrower
/// string; this crate does not invent word boundaries for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Markers {
    list: Vec<String>,
}

impl Markers {
    /// Build a marker table, lowercasing every marker.
    ///
    /// # Errors
    ///
    /// [`Refusal::EmptyMarker`] for a marker that is empty or whitespace only;
    /// [`Refusal::InvalidMarker`] for one that is not printable ASCII, is longer than
    /// [`MARKER_MAX_BYTES`] bytes, or carries leading or trailing whitespace; and
    /// [`Refusal::DuplicateMarker`] when two markers are the same after lowercasing.
    pub fn new<I, S>(markers: I) -> Result<Self, Refusal>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let mut list: Vec<String> = Vec::new();
        for marker in markers {
            let marker = marker.into();
            if marker.trim().is_empty() {
                return Err(Refusal::EmptyMarker);
            }
            let problem = if marker.trim() != marker {
                Some("it carries leading or trailing whitespace, so it could never match")
            } else if marker.len() > MARKER_MAX_BYTES {
                Some("it is longer than 63 bytes")
            } else if !marker.bytes().all(|byte| (0x20..=0x7e).contains(&byte)) {
                Some("it holds a control character or a non-ASCII byte")
            } else {
                None
            };
            if let Some(problem) = problem {
                return Err(Refusal::InvalidMarker {
                    found: marker,
                    problem,
                });
            }
            let lowered = marker.to_lowercase();
            if list.contains(&lowered) {
                return Err(Refusal::DuplicateMarker(lowered));
            }
            list.push(lowered);
        }
        Ok(Self { list })
    }

    /// The markers, lowercased, in the order the caller listed them.
    #[must_use]
    pub fn as_slice(&self) -> &[String] {
        &self.list
    }

    /// Decide the class of a failure.
    ///
    /// The order is the rule and it is short: a declaration first, then the markers in the caller's
    /// order, then permanent. The marker that is reported is the first one in the caller's order
    /// that the lowercased detail contains; several may match and any of them makes the failure
    /// transient, so the order decides the reason recorded, never the class.
    #[must_use]
    pub fn classify(&self, failure: &Failure) -> Classification {
        if let Some(class) = failure.declared_class() {
            return Classification {
                class,
                matched: None,
            };
        }
        let detail = failure.detail().to_lowercase();
        for marker in &self.list {
            if detail.contains(marker.as_str()) {
                return Classification {
                    class: Class::Transient,
                    matched: Some(marker.clone()),
                };
            }
        }
        Classification {
            class: Class::Permanent,
            matched: None,
        }
    }
}

impl fmt::Display for Markers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} markers", self.list.len())
    }
}
