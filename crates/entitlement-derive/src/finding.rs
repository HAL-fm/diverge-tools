//! What a derivation and a plan could not make sense of, reported rather than dropped.
//!
//! A finding is not a refusal: the plan that carries it is still a plan, and every finding says what
//! happened to the thing it is about, so nothing is silently granted, silently dropped or silently
//! rewritten. Each variant carries a stable [`code`](Finding::code); a new reason gets a new code and
//! none is renamed.
//!
//! Findings are ordered by variant and then by field, never by a rendered line, so two runs over the
//! same records answer the same list whatever order the records arrived in. Identical findings are
//! reported once: two records that are unidentifiable in the same way are one line in the report, and
//! a lane whose allowlist repeats one name three times is one finding, not two.

use std::fmt;

/// Something the caller should look at, which did not stop the plan.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Finding {
    /// Two or more records name one participant.
    ///
    /// The reference keeps the last record it read (line 166), so which record decides is a property
    /// of the file order and the earlier record disappears without a word. Both are reported here,
    /// and the merged entitlement is the intersection of what they grant, with the basis and kind of
    /// the least of them under (lane count, basis, kind). A conflict can therefore only narrow an
    /// entitlement, never widen one, and reordering the records cannot change the answer.
    DuplicateParticipant {
        /// The participant the records share.
        participant: String,
        /// How many records named it.
        records: usize,
    },
    /// A record carried no identifier.
    ///
    /// An allowlist is a list of names, so a record without one cannot be stored anywhere. The
    /// reference drops it before the gap report is reached (lines 160-161), so a nameless record that
    /// holds a wildcard grant vanishes with no gap and no warning. It is reported here and is still
    /// not a gap, because a gap is a named participant waiting for review and this one has no name to
    /// review.
    UnidentifiableRecord {
        /// How many grants the record held.
        grants: usize,
        /// Whether its runtime said it consumes inference.
        consumes_inference: bool,
    },
    /// A participant is entitled to a lane the registry does not carry.
    ///
    /// The reference inserts two lanes into the registry when they are absent, from templates that
    /// name a model, a host and a pool (lines 145-150). This crate carries no template and writes no
    /// lane, so a needed lane the store lacks is reported and left alone: the allowlist that would
    /// hold it is the caller's to create.
    LaneNotInRegistry {
        /// The participant entitled to the lane.
        participant: String,
        /// The lane the registry does not carry.
        lane: String,
    },
    /// A stored allowlist holds the same participant more than once.
    ///
    /// The reference compares the new allowlist to the stored one as sets and then writes the sorted
    /// set back (lines 172-176), so `[a, a]` with nothing derived records no change at all while the
    /// store is rewritten to `[a]`. Here the comparison is against the deduplicated list and the
    /// repeat is reported, so the rewrite is visible.
    DuplicateAllowlistEntry {
        /// The lane whose stored allowlist repeats a name.
        lane: String,
        /// The repeated name.
        entry: String,
    },
}

impl Finding {
    /// A stable code for this finding.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::DuplicateParticipant { .. } => "duplicate_participant",
            Self::UnidentifiableRecord { .. } => "unidentifiable_record",
            Self::LaneNotInRegistry { .. } => "lane_not_in_registry",
            Self::DuplicateAllowlistEntry { .. } => "duplicate_allowlist_entry",
        }
    }

    /// The participant this finding is about, when it is about one.
    #[must_use]
    pub fn participant(&self) -> Option<&str> {
        match self {
            Self::DuplicateParticipant { participant, .. }
            | Self::LaneNotInRegistry { participant, .. } => Some(participant),
            Self::UnidentifiableRecord { .. } | Self::DuplicateAllowlistEntry { .. } => None,
        }
    }

    /// The lane this finding is about, when it is about one.
    #[must_use]
    pub fn lane(&self) -> Option<&str> {
        match self {
            Self::LaneNotInRegistry { lane, .. } | Self::DuplicateAllowlistEntry { lane, .. } => {
                Some(lane)
            }
            Self::DuplicateParticipant { .. } | Self::UnidentifiableRecord { .. } => None,
        }
    }
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateParticipant {
                participant,
                records,
            } => write!(
                f,
                "{participant}: {records} records name one participant; the intersection of what \
                 they grant was kept"
            ),
            Self::UnidentifiableRecord {
                grants,
                consumes_inference,
            } => write!(
                f,
                "a record with no identifier holds {grants} grant(s) and {} inference",
                if *consumes_inference {
                    "consumes"
                } else {
                    "does not consume"
                }
            ),
            Self::LaneNotInRegistry { participant, lane } => write!(
                f,
                "{participant}: entitled to lane {lane}, which the registry does not carry"
            ),
            Self::DuplicateAllowlistEntry { lane, entry } => write!(
                f,
                "lane {lane}: the stored allowlist names {entry} more than once; it is written once"
            ),
        }
    }
}
