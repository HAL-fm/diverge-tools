//! What was measured about a subject, as data.
//!
//! An [`Observation`] is a collection somebody else ran: the units it looked at and what they
//! answered, the TCP ports it saw listening, the instant it says it measured, and the command it
//! says produced it. Nothing here is probed - a probe is a side effect, and side effects belong to
//! the caller (deviation: the reference ran `systemctl` and `ss` itself).
//!
//! Two absences are kept apart, because they mean different things and the reference blurred them:
//!
//! - a unit the collection looked at and found not running is **absent**;
//! - a unit the collection never looked at is **unmeasured**, and it is a fault in the measurement
//!   rather than a statement about the subject.
//!
//! The collection's own timestamp is carried as the raw text it arrived as, and is not interpreted
//! until a window judges it. That is what lets an unreadable timestamp be reported as
//! [`NotEvidence::Unreadable`](crate::NotEvidence) instead of becoming a default.

use std::fmt;

use crate::declaration::{Port, Subject, identifier_problem};
use crate::freshness::Evidence;
use crate::timestamp::Timestamp;
use crate::{Refusal, select};

/// What one unit answered when it was measured.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnitMeasurement {
    name: String,
    state: Option<String>,
    active: bool,
    evidence: Option<String>,
}

impl UnitMeasurement {
    /// A measured unit.
    ///
    /// `state` is the word the measurement produced - `active`, `failed`, `inactive` - and is
    /// optional because a measurement that produced nothing is still a measurement that happened.
    /// `active` is the answer the check turns on, and is separate from `state` on purpose: a state
    /// this crate has never seen is carried into the finding's subject rather than judged.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedUnit`] when the name is not an identifier,
    /// [`Refusal::MalformedState`] when the state word is not one.
    pub fn new(name: &str, state: Option<&str>, active: bool) -> Result<Self, Refusal> {
        if let Some(problem) = identifier_problem(name) {
            return Err(Refusal::MalformedUnit {
                found: name.to_owned(),
                problem,
            });
        }
        let state = match state {
            None => None,
            Some(text) => match identifier_problem(text) {
                Some(problem) => {
                    return Err(Refusal::MalformedState {
                        found: text.to_owned(),
                        problem,
                    });
                }
                None => Some(text.to_owned()),
            },
        };
        Ok(Self {
            name: name.to_owned(),
            state,
            active,
            evidence: None,
        })
    }

    /// Attach the command this measurement was made with.
    ///
    /// The evidence is opaque text and is copied into a finding verbatim. It is part of the
    /// fingerprint, so a caller that puts a volatile value in it - a timestamp, a byte count - gets a
    /// new finding on every run instead of one that recurs. Keep it the command a reader can re-run.
    #[must_use]
    pub fn with_evidence(mut self, evidence: &str) -> Self {
        self.evidence = Some(evidence.to_owned());
        self
    }

    /// The unit's name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The state word the measurement produced, if it produced one.
    #[must_use]
    pub fn state(&self) -> Option<&str> {
        self.state.as_deref()
    }

    /// The state word, or `unknown` when the measurement produced none.
    #[must_use]
    pub fn state_or_unknown(&self) -> &str {
        self.state.as_deref().unwrap_or("unknown")
    }

    /// Whether the measurement says the unit is running.
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.active
    }

    /// The command that produced this measurement.
    #[must_use]
    pub fn evidence(&self) -> Option<&str> {
        self.evidence.as_deref()
    }

    /// The command a reader can re-run to check this unit: the carried one, or the standard query
    /// for a unit that is managed this way.
    #[must_use]
    pub fn command(&self) -> String {
        match self.evidence.as_deref() {
            Some(evidence) => evidence.to_owned(),
            None => format!("systemctl is-active {}", self.name),
        }
    }
}

impl fmt::Display for UnitMeasurement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} {} ({})",
            self.name,
            if self.active { "active" } else { "not active" },
            self.state_or_unknown()
        )
    }
}

/// What one collection measured about one subject.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observation {
    subject: Subject,
    observed: Option<String>,
    collector: Option<String>,
    units: Vec<UnitMeasurement>,
    listeners: Vec<Port>,
}

impl Observation {
    /// A collection's result.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedSubject`] when the subject is not an identifier,
    /// [`Refusal::MalformedPort`] for a port that is not a port, and
    /// [`Refusal::DuplicateMeasurement`] when one unit was measured twice - a last-write-wins
    /// reading of a duplicated measurement depends on the order the pairs arrived in, and this crate
    /// does not make a decision out of arrival order.
    pub fn new(
        subject: &str,
        observed: Option<&str>,
        collector: Option<&str>,
        units: Vec<UnitMeasurement>,
        listeners: Vec<u16>,
    ) -> Result<Self, Refusal> {
        let subject = Subject::parse(subject)?;
        let mut units = units;
        units.sort_by(|left, right| left.name().cmp(right.name()));

        let mut faults = Vec::new();
        for pair in units.windows(2) {
            if let [left, right] = pair
                && left.name() == right.name()
            {
                faults.push(Refusal::DuplicateMeasurement {
                    unit: left.name().to_owned(),
                });
            }
        }
        let mut ports = Vec::with_capacity(listeners.len());
        for port in listeners {
            match Port::new(port) {
                Ok(port) => ports.push(port),
                Err(fault) => faults.push(fault),
            }
        }
        if let Some(fault) = select(faults) {
            return Err(fault);
        }
        ports.sort();
        ports.dedup();
        Ok(Self {
            subject,
            observed: observed.map(str::to_owned),
            collector: collector.map(str::to_owned),
            units,
            listeners: ports,
        })
    }

    /// The subject this collection is about.
    #[must_use]
    pub const fn subject(&self) -> &Subject {
        &self.subject
    }

    /// The instant the collection says it measured, exactly as it was carried.
    ///
    /// Unparsed on purpose: what to do with text that is not a timestamp is a freshness question,
    /// and answering it here would mean refusing the collection instead of reporting it.
    #[must_use]
    pub fn observed(&self) -> Option<&str> {
        self.observed.as_deref()
    }

    /// The instant the collection says it measured, parsed.
    ///
    /// # Errors
    ///
    /// [`TimestampFault`](crate::TimestampFault) when the carried text is missing or is not a UTC
    /// instant.
    pub fn observed_at(&self) -> Result<Timestamp, crate::TimestampFault> {
        match self.observed() {
            Some(text) => Timestamp::parse(text),
            None => Err(crate::TimestampFault::missing()),
        }
    }

    /// The command the caller says produced this collection.
    #[must_use]
    pub fn collector(&self) -> Option<&str> {
        self.collector.as_deref()
    }

    /// The measured units, ordered by name.
    #[must_use]
    pub fn units(&self) -> &[UnitMeasurement] {
        &self.units
    }

    /// The measured units' names.
    pub fn unit_names(&self) -> impl Iterator<Item = &str> {
        self.units.iter().map(UnitMeasurement::name)
    }

    /// The TCP ports seen listening, ordered and deduplicated.
    #[must_use]
    pub fn listeners(&self) -> &[Port] {
        &self.listeners
    }

    /// What this collection measured about one unit, if it measured it at all.
    #[must_use]
    pub fn unit(&self, name: &str) -> Option<&UnitMeasurement> {
        self.units
            .binary_search_by(|unit| unit.name().cmp(name))
            .ok()
            .and_then(|index| self.units.get(index))
    }

    /// Whether the collection saw `port` listening.
    #[must_use]
    pub fn listens(&self, port: Port) -> bool {
        self.listeners.binary_search(&port).is_ok()
    }

    /// This collection's evidence about its own subject, for a window to judge.
    #[must_use]
    pub fn evidence(&self) -> Evidence<'_> {
        Evidence::Measured {
            observed: self.observed(),
        }
    }

    /// The command a reader can re-run to check the collection: the carried one, or a plain
    /// instruction naming the subject.
    ///
    /// It carries no timestamp and no count, because it goes into a finding's fingerprint.
    #[must_use]
    pub fn collection_command(&self) -> String {
        match self.collector.as_deref() {
            Some(collector) => collector.to_owned(),
            None => format!("re-run the collection of {}", self.subject),
        }
    }
}

impl fmt::Display for Observation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} measured {}: {} unit(s), {} listener(s), observed {}",
            self.subject,
            self.observed().unwrap_or("undated"),
            self.units.len(),
            self.listeners.len(),
            self.observed().unwrap_or("never")
        )
    }
}
