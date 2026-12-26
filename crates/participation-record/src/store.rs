//! Where records live, and the token that makes a lost write detectable.
//!
//! The reference kept records as one file per participant and one file per event, read by a tool
//! server that had ambient authority over the filesystem: it listed a directory, parsed what it found,
//! and skipped whatever it could not parse. That is a store that cannot tell a clean directory from a
//! damaged one - a malformed record simply disappears from a listing - and it has no way to say
//! "somebody else wrote while you were deciding".
//!
//! So the store is a seam here. [`RecordStore`] is two methods, load and conditional save, and the
//! token that makes a race detectable is the store's own [`StoreRevision`], not the content of what it
//! holds. A revision advances on every successful save, whatever caused it; a caller carries the
//! revision it loaded and a save that finds another one refuses to write. [`MemoryStore`] is the
//! in-memory default, with the same compare-and-swap a durable store owes, so tests exercise the
//! concurrency contract rather than a simplified version of it.
//!
//! A save that finds the store moved returns `Ok(false)` and writes nothing: the caller drops its
//! decision rather than overwriting one it never saw. [`Records`] turns that into
//! [`Error::Conflict`].
//!
//! # Append-only events, and why there is no `delete`
//!
//! A participant can be updated - its label, its claims and its status move - but there is no delete:
//! a participant that a past event cites must keep resolving, or the events become unattributable. An
//! event is append-only for the same reason, and re-recording one is [`Error::DuplicateEvent`]. What
//! this crate does not model is the *correction*: an event that was wrong is superseded by another
//! event that relates to it, which is why `related` exists and why nothing here rewrites history.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Mutex;

use crate::event::ParticipationEvent;
use crate::{Error, IdentityClaim, Participant, Rules};

/// The store's write token.
///
/// Opaque on purpose: a caller carries it from [`RecordStore::load`] to [`RecordStore::save`] and
/// never computes one. What a store counts with it is the store's business - a row version, a
/// sequence, a transaction id - as long as every successful save advances it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct StoreRevision(u64);

impl StoreRevision {
    /// The revision a store answers before its first save.
    #[must_use]
    pub const fn initial() -> Self {
        Self(0)
    }

    /// The revision as a number, for a store that persists it.
    #[must_use]
    pub const fn value(self) -> u64 {
        self.0
    }
}

impl fmt::Display for StoreRevision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "revision {}", self.0)
    }
}

/// Why a store could not be read or written.
///
/// A newtype: the store is implemented outside this crate, and a file and a database have nothing in
/// common to enumerate. [`StoreError::new`] is public so an implementation can build one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreError(String);

impl StoreError {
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

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for StoreError {}

/// Where participants and their events are kept.
///
/// A load answers the ledger **and the revision it was read at**. A save is conditional on that
/// revision: an implementation returns `Ok(false)` when the store has moved - and must not write - so
/// the caller drops its write rather than clobbering a decision it never saw. Every successful save
/// advances the revision, whatever the write was.
///
/// Implementations are trusted to be atomic between the compare and the write: that is what the trait
/// asks for, and a store that cannot do it cannot implement this trait honestly.
pub trait RecordStore {
    /// Read the whole ledger and the revision it is at.
    ///
    /// # Errors
    ///
    /// [`StoreError`] when the store cannot be read. "Nothing recorded yet" is an empty [`Ledger`] at
    /// [`StoreRevision::initial`], not an error.
    fn load(&self) -> Result<(Ledger, StoreRevision), StoreError>;

    /// Write the ledger if the store is still at `expected`, and report whether it was written.
    ///
    /// # Errors
    ///
    /// [`StoreError`] when the write cannot be attempted.
    fn save(&self, ledger: &Ledger, expected: StoreRevision) -> Result<bool, StoreError>;
}

/// The ledger: every participant, every event, and the invariants between them.
///
/// The claim index is **derived on demand** rather than stored beside the records. A separate index is
/// a second source of truth, and a second source of truth is how two participants end up holding the
/// same claim after a partial write. Scanning is linear in participants and the scan order is the
/// identifier order, so the answer is deterministic as well as correct.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ledger {
    participants: BTreeMap<String, Participant>,
    events: BTreeMap<String, ParticipationEvent>,
}

impl Ledger {
    /// An empty ledger.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The participant under an identifier, if the ledger holds one.
    #[must_use]
    pub fn participant(&self, id: &str) -> Option<&Participant> {
        self.participants.get(id)
    }

    /// Every participant, in identifier order.
    pub fn participants(&self) -> impl Iterator<Item = &Participant> {
        self.participants.values()
    }

    /// The event under an identifier, if the ledger holds one.
    #[must_use]
    pub fn event(&self, id: &str) -> Option<&ParticipationEvent> {
        self.events.get(id)
    }

    /// Every event, in identifier order.
    pub fn events(&self) -> impl Iterator<Item = &ParticipationEvent> {
        self.events.values()
    }

    /// How many participants the ledger holds.
    #[must_use]
    pub fn participant_count(&self) -> usize {
        self.participants.len()
    }

    /// How many events the ledger holds.
    #[must_use]
    pub fn event_count(&self) -> usize {
        self.events.len()
    }

    /// Whether the ledger holds nothing at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.participants.is_empty() && self.events.is_empty()
    }

    /// Which participant holds a platform claim, if one does.
    ///
    /// This is the question the whole crate answers: one participant, one canonical identifier, many
    /// platform claims. A lookup answers at most one identifier, and the ledger's insert path is what
    /// keeps it that way.
    #[must_use]
    pub fn claimant(&self, platform: &str, identifier: &str) -> Option<&str> {
        self.participants
            .values()
            .find(|participant| participant.holds_claim(platform, identifier))
            .map(|participant| participant.id.as_str())
    }

    /// The events attributed to one participant, by the instant they happened and then by identifier.
    ///
    /// The instant is compared as text. That is exact for timestamps that share an offset, which is
    /// what a deployment that normalises on write produces, and it is a stable order regardless -
    /// which is what a test needs.
    #[must_use]
    pub fn events_of(&self, participant: &str) -> Vec<&ParticipationEvent> {
        let mut events: Vec<&ParticipationEvent> = self
            .events
            .values()
            .filter(|event| event.participant == participant)
            .collect();
        events.sort_by(|left, right| {
            left.occurred_at
                .cmp(&right.occurred_at)
                .then_with(|| left.id.cmp(&right.id))
        });
        events
    }

    /// Add a participant.
    ///
    /// # Errors
    ///
    /// Whatever [`Participant::validate`] refuses, [`Error::DuplicateParticipant`] when the identifier
    /// is already held, or [`Error::ConflictingClaim`] when a claim is already held by somebody else or
    /// the participant's identifier is already held as somebody else's claim.
    pub fn insert_participant(
        &mut self,
        rules: &Rules,
        participant: Participant,
    ) -> Result<(), Error> {
        participant.validate(rules)?;
        if self.participants.contains_key(&participant.id) {
            return Err(Error::DuplicateParticipant(participant.id));
        }
        for claim in &participant.claims {
            self.refuse_foreign_claim(&participant.id, claim)?;
        }
        self.refuse_claimed_identifier(&participant)?;
        self.participants
            .insert(participant.id.clone(), participant);
        Ok(())
    }

    /// Replace the record held under an identifier.
    ///
    /// A participant's label, status, claims and grants move; its identifier does not. That is the
    /// whole reason the two are separate fields, so an update is "the same identifier, a new record",
    /// and the identifier is what makes it an update rather than a second participant. The claim
    /// checks run again, because a replacement can introduce a claim that belongs to somebody else
    /// just as easily as an insert can - and the claims it *keeps* are its own, so they are not a
    /// conflict with itself.
    ///
    /// # Errors
    ///
    /// Whatever [`Participant::validate`] refuses, [`Error::UnknownParticipant`] when the identifier is
    /// not held (an update is not an insert), or [`Error::ConflictingClaim`].
    pub fn replace_participant(
        &mut self,
        rules: &Rules,
        participant: Participant,
    ) -> Result<(), Error> {
        participant.validate(rules)?;
        if !self.participants.contains_key(&participant.id) {
            return Err(Error::UnknownParticipant(participant.id));
        }
        for claim in &participant.claims {
            self.refuse_foreign_claim(&participant.id, claim)?;
        }
        // An update cannot move the identifier, so this cannot introduce a new collision through this
        // API. It is checked anyway because a ledger is loaded from a store: state written before this
        // rule existed, or by another writer, has to be caught when it is next written, not trusted.
        self.refuse_claimed_identifier(&participant)?;
        self.participants
            .insert(participant.id.clone(), participant);
        Ok(())
    }

    /// Refuse a claim that resolves to somebody else.
    ///
    /// Two ways a claim can belong to another participant: another participant holds the same
    /// platform identifier, or the identifier *is* another participant's canonical identifier. The
    /// second is easy to miss and worse than the first - it makes a platform row and a record the same
    /// token, so a consumer cannot tell which one a citation meant.
    fn refuse_foreign_claim(&self, claiming: &str, claim: &IdentityClaim) -> Result<(), Error> {
        let conflict = |held_by: &str| Error::ConflictingClaim {
            platform: claim.platform.clone(),
            identifier: claim.identifier.clone(),
            held_by: held_by.to_owned(),
            claimed_by: claiming.to_owned(),
        };
        if let Some(holder) = self.claimant(&claim.platform, &claim.identifier)
            && holder != claiming
        {
            return Err(conflict(holder));
        }
        if self.participants.contains_key(&claim.identifier) && claim.identifier != claiming {
            return Err(conflict(&claim.identifier));
        }
        Ok(())
    }

    /// Refuse a canonical identifier that another participant already claims on a platform.
    ///
    /// The mirror of [`Self::refuse_foreign_claim`], and the reason it is needed is **order**. A
    /// platform claim naming a token was refused when the participant that owns that token already
    /// existed, while the same pair arriving the other way round was accepted: which of the two rows
    /// was written first decided the answer. A record whose purpose is checkable attribution cannot
    /// have an answer that depends on write order, and two rows written months apart on two machines
    /// is exactly how the two orders occur in practice.
    ///
    /// The collision is reported the same way from either direction - the claim's platform and
    /// identifier, the participant holding it, and the participant that wanted the token - so a
    /// consumer reading a refusal does not have to know which row arrived first.
    fn refuse_claimed_identifier(&self, participant: &Participant) -> Result<(), Error> {
        for other in self.participants.values() {
            if other.id == participant.id {
                continue;
            }
            for claim in &other.claims {
                if claim.identifier == participant.id {
                    return Err(Error::ConflictingClaim {
                        platform: claim.platform.clone(),
                        identifier: claim.identifier.clone(),
                        held_by: other.id.clone(),
                        claimed_by: participant.id.clone(),
                    });
                }
            }
        }
        Ok(())
    }

    /// Record an event.
    ///
    /// # Errors
    ///
    /// Whatever [`ParticipationEvent::validate`] refuses, [`Error::DuplicateEvent`], or
    /// [`Error::UnknownParticipant`]/[`Error::UnknownEvent`] when a reference does not resolve.
    pub fn append_event(&mut self, rules: &Rules, event: ParticipationEvent) -> Result<(), Error> {
        event.validate(rules)?;
        if self.events.contains_key(&event.id) {
            return Err(Error::DuplicateEvent(event.id));
        }
        let mut referenced: Vec<&str> = vec![event.participant.as_str()];
        if let Some(requester) = &event.requester {
            referenced.push(requester);
        }
        referenced.extend(event.reviewers.iter().map(String::as_str));
        if let Some(producer) = &event.producer {
            referenced.push(&producer.participant);
        }
        for id in referenced {
            if !self.participants.contains_key(id) {
                return Err(Error::UnknownParticipant(id.to_owned()));
            }
        }
        if let Some(receipt) = &event.receipt
            && !self.participants.contains_key(&receipt.actor)
        {
            return Err(Error::UnknownParticipant(receipt.actor.clone()));
        }
        for related in &event.related {
            if !self.events.contains_key(related) {
                return Err(Error::UnknownEvent(related.clone()));
            }
        }
        self.events.insert(event.id.clone(), event);
        Ok(())
    }
}

/// The in-memory default: a `Mutex` around one ledger and its revision, with the same
/// compare-and-swap a durable store owes.
#[derive(Debug, Default)]
pub struct MemoryStore {
    inner: Mutex<Held>,
}

#[derive(Debug, Default, Clone)]
struct Held {
    ledger: Ledger,
    revision: u64,
}

impl MemoryStore {
    /// An empty store, at [`StoreRevision::initial`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A copy of what the store holds now, for an assertion.
    ///
    /// # Panics
    ///
    /// Panics when the lock is poisoned, which means another thread panicked while holding it: the
    /// ledger may be half-written and continuing would be worse than stopping.
    #[must_use]
    pub fn snapshot(&self) -> Ledger {
        self.inner
            .lock()
            .expect("the in-memory store's lock is not poisoned")
            .ledger
            .clone()
    }

    /// The revision the store is at, for an assertion.
    ///
    /// # Panics
    ///
    /// As [`MemoryStore::snapshot`].
    #[must_use]
    pub fn revision(&self) -> StoreRevision {
        StoreRevision(
            self.inner
                .lock()
                .expect("the in-memory store's lock is not poisoned")
                .revision,
        )
    }
}

impl RecordStore for MemoryStore {
    fn load(&self) -> Result<(Ledger, StoreRevision), StoreError> {
        let held = self
            .inner
            .lock()
            .map_err(|_| StoreError::new("the in-memory store's lock is poisoned"))?;
        Ok((held.ledger.clone(), StoreRevision(held.revision)))
    }

    fn save(&self, ledger: &Ledger, expected: StoreRevision) -> Result<bool, StoreError> {
        let mut held = self
            .inner
            .lock()
            .map_err(|_| StoreError::new("the in-memory store's lock is poisoned"))?;
        if held.revision != expected.value() {
            return Ok(false);
        }
        held.ledger = ledger.clone();
        // Every successful save moves the token, whatever the write was.
        held.revision = held.revision.saturating_add(1);
        Ok(true)
    }
}

/// The record surface a caller uses: rules in, records in, records out, atomically.
///
/// Every method that writes does the same three things: load the ledger and its revision, apply the
/// change to that copy, save conditionally. A save that finds the store moved is [`Error::Conflict`],
/// never a silent retry - a retry would apply a decision to a ledger it was not made against.
#[derive(Debug)]
pub struct Records<S: RecordStore> {
    rules: Rules,
    store: S,
}

impl<S: RecordStore> Records<S> {
    /// The record surface over a store, with the rules the deployment configured.
    #[must_use]
    pub fn new(rules: Rules, store: S) -> Self {
        Self { rules, store }
    }

    /// The rules this surface validates with.
    #[must_use]
    pub fn rules(&self) -> &Rules {
        &self.rules
    }

    /// The store, for an assertion or a caller that needs to read it directly.
    #[must_use]
    pub fn store(&self) -> &S {
        &self.store
    }

    /// Add a participant.
    ///
    /// # Errors
    ///
    /// Whatever [`Ledger::insert_participant`] refuses, [`Error::Store`] or [`Error::Conflict`].
    pub fn add_participant(&self, participant: Participant) -> Result<(), Error> {
        let (mut ledger, at) = self.store.load()?;
        ledger.insert_participant(&self.rules, participant)?;
        self.commit(&ledger, at)
    }

    /// Record an event.
    ///
    /// # Errors
    ///
    /// Whatever [`Ledger::append_event`] refuses, [`Error::Store`] or [`Error::Conflict`].
    pub fn record_event(&self, event: ParticipationEvent) -> Result<(), Error> {
        let (mut ledger, at) = self.store.load()?;
        ledger.append_event(&self.rules, event)?;
        self.commit(&ledger, at)
    }

    /// The participant under an identifier.
    ///
    /// # Errors
    ///
    /// [`Error::Store`] when the ledger cannot be read.
    pub fn participant(&self, id: &str) -> Result<Option<Participant>, Error> {
        Ok(self.store.load()?.0.participant(id).cloned())
    }

    /// Replace the record held under an identifier, atomically.
    ///
    /// # Errors
    ///
    /// Whatever [`Ledger::replace_participant`] refuses, [`Error::Store`] or [`Error::Conflict`].
    pub fn update_participant(&self, participant: Participant) -> Result<(), Error> {
        let (mut ledger, at) = self.store.load()?;
        ledger.replace_participant(&self.rules, participant)?;
        self.commit(&ledger, at)
    }

    /// Every participant, in identifier order.
    ///
    /// # Errors
    ///
    /// [`Error::Store`] when the ledger cannot be read.
    pub fn participants(&self) -> Result<Vec<Participant>, Error> {
        Ok(self.store.load()?.0.participants().cloned().collect())
    }

    /// Which participant holds a platform claim.
    ///
    /// # Errors
    ///
    /// [`Error::Store`] when the ledger cannot be read.
    pub fn claimant(&self, platform: &str, identifier: &str) -> Result<Option<String>, Error> {
        Ok(self
            .store
            .load()?
            .0
            .claimant(platform, identifier)
            .map(str::to_owned))
    }

    /// The events attributed to one participant, in the order they happened.
    ///
    /// # Errors
    ///
    /// [`Error::Store`] when the ledger cannot be read.
    pub fn events_of(&self, participant: &str) -> Result<Vec<ParticipationEvent>, Error> {
        Ok(self
            .store
            .load()?
            .0
            .events_of(participant)
            .into_iter()
            .cloned()
            .collect())
    }

    fn commit(&self, ledger: &Ledger, at: StoreRevision) -> Result<(), Error> {
        if self.store.save(ledger, at)? {
            Ok(())
        } else {
            Err(Error::Conflict)
        }
    }
}
