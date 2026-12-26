//! The three dialects as their own systems write them, and the one place their words are translated.
//!
//! Each record here is a *raw* record: the shape and vocabulary of the system that produced it, not
//! of this crate. The placement dialect says a subject is `seated` in a `zone` on a `node` and
//! carries one instant, `seated_at`. The readiness dialect says `ready` or `not-ready` and writes
//! the names it checked against as a single comma-separated field. The purpose dialect calls the
//! reason a subject exists an `intent`.
//!
//! Nothing outside this module sees those words. [`PlacementRecord::normalise`] and its two
//! siblings turn a raw record into [`crate::Placement`], [`crate::Readiness`] and
//! [`crate::Purpose`], and they are the only validation a record gets: a source adapter stores what
//! another system wrote and does not launder it, so the projection judges it here rather than
//! trusting the seam.
//!
//! # Why the raw records derive `Ord`
//!
//! Sorting is how the projection stops depending on arrival order. A dialect's records for one
//! subject are sorted by their whole value before anything is joined, so two adapters that returned
//! the same records in two orders produce the same view - including when they disagree about the
//! body of a record that carries the same identifier.

use crate::time;
use crate::{
    Error, PLACEMENT_ROLE, PURPOSE_ROLE, Placement, PlacementState, Purpose, READINESS_ROLE,
    Readiness, ReadinessState, Rules, is_ascii_token, require,
};

/// A placement record as the placement dialect writes it.
///
/// The site is called a `zone`, the host a `node`, and the state is one of `seated` or `vacated`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct PlacementRecord {
    /// The record's identifier, under the profile's `subject.placement` role.
    pub id: String,
    /// The subject it is about, by subject identifier.
    pub subject: String,
    /// The site, which this dialect calls a zone.
    pub zone: String,
    /// The host, which this dialect calls a node, when it names one.
    pub node: Option<String>,
    /// When the subject was seated, as RFC 3339 text.
    pub seated_at: String,
    /// `seated` or `vacated`.
    pub state: String,
}

impl PlacementRecord {
    /// A placement record with no host.
    ///
    /// Nothing is validated here. A record that another system wrote is stored as it wrote it; the
    /// gate is [`PlacementRecord::normalise`], which runs inside the projection.
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        subject: impl Into<String>,
        zone: impl Into<String>,
        state: impl Into<String>,
        seated_at: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            subject: subject.into(),
            zone: zone.into(),
            node: None,
            seated_at: seated_at.into(),
            state: state.into(),
        }
    }

    /// Name the node the subject sits on.
    #[must_use]
    pub fn on(mut self, node: impl Into<String>) -> Self {
        self.node = Some(node.into());
        self
    }

    /// Normalise into the projection's own shape.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidIdentifier`] when the record or the subject is not an identifier of its role,
    /// [`Error::MissingField`] for an empty site, host or instant, [`Error::Malformed`] for a value
    /// carrying surrounding whitespace, [`Error::UnknownWord`] for a state outside `seated` or
    /// `vacated`, or [`Error::InvalidTimestamp`] for an instant that is not RFC 3339.
    pub fn normalise(&self, rules: &Rules) -> Result<Placement, Error> {
        rules.check(PLACEMENT_ROLE, &self.id)?;
        rules.subject(&self.subject)?;
        let site = require("placement.zone", &self.zone)?;
        let host = match &self.node {
            Some(node) => Some(require("placement.node", node)?),
            None => None,
        };
        let state = PlacementState::parse(&self.state)?;
        time::check("placement.seated_at", &self.seated_at)?;
        Ok(Placement {
            record: self.id.clone(),
            site,
            host,
            state,
            recorded_at: self.seated_at.clone(),
        })
    }
}

/// A readiness record as the readiness dialect writes it.
///
/// Unlike the placement dialect, this one carries the names it checked against, and it writes them
/// as one comma-separated field rather than as a list: the same system, two shapes.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ReadinessRecord {
    /// The record's identifier, under the profile's `subject.readiness` role.
    pub id: String,
    /// The subject it is about, by subject identifier.
    pub subject: String,
    /// `ready`, `not-ready` or `pending`.
    pub state: String,
    /// When the state was checked, as RFC 3339 text.
    pub checked_at: String,
    /// The criteria, as one comma-separated field.
    pub criteria: String,
}

impl ReadinessRecord {
    /// A readiness record.
    ///
    /// Nothing is validated here; see [`ReadinessRecord::normalise`].
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        subject: impl Into<String>,
        state: impl Into<String>,
        checked_at: impl Into<String>,
        criteria: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            subject: subject.into(),
            state: state.into(),
            checked_at: checked_at.into(),
            criteria: criteria.into(),
        }
    }

    /// Normalise into the projection's own shape.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidIdentifier`], [`Error::MissingField`], [`Error::Malformed`] - including a
    /// criteria list with an empty member or a repeated one - [`Error::UnknownWord`] for a state
    /// outside `ready`/`not-ready`/`pending`, or [`Error::InvalidTimestamp`].
    pub fn normalise(&self, rules: &Rules) -> Result<Readiness, Error> {
        rules.check(READINESS_ROLE, &self.id)?;
        rules.subject(&self.subject)?;
        if self.criteria.trim().is_empty() {
            return Err(Error::MissingField("readiness.criteria"));
        }
        let criteria = split_criteria(&self.criteria)?;
        let state = ReadinessState::parse(&self.state)?;
        time::check("readiness.checked_at", &self.checked_at)?;
        Ok(Readiness {
            record: self.id.clone(),
            state,
            checked_at: self.checked_at.clone(),
            criteria,
        })
    }
}

/// A purpose record as the purpose dialect writes it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct PurposeRecord {
    /// The record's identifier, under the profile's `subject.purpose` role.
    pub id: String,
    /// The subject it is about, by subject identifier.
    pub subject: String,
    /// The declared reason, which this dialect calls an intent.
    pub intent: String,
    /// When it was declared, as RFC 3339 text.
    pub declared_at: String,
    /// Who declared it, when the record names somebody.
    pub declared_by: Option<String>,
}

impl PurposeRecord {
    /// A purpose record with no declaring party.
    ///
    /// Nothing is validated here; see [`PurposeRecord::normalise`].
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        subject: impl Into<String>,
        intent: impl Into<String>,
        declared_at: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            subject: subject.into(),
            intent: intent.into(),
            declared_at: declared_at.into(),
            declared_by: None,
        }
    }

    /// Name who declared the purpose.
    #[must_use]
    pub fn by(mut self, who: impl Into<String>) -> Self {
        self.declared_by = Some(who.into());
        self
    }

    /// Normalise into the projection's own shape.
    ///
    /// `declared_by` is opaque to this crate: it is whoever the deployment says declared the
    /// purpose, and no role binding is assumed for it. It is checked only for shape.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidIdentifier`], [`Error::MissingField`], [`Error::Malformed`] for a declaring
    /// party that is not an ASCII token, or [`Error::InvalidTimestamp`].
    pub fn normalise(&self, rules: &Rules) -> Result<Purpose, Error> {
        rules.check(PURPOSE_ROLE, &self.id)?;
        rules.subject(&self.subject)?;
        let statement = require("purpose.intent", &self.intent)?;
        let declared_by = match &self.declared_by {
            Some(who) => {
                let who = require("purpose.declared_by", who)?;
                if !is_ascii_token(&who) || who.len() > 512 {
                    return Err(Error::Malformed {
                        field: "purpose.declared_by",
                        detail: format!("{who:?} is not an ASCII token of at most 512 bytes"),
                    });
                }
                Some(who)
            }
            None => None,
        };
        time::check("purpose.declared_at", &self.declared_at)?;
        Ok(Purpose {
            record: self.id.clone(),
            statement,
            declared_by,
            declared_at: self.declared_at.clone(),
        })
    }
}

/// Split the readiness dialect's comma-separated criteria into the projection's sorted list.
///
/// This is the one place the normalisation *narrows* the input rather than renaming it, so it is
/// spelled out. Order inside a comma-separated string is not information - nobody can tell a
/// meaningful order from an accidental one - so the members are sorted, which is what makes the view
/// independent of the order the dialect happened to write. An empty member and a repeated member are
/// refused rather than folded away: two identical criteria cannot both be evidence, and a caller
/// reading a shortened list would have no way to know something was dropped.
fn split_criteria(text: &str) -> Result<Vec<String>, Error> {
    let mut members = Vec::new();
    for part in text.split(',') {
        let member = part.trim();
        if member.is_empty() {
            return Err(Error::Malformed {
                field: "readiness.criteria",
                detail: "a comma-separated list with an empty member is not a list".to_owned(),
            });
        }
        members.push(member.to_owned());
    }
    members.sort();
    let before = members.len();
    members.dedup();
    if members.len() != before {
        return Err(Error::Malformed {
            field: "readiness.criteria",
            detail: "the list names the same criterion twice; two identical criteria cannot both \
                     be evidence"
                .to_owned(),
        });
    }
    Ok(members)
}
