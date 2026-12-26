//! What a claim answers: a ticket for the winner, and a counted duplicate for everybody else.
//!
//! The two values are different types on purpose. [`ClaimTicket`] cannot be constructed outside this
//! crate, so "I won this identifier" is a fact only the ledger can produce; [`AlreadyClaimed`]
//! cannot be turned into a ticket, so a duplicate can never be acted on by mistake. Nothing in this
//! module is a `bool`, and none of it is a number whose meaning has to be remembered.

use std::fmt;

use crate::Sequence;

/// What a claim decided: whether this caller may act.
///
/// [`Outcome::First`] is the only variant that carries a [`ClaimTicket`], and a ticket is the only
/// proof a caller can hold that it won its identifier. [`Outcome::Duplicate`] carries an
/// [`AlreadyClaimed`] instead - a different type with different contents, so the two cannot be
/// confused at a call site, in a log, or in a match that forgot a branch (the compiler asks).
///
/// A `bool` was the obvious alternative and is wrong here: its two values carry no reminder of which
/// one means "act", every layer that forwards it has to forward the meaning too, and an inverted
/// comparison compiles.
#[must_use = "a claim answers whether this caller may act on the event"]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The first claim on this identifier. The caller acts, once.
    First(ClaimTicket),
    /// Somebody else claimed it first, or this caller already did. The caller must not act.
    Duplicate(AlreadyClaimed),
}

/// Proof that this claim won its identifier, and the price the ledger paid to remember it.
///
/// The fields are private and there is no constructor, so a ticket exists only because a ledger
/// granted one. That is the whole value of the type: a caller that has a ticket has an answer it
/// did not compute itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimTicket {
    pub(crate) event_id: String,
    pub(crate) at: Sequence,
    pub(crate) evicted: Option<String>,
}

impl ClaimTicket {
    /// The identifier this claim won, exactly as the caller passed it.
    #[must_use]
    pub fn event_id(&self) -> &str {
        &self.event_id
    }

    /// The sequence the ledger remembered it at.
    ///
    /// This is the number to quote when reasoning about how long a duplicate will still be caught.
    /// A fresh claim is protected against the next [`Bound`](crate::Bound) distinct claims, whatever
    /// the ledger's occupancy, and [`AlreadyClaimed::remaining`] states the figure exactly from a
    /// duplicate's point of view.
    #[must_use]
    pub fn at(&self) -> Sequence {
        self.at
    }

    /// The identifier the ledger forgot to make room for this one, when it was full.
    ///
    /// `Some` is the ledger admitting it lost something: from here on, a redelivery of that
    /// identifier is answered [`Outcome::First`] and will act again. A deployment that sees this in
    /// a log has sized its [`Bound`](crate::Bound) below the redelivery window it actually has, and
    /// the identifier is right there to check.
    #[must_use]
    pub fn evicted(&self) -> Option<&str> {
        self.evicted.as_deref()
    }
}

/// A claim that lost: the identifier is already remembered, and the caller must not act.
///
/// It is not an error - a redelivery is the expected way to reach this - and it is not a `false`.
/// It carries the two facts a caller needs to reason about its own transport: when the identifier
/// was claimed, and how much of the ledger's memory is still protecting it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlreadyClaimed {
    pub(crate) event_id: String,
    pub(crate) first: Sequence,
    pub(crate) remaining: u64,
}

impl AlreadyClaimed {
    /// The identifier that was already claimed, exactly as the caller passed it.
    #[must_use]
    pub fn event_id(&self) -> &str {
        &self.event_id
    }

    /// The sequence of the claim that won this identifier.
    #[must_use]
    pub fn first(&self) -> Sequence {
        self.first
    }

    /// How many further **distinct** claims this identifier is still protected against.
    ///
    /// Counted in claims, not seconds, because this crate has no clock. When `remaining` more fresh
    /// identifiers have been remembered, this one is the oldest and the next fresh claim evicts it;
    /// a redelivery after that is answered [`Outcome::First`] and acts again. A duplicate claim does
    /// not lower the number - only a fresh one does - so the count is a fact about the ledger, not
    /// about how often this event was retried.
    #[must_use]
    pub fn remaining(&self) -> u64 {
        self.remaining
    }
}

impl fmt::Display for ClaimTicket {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "winning claim on {} at {}", self.event_id, self.at)?;
        if let Some(evicted) = &self.evicted {
            write!(f, ", which forgot {evicted}")?;
        }
        Ok(())
    }
}

impl fmt::Display for AlreadyClaimed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} was already claimed at {}; {} further distinct claims still catch it",
            self.event_id, self.first, self.remaining
        )
    }
}

impl fmt::Display for Outcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::First(ticket) => write!(f, "first claim: {ticket}"),
            Self::Duplicate(seen) => write!(f, "duplicate: {seen}"),
        }
    }
}
