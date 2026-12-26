//! A redelivery ledger for verified events: the first claim wins, later claims are told so.
//!
//! An event reaches a consumer, the consumer verifies it, and then the work happens. The trouble is
//! between the second step and the third: a bus that redelivers, a retry after a timeout, a replay
//! from an offset. The signature still verifies - it is the same event - so verification cannot be
//! what stops the effect happening twice. This crate is the other half. The caller asks
//! [`Claims::claim`] with the event's identifier, and exactly one claim per identifier is answered
//! [`Outcome::First`]; every later claim for that identifier is answered [`Outcome::Duplicate`].
//!
//! Nothing here verifies anything. The caller verifies; this crate remembers. That split is why it
//! has no dependencies and no opinion about what an event identifier looks like beyond it being
//! non-empty.
//!
//! # What a claim answers, and why it is not a bool
//!
//! [`Outcome`] is two values with two different types. [`Outcome::First`] carries a
//! [`ClaimTicket`]: the proof that this caller won, which cannot be built outside this crate.
//! [`Outcome::Duplicate`] carries an [`AlreadyClaimed`], which names when the identifier was first
//! claimed and for how many more distinct claims the ledger will keep catching it. A caller has to
//! match to get a ticket, so "did I win?" is a question the compiler asks; a `bool` would leave the
//! answer in the caller's head and one inverted `if` away from acting twice.
//!
//! # The bound, and the eviction rule
//!
//! The ledger remembers a fixed number of identifiers, declared as a [`Bound`] and with no default.
//! When a fresh identifier arrives at a full ledger, the **oldest** remembered identifier is
//! forgotten. Eviction is first-in-first-out by the ledger's own [`Sequence`], which counts claims,
//! not seconds:
//!
//! - a fresh claim takes the next sequence number and is appended to the end of the queue;
//! - a duplicate claim does **not** move its identifier, so a redelivery cannot extend the window
//!   in which the duplicate is caught. That is deliberate, and it is the difference between a
//!   ledger whose retention a caller can compute and one whose retention depends on how loudly an
//!   event keeps retrying;
//! - [`AlreadyClaimed::remaining`], reported on every duplicate, is the number of further
//!   **distinct** claims after which that identifier will be forgotten.
//!
//! So a caller can reason about the window without a clock: a duplicate is still caught as long as
//! fewer than `remaining` further distinct events have been claimed. Sizing the bound means
//! comparing that number against the redelivery window the transport actually has.
//!
//! # A forgotten identifier and a duplicate are the same answer
//!
//! They are, and this crate says so instead of papering over it. Once an identifier is evicted the
//! ledger has no memory of it at all, and a claim on it is answered [`Outcome::First`]: the ledger
//! cannot tell "never seen" from "forgotten", because remembering the forgetting is unbounded
//! memory - which is the thing the bound exists to prevent. A third outcome saying "this might be a
//! duplicate" would be read by most callers as permission with an asterisk, and a caller that
//! ignored it would have exactly the behaviour it has now plus a branch that looks like it handles
//! the case. So the crate declines to invent the distinction and makes the number public instead:
//! [`AlreadyClaimed::remaining`], [`Claims::remembered`], and the ticket's
//! [`ClaimTicket::evicted`].
//!
//! # Identifiers are compared as they are
//!
//! Byte for byte, with no trimming and no case folding. Two identifiers that differ by a space are
//! two identifiers, and this crate will not merge them: normalising is how an implementation turns
//! two different events into one and silently drops work. An identifier that is empty or whitespace
//! only is [`Refusal::EmptyIdentifier`] rather than a key, because an event nothing can name is not
//! one this ledger can deduplicate.
//!
//! # No clock, no ambient authority
//!
//! There is no clock in this crate and no time in its API. Order is the ledger's own [`Sequence`],
//! which is why the tests are deterministic and why the same run happens under qemu on arm64 as on
//! x86_64. The ledger never opens a file, a socket or the environment: a durable store is a
//! caller's implementation of [`EventLedger`], passed in.
//!
//! # The seam
//!
//! [`EventLedger`] is the store - one atomic operation, `record`, which answers what the ledger did.
//! [`Claims`] is the surface - it refuses an unusable identifier and turns the store's answer into
//! the two typed outcomes above. [`MemoryLedger`] is the in-memory bounded implementation, with a
//! mutex where a durable store owes a unique constraint or a transaction: the same atomicity, so a
//! test exercises the contract rather than a simplified version of it.
//!
//! ```
//! use event_dedupe::{Bound, Claims, MemoryLedger, Outcome};
//!
//! let claims = Claims::new(MemoryLedger::new(Bound::new(1024).expect("a usable bound")));
//!
//! let first = claims.claim("evt-1").expect("a claim");
//! let second = claims.claim("evt-1").expect("a claim");
//!
//! assert!(matches!(first, Outcome::First(_)));
//! assert!(matches!(second, Outcome::Duplicate(_)));
//! ```

#![deny(missing_docs)]

use std::fmt;

pub mod claim;
pub mod ledger;

pub use claim::{AlreadyClaimed, ClaimTicket, Outcome};
pub use ledger::{EventLedger, MemoryLedger, Recorded};

/// The ledger's own ordering token: the count of fresh claims a ledger has granted.
///
/// Opaque on purpose. A caller carries one from a claim and uses it to reason about order and about
/// how much of the window is left; it never computes one. What a store counts with it is the
/// store's business, as long as every fresh claim takes the next number and no number is reused -
/// [`Recorded::Known`] and [`AlreadyClaimed::remaining`] are both read in terms of it.
///
/// Nothing here is a time. A `<` between two sequences says which claim came first, not how long
/// ago either was made, which is what makes the crate testable without a clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Sequence(u64);

impl Sequence {
    /// The sequence a ledger hands to the first identifier it remembers.
    pub const FIRST: Self = Self(0);

    /// The sequence numbered `index`.
    ///
    /// Needed by an implementation of [`EventLedger`], which is the only thing that should be
    /// assigning numbers: a caller reads sequences out of the values a claim answered.
    #[must_use]
    pub const fn new(index: u64) -> Self {
        Self(index)
    }

    /// The sequence as a number, for a store that persists it.
    #[must_use]
    pub const fn value(self) -> u64 {
        self.0
    }
}

impl fmt::Display for Sequence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "sequence {}", self.0)
    }
}

/// How many identifiers a ledger remembers - the whole of its memory.
///
/// There is no default and no builder that supplies one: the number is a decision about the
/// redelivery window a deployment actually has, and a library that guessed it would be guessing
/// about the transport. A zero bound is refused rather than accepted as "deduplication off",
/// because a ledger that remembers nothing answers every claim with [`Outcome::First`] - the same
/// as acting twice, on every redelivery, silently.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Bound(usize);

impl Bound {
    /// A memory of `capacity` identifiers.
    ///
    /// # Errors
    ///
    /// [`Refusal::ZeroCapacity`] when `capacity` is zero: see the type's documentation for why that
    /// is not a way to turn deduplication off.
    pub fn new(capacity: usize) -> Result<Self, Refusal> {
        if capacity == 0 {
            return Err(Refusal::ZeroCapacity);
        }
        Ok(Self(capacity))
    }

    /// How many identifiers the ledger remembers.
    #[must_use]
    pub const fn capacity(self) -> usize {
        self.0
    }
}

impl fmt::Display for Bound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "bound of {}", self.0)
    }
}

/// Why a claim was not answered.
///
/// Every variant carries a stable [`code`](Self::code): a refusal is consumed by a caller that has
/// to route it - retry, dead-letter, page somebody - and a code that moves between releases is a
/// routing table that silently stops working. A new refusal gets a new code; none is renamed.
///
/// A refusal is not a duplicate. `Ok(Outcome::Duplicate(..))` is a normal, expected answer to a
/// redelivery; a `Refusal` means the ledger could not say anything about this identifier at all,
/// so the caller has no permission to act either.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The identifier was empty or whitespace only.
    EmptyIdentifier,
    /// A ledger was configured to remember nothing.
    ZeroCapacity,
    /// The store behind the ledger could not be read or written.
    Store(LedgerError),
}

impl Refusal {
    /// A stable code for this refusal.
    ///
    /// A consumer routes on this string and a log line carries it. It does not change between
    /// releases of a minor version.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::EmptyIdentifier => "empty_identifier",
            Self::ZeroCapacity => "zero_capacity",
            Self::Store(_) => "store_failure",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyIdentifier => {
                f.write_str("the event identifier is empty or whitespace only")
            }
            Self::ZeroCapacity => f.write_str("a ledger bound of zero remembers nothing"),
            Self::Store(error) => write!(f, "the event ledger could not be used: {error}"),
        }
    }
}

impl std::error::Error for Refusal {}

impl From<LedgerError> for Refusal {
    fn from(error: LedgerError) -> Self {
        Self::Store(error)
    }
}

/// Why the store behind a ledger could not be read or written.
///
/// A newtype: the store is implemented outside this crate, and a file and a database have nothing in
/// common to enumerate. [`LedgerError::new`] is public so an implementation can build one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerError(String);

impl LedgerError {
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

impl fmt::Display for LedgerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for LedgerError {}

/// The claim surface a caller uses: an event identifier in, a typed outcome out.
///
/// Thin on purpose. It does three things and the store does none of them: it refuses an identifier
/// that is empty or whitespace only, it turns the store's [`Recorded`] into the two typed
/// [`Outcome`] values, and it makes the ledger's two numbers readable so an operator can see how
/// much of the window is left. Everything about *when* an identifier is forgotten belongs to the
/// store's contract ([`EventLedger`]), so that a durable implementation behind the same trait
/// behaves the same way.
#[derive(Debug)]
pub struct Claims<S: EventLedger> {
    ledger: S,
}

impl<S: EventLedger> Claims<S> {
    /// The claim surface over a ledger.
    #[must_use]
    pub fn new(ledger: S) -> Self {
        Self { ledger }
    }

    /// The ledger, for a caller that needs to read it directly.
    #[must_use]
    pub fn ledger(&self) -> &S {
        &self.ledger
    }

    /// How many identifiers the ledger remembers.
    #[must_use]
    pub fn bound(&self) -> Bound {
        self.ledger.bound()
    }

    /// How many identifiers the ledger remembers right now.
    ///
    /// Together with [`Self::bound`] this is the horizon: the oldest remembered identifier is
    /// forgotten after `bound - remembered + 1` further fresh claims.
    #[must_use]
    pub fn remembered(&self) -> usize {
        self.ledger.remembered()
    }

    /// Claim an event identifier.
    ///
    /// [`Outcome::First`] means this call won the identifier: act. [`Outcome::Duplicate`] means
    /// somebody already did: do not act. Both are answers, not errors, and a redelivery is the
    /// expected way to get the second.
    ///
    /// # Errors
    ///
    /// [`Refusal::EmptyIdentifier`] when the identifier is empty or whitespace only, or
    /// [`Refusal::Store`] when the ledger cannot be reached. Neither is permission to act.
    pub fn claim(&self, event_id: &str) -> Result<Outcome, Refusal> {
        if event_id.trim().is_empty() {
            return Err(Refusal::EmptyIdentifier);
        }
        Ok(match self.ledger.record(event_id)? {
            Recorded::Fresh { at, evicted } => Outcome::First(ClaimTicket {
                event_id: event_id.to_owned(),
                at,
                evicted,
            }),
            Recorded::Known { first, remaining } => Outcome::Duplicate(AlreadyClaimed {
                event_id: event_id.to_owned(),
                first,
                remaining,
            }),
        })
    }
}
