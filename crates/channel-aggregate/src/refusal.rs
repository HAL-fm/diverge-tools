//! Why a declaration was refused.
//!
//! Every variant carries a stable [`code`](Refusal::code). A refusal is routed - fixed by whoever
//! wrote the declaration, or escalated to whoever owns the source - and a code that moves between
//! releases is a routing table that quietly stops working.
//!
//! A refusal is not an empty timeline. "This channel declares nothing" is a timeline with no
//! entries; "this channel declares two sources under one identifier" is a refusal, because a
//! timeline built over an ambiguous declaration would be a timeline whose sources cannot be named.

use std::fmt;

use crate::token::{BridgeId, ChannelId, SourceId};

/// Why a channel, a source, a post or a health snapshot was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// A token - a channel, source, bridge, backend, post, tag, author or community identifier - is
    /// not a token.
    MalformedIdentifier {
        /// What kind of token was being read.
        kind: &'static str,
        /// What arrived.
        found: String,
        /// What was wrong with it.
        problem: &'static str,
    },
    /// A free-text field - a name, title, body, url or note - is not text this crate will carry.
    MalformedText {
        /// What kind of text was being read.
        kind: &'static str,
        /// What arrived.
        found: String,
        /// What was wrong with it.
        problem: &'static str,
    },
    /// A channel declares two sources under one identifier.
    DuplicateSource {
        /// The channel that declares it twice.
        channel: ChannelId,
        /// The source identifier that appears twice, being the lowest-sorting one when several do,
        /// so the refusal does not depend on the order the sources were declared in.
        source: SourceId,
    },
    /// A health snapshot reports one bridge twice.
    DuplicateMeasurement {
        /// The bridge with two readings.
        bridge: BridgeId,
    },
}

impl Refusal {
    /// A stable code for this refusal.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::MalformedIdentifier { .. } => "malformed_identifier",
            Self::MalformedText { .. } => "malformed_text",
            Self::DuplicateSource { .. } => "duplicate_source",
            Self::DuplicateMeasurement { .. } => "duplicate_measurement",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MalformedIdentifier {
                kind,
                found,
                problem,
            } => write!(f, "{kind} {found:?} is not an identifier: {problem}"),
            Self::MalformedText {
                kind,
                found,
                problem,
            } => write!(f, "{kind} {found:?} is not acceptable text: {problem}"),
            Self::DuplicateSource { channel, source } => write!(
                f,
                "channel {channel} declares source {source} twice, so its contribution to the \
                 timeline would be ambiguous"
            ),
            Self::DuplicateMeasurement { bridge } => write!(
                f,
                "the health snapshot reports bridge {bridge} twice, so its state is ambiguous"
            ),
        }
    }
}

impl std::error::Error for Refusal {}
