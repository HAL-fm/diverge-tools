//! The finding ledger: one finding, one entry, carried forward.
//!
//! # The merge rule
//!
//! A ledger is the record of what has been found before. Merging today's findings into it is a pure
//! function of three things - the ledger, the findings, and the instant the merge happens at - and
//! it answers three questions per finding:
//!
//! | the finding's fingerprint | state | count |
//! |---|---|---|
//! | was already in the ledger, unresolved | [`State::Recurring`] | previous count + 1 |
//! | was not in the ledger | [`State::New`] | 1 |
//! | is not among today's findings | [`State::Resolved`] | unchanged |
//! | is absent, but today's findings are not evidence | carried forward, unchanged | unchanged |
//!
//! A repeat therefore updates one entry instead of creating a second, and a condition that ended is
//! kept as resolved rather than deleted: the record of an outage that ended is evidence too.
//!
//! # Resolution needs evidence
//!
//! "Not among today's findings" is only a resolution when today's findings could have said otherwise.
//! Two cases are not evidence:
//!
//! - the run reports a [`Kind::NotFresh`] finding, so its measurement is undated, unreadable, out of
//!   the window or dated in the future;
//! - a prior entry's unit is reported [`Kind::Unmeasured`] in today's findings, so that unit was
//!   never looked at.
//!
//! In both cases the entry is carried forward with its state, count and `resolved_at` exactly as they
//! were, and `Merge::held` counts it. A condition that was not measured is not a condition that
//! ended: without this rule a stale or partial run resolved every open entry it failed to observe,
//! which is the absence-of-evidence-is-not-health rule arriving through the ledger instead of
//! through the report.
//!
//! `first_observed` is carried forward from the previous entry, and falls back to that entry's
//! `observed` when it has none, so the first time a condition was seen survives every later merge.
//! `resolved_at` is stamped from the instant the caller supplies, never from a clock.
//!
//! # Determinism
//!
//! The ledger arrives as a list and may arrive in any order: it is indexed by fingerprint and its
//! rows are re-grouped as *outstanding now*, *resolved by this merge* and *already resolved*, each in
//! fingerprint order. Two ledgers with the same entries in different orders therefore merge to the
//! same result, byte for byte, which is what makes a stored ledger diffable and a test of it stable.
//!
//! The reference implemented last-write-wins on a filename and appended in arrival order; both of
//! those are the deviations listed in the crate docs.
//!
//! # The ledger is data, not a file
//!
//! [`merge`] takes a [`Ledger`] and returns a [`Merge`]; nothing here reads or writes a path. The
//! caller decides where the rows live - a JSONL file, a table, a message - and persists
//! [`Merge::rows`] itself. This is the crate's largest deviation from the reference, which read and
//! rewrote a JSONL file and was therefore unable to run under a test harness with no filesystem.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::Refusal;
use crate::finding::{Finding, Findings, Kind, Severity};
use crate::fingerprint::Fingerprint;
use crate::timestamp::Timestamp;

/// Where one ledger entry stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum State {
    /// Seen for the first time in this merge.
    New,
    /// Seen before and still present.
    Recurring,
    /// Seen before and no longer present.
    Resolved,
}

impl State {
    /// A stable code: `"new"`, `"recurring"` or `"resolved"`.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Recurring => "recurring",
            Self::Resolved => "resolved",
        }
    }

    /// Read a state code.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "new" => Some(Self::New),
            "recurring" => Some(Self::Recurring),
            "resolved" => Some(Self::Resolved),
            _ => None,
        }
    }
}

impl fmt::Display for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

/// One ledger entry, as a caller reads it back from storage.
///
/// Every field is text or a number, because that is what a stored record is. [`LedgerRecord::restore`]
/// turns it into a record and refuses a severity, kind or state it does not know, so a record
/// written by a later version with a vocabulary this version does not have is refused rather than
/// read as something it is not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredRecord {
    /// The digest that identifies the finding.
    pub fingerprint: String,
    /// What the finding is about, as `host:<subject>`.
    pub source: String,
    /// The subject line.
    pub subject: String,
    /// The command that shows it.
    pub evidence: String,
    /// The severity code.
    pub severity: String,
    /// The kind code.
    pub kind: String,
    /// The observation instant the measurement carried, if it carried one.
    pub observed: Option<String>,
    /// The first instant this finding was seen.
    pub first_observed: Option<String>,
    /// How many times it has been seen.
    pub count: u64,
    /// The state code.
    pub state: String,
    /// When it stopped being present, if it has.
    pub resolved_at: Option<String>,
}

/// One entry in the finding ledger.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerRecord {
    fingerprint: Fingerprint,
    source: String,
    subject: String,
    evidence: String,
    severity: Severity,
    kind: Kind,
    observed: Option<String>,
    first_observed: Option<String>,
    count: u64,
    state: State,
    resolved_at: Option<String>,
}

impl LedgerRecord {
    /// Read a stored entry.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedFingerprint`] when the fingerprint is not 64 lowercase hex digits, and
    /// [`Refusal::MalformedRecord`] when the severity, kind or state is not one this version knows.
    pub fn restore(fields: StoredRecord) -> Result<Self, Refusal> {
        let fingerprint = Fingerprint::parse(&fields.fingerprint)?;
        let severity =
            Severity::parse(&fields.severity).ok_or_else(|| Refusal::MalformedRecord {
                field: "severity",
                found: fields.severity.clone(),
            })?;
        let kind = Kind::parse(&fields.kind).ok_or_else(|| Refusal::MalformedRecord {
            field: "kind",
            found: fields.kind.clone(),
        })?;
        let state = State::parse(&fields.state).ok_or_else(|| Refusal::MalformedRecord {
            field: "state",
            found: fields.state.clone(),
        })?;
        Ok(Self {
            fingerprint,
            source: fields.source,
            subject: fields.subject,
            evidence: fields.evidence,
            severity,
            kind,
            observed: fields.observed,
            first_observed: fields.first_observed,
            count: fields.count,
            state,
            resolved_at: fields.resolved_at,
        })
    }

    /// This entry as a caller would store it.
    #[must_use]
    pub fn stored(&self) -> StoredRecord {
        StoredRecord {
            fingerprint: self.fingerprint.as_str().to_owned(),
            source: self.source.clone(),
            subject: self.subject.clone(),
            evidence: self.evidence.clone(),
            severity: self.severity.code().to_owned(),
            kind: self.kind.code().to_owned(),
            observed: self.observed.clone(),
            first_observed: self.first_observed.clone(),
            count: self.count,
            state: self.state.code().to_owned(),
            resolved_at: self.resolved_at.clone(),
        }
    }

    /// The digest that identifies this entry.
    #[must_use]
    pub const fn fingerprint(&self) -> &Fingerprint {
        &self.fingerprint
    }

    /// What it is about, as `host:<subject>`.
    #[must_use]
    pub fn source(&self) -> &str {
        &self.source
    }

    /// The subject line.
    #[must_use]
    pub fn subject(&self) -> &str {
        &self.subject
    }

    /// The command that shows it.
    #[must_use]
    pub fn evidence(&self) -> &str {
        &self.evidence
    }

    /// How loudly it asks to be looked at.
    #[must_use]
    pub const fn severity(&self) -> Severity {
        self.severity
    }

    /// What kind of thing it is.
    #[must_use]
    pub const fn kind(&self) -> Kind {
        self.kind
    }

    /// The observation instant the measurement carried, if it carried one.
    #[must_use]
    pub fn observed(&self) -> Option<&str> {
        self.observed.as_deref()
    }

    /// The first instant this finding was seen.
    #[must_use]
    pub fn first_observed(&self) -> Option<&str> {
        self.first_observed.as_deref()
    }

    /// How many times it has been seen, this merge included.
    #[must_use]
    pub const fn count(&self) -> u64 {
        self.count
    }

    /// Where it stands.
    #[must_use]
    pub const fn state(&self) -> State {
        self.state
    }

    /// When it stopped being present.
    #[must_use]
    pub fn resolved_at(&self) -> Option<&str> {
        self.resolved_at.as_deref()
    }

    /// The entry for a finding seen for the first time.
    fn first(finding: &Finding) -> Self {
        Self {
            fingerprint: finding.fingerprint().clone(),
            source: finding.source().to_owned(),
            subject: finding.subject().to_owned(),
            evidence: finding.evidence().to_owned(),
            severity: finding.severity(),
            kind: finding.kind(),
            observed: finding.observed().map(str::to_owned),
            first_observed: finding.observed().map(str::to_owned),
            count: 1,
            state: State::New,
            resolved_at: None,
        }
    }

    /// The entry for a finding that was already in the ledger.
    ///
    /// The current finding's fields win, except for the first instant and the count, which are the
    /// two facts only the ledger knows.
    fn recurring(finding: &Finding, previous: &Self) -> Self {
        Self {
            fingerprint: finding.fingerprint().clone(),
            source: finding.source().to_owned(),
            subject: finding.subject().to_owned(),
            evidence: finding.evidence().to_owned(),
            severity: finding.severity(),
            kind: finding.kind(),
            observed: finding.observed().map(str::to_owned),
            first_observed: previous
                .first_observed
                .clone()
                .or_else(|| previous.observed.clone()),
            count: previous.count.saturating_add(1),
            state: State::Recurring,
            resolved_at: None,
        }
    }

    /// The entry for a finding that is no longer present.
    fn resolved(&self, at: Timestamp) -> Self {
        let mut resolved = self.clone();
        resolved.state = State::Resolved;
        resolved.resolved_at = Some(at.to_string());
        resolved
    }
}

impl fmt::Display for LedgerRecord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "[{}] {} x{} {}\n    evidence: {}",
            self.severity, self.state, self.count, self.subject, self.evidence
        )
    }
}

/// A ledger, as it arrives.
///
/// Held in fingerprint order, and refuses two entries for one fingerprint: the two would disagree
/// about a count, a first instant or a state, and picking one of them would make the merge depend on
/// which arrived first.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Ledger {
    rows: Vec<LedgerRecord>,
}

impl Ledger {
    /// A ledger with no entries.
    #[must_use]
    pub fn empty() -> Self {
        Self { rows: Vec::new() }
    }

    /// A ledger from stored entries.
    ///
    /// # Errors
    ///
    /// [`Refusal::DuplicateLedgerEntry`] when two entries carry one fingerprint.
    pub fn new(rows: Vec<LedgerRecord>) -> Result<Self, Refusal> {
        let mut rows = rows;
        rows.sort_by(|left, right| left.fingerprint.cmp(&right.fingerprint));
        let duplicate = rows.windows(2).find_map(|pair| {
            if let [left, right] = pair
                && left.fingerprint == right.fingerprint
            {
                Some(Refusal::DuplicateLedgerEntry {
                    fingerprint: left.fingerprint.as_str().to_owned(),
                })
            } else {
                None
            }
        });
        match duplicate {
            Some(fault) => Err(fault),
            None => Ok(Self { rows }),
        }
    }

    /// The entries, in fingerprint order.
    #[must_use]
    pub fn rows(&self) -> &[LedgerRecord] {
        &self.rows
    }

    /// How many entries there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether the ledger holds nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Whether an entry with this fingerprint is already here.
    #[must_use]
    pub fn contains(&self, fingerprint: &Fingerprint) -> bool {
        self.rows
            .binary_search_by(|row| row.fingerprint.cmp(fingerprint))
            .is_ok()
    }
}

/// The result of one merge: what is outstanding, what ended, and the ledger to store next.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Merge {
    merged: Vec<LedgerRecord>,
    resolved: Vec<LedgerRecord>,
    rows: Vec<LedgerRecord>,
    held: usize,
}

impl Merge {
    /// The findings that are outstanding now, in the order the findings were in.
    ///
    /// This is the reference's return value: a report of the current conditions, carrying the
    /// recurrence state each one has earned.
    #[must_use]
    pub fn merged(&self) -> &[LedgerRecord] {
        &self.merged
    }

    /// The entries this merge resolved: present before, absent now.
    #[must_use]
    pub fn resolved(&self) -> &[LedgerRecord] {
        &self.resolved
    }

    /// Every entry the caller should store next: outstanding first, then what this merge resolved,
    /// then what was already resolved. Each group is in fingerprint order, so two ledgers holding the
    /// same entries in different orders merge to the same `rows`.
    #[must_use]
    pub fn rows(&self) -> &[LedgerRecord] {
        &self.rows
    }

    /// How many entries are outstanding now.
    #[must_use]
    pub fn len(&self) -> usize {
        self.merged.len()
    }

    /// How many prior entries were carried forward unresolved because this run could not speak to
    /// them: the findings were not fresh, or the entry's unit was reported unmeasured.
    ///
    /// They are outstanding, so they are counted alongside [`Self::merged`] rather than as resolved,
    /// but they are not among today's findings, so they are not in that list.
    #[must_use]
    pub const fn held(&self) -> usize {
        self.held
    }

    /// Whether nothing is outstanding.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.merged.is_empty() && self.held == 0
    }
}

impl fmt::Display for Merge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} outstanding, {} resolved by this merge, {} stored",
            self.merged.len() + self.held,
            self.resolved.len(),
            self.rows.len()
        )
    }
}

/// Merge findings into a ledger, resolving what is no longer present, at the instant `at`.
///
/// The merge is deterministic: it reads nothing but its three arguments, and its output order is
/// derived from fingerprints. Calling it twice with the same arguments returns the same rows.
#[must_use]
pub fn merge(ledger: &Ledger, findings: &Findings, at: Timestamp) -> Merge {
    let mut previous: BTreeMap<&Fingerprint, &LedgerRecord> = BTreeMap::new();
    for row in ledger.rows() {
        previous.insert(row.fingerprint(), row);
    }

    // Whether this run is evidence at all, and which units it never looked at. Neither is a
    // statement about a condition, so neither may resolve one.
    let evidence_is_stale = findings
        .rows()
        .iter()
        .any(|finding| finding.kind() == Kind::NotFresh);
    let unmeasured: BTreeSet<(&str, &str)> = findings
        .rows()
        .iter()
        .filter(|finding| finding.kind() == Kind::Unmeasured)
        .filter_map(|finding| unit_of(finding.subject()).map(|unit| (finding.source(), unit)))
        .collect();

    let mut merged = Vec::with_capacity(findings.len());
    for finding in findings.rows() {
        let record = match previous.remove(finding.fingerprint()) {
            Some(prior) => LedgerRecord::recurring(finding, prior),
            None => LedgerRecord::first(finding),
        };
        merged.push(record);
    }

    // Whatever is left was in the ledger and is not in today's findings. A condition that ended is
    // resolved, not deleted; one that was already resolved keeps the instant it ended. One this run
    // could not speak to is neither: a stale run resolved nothing, and an unmeasured unit says the
    // unit was never looked at.
    let mut resolved = Vec::new();
    let mut carried = Vec::new();
    let mut held = 0_usize;
    for (_, record) in previous {
        if record.state == State::Resolved {
            carried.push(record.clone());
            continue;
        }
        let never_looked_at = unit_of(record.subject())
            .is_some_and(|unit| unmeasured.contains(&(record.source(), unit)));
        if evidence_is_stale || never_looked_at {
            carried.push(record.clone());
            held += 1;
        } else {
            resolved.push(record.resolved(at));
        }
    }

    let mut rows = Vec::with_capacity(merged.len() + resolved.len() + carried.len());
    rows.extend(merged.iter().cloned());
    rows.extend(resolved.iter().cloned());
    rows.extend(carried);
    Merge {
        merged,
        resolved,
        rows,
        held,
    }
}

/// The unit a subject names, when it names one.
///
/// Two kinds name a unit and they phrase it differently: an unmeasured unit is
/// `unmeasured unit: NAME`, an absent one is `declared unit not active: NAME (STATE)`. The ledger
/// compares them on the unit, so an entry about a unit this run never measured is not mistaken for a
/// unit this run cleared. A listener subject names a port rather than a unit and answers nothing.
fn unit_of(subject: &str) -> Option<&str> {
    if let Some(rest) = subject.strip_prefix("unmeasured unit: ") {
        return Some(rest);
    }
    let rest = subject.strip_prefix("declared unit not active: ")?;
    rest.rsplit_once(" (").map(|(unit, _)| unit)
}
