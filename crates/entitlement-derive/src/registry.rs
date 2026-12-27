//! The lane registry as this crate reads it: one entry per lane, each holding a contract that holds
//! an allowlist.
//!
//! The registry is the store's data, handed in already parsed. This crate never reads it and never
//! writes it; a plan is a value, and [`Plan::updated_registry`](crate::Plan::updated_registry) builds
//! the registry a caller could store rather than mutating the one it was given.
//!
//! A lane entry is a name and a contract. The contract is not optional in the sense the reference
//! treats it: there, a lane whose entry has no contract still gets a fresh empty dictionary, the new
//! allowlist is written into that dictionary, and the change is reported while the entry on disk is
//! unchanged (`plan` lines 170-176). The update is lost and the report says it landed. Here the entry
//! is refused when it is built ([`Refusal::LaneWithoutContract`]), so a plan can never report a write
//! the store would not hold.

use std::collections::BTreeSet;

use crate::{Refusal, require, sort_unique};

/// What a lane entry holds an allowlist in.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LaneContract {
    allowlist: Vec<String>,
}

impl LaneContract {
    /// A contract holding this allowlist, as stored and in stored order.
    ///
    /// The list is kept exactly as given, repeats included, because the plan compares it to the new
    /// one and reports the difference; the plan is where a repeat is normalised and reported.
    #[must_use]
    pub fn new<I, S>(allowlist: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            allowlist: allowlist.into_iter().map(Into::into).collect(),
        }
    }

    /// The stored allowlist, in stored order.
    #[must_use]
    pub fn allowlist(&self) -> &[String] {
        &self.allowlist
    }
}

/// One lane in the registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaneEntry {
    name: String,
    contract: Option<LaneContract>,
}

impl LaneEntry {
    /// A lane entry with a contract holding this allowlist.
    ///
    /// # Errors
    ///
    /// [`Refusal::EmptyField`] for an empty lane name.
    pub fn new<I, S>(name: impl Into<String>, allowlist: I) -> Result<Self, Refusal>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let name = name.into();
        require("lane", &name)?;
        Ok(Self {
            name,
            contract: Some(LaneContract::new(allowlist)),
        })
    }

    /// A lane entry that carries no contract, as a store with a half-written lane has.
    ///
    /// [`Registry::new`] refuses one, so this constructor exists to be refused: it is how a caller
    /// models what it read before asking for a plan.
    ///
    /// # Errors
    ///
    /// [`Refusal::EmptyField`] for an empty lane name.
    pub fn without_contract(name: impl Into<String>) -> Result<Self, Refusal> {
        let name = name.into();
        require("lane", &name)?;
        Ok(Self {
            name,
            contract: None,
        })
    }

    /// The lane's name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The lane's contract, when it has one.
    #[must_use]
    pub fn contract(&self) -> Option<&LaneContract> {
        self.contract.as_ref()
    }
}

/// A set of lanes, ascending by name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Registry {
    lanes: Vec<LaneEntry>,
}

impl Registry {
    /// Build a registry from lane entries.
    ///
    /// The entries are put in ascending name order, so a registry assembled in another order is the
    /// same registry and answers the same plan. A lane named twice is refused rather than resolved:
    /// two allowlists for one lane is an ambiguity, and picking one by position would make the plan a
    /// function of the order the store was read in.
    ///
    /// # Errors
    ///
    /// [`Refusal::EmptyField`] for an empty lane name, [`Refusal::DuplicateLane`] for a name that
    /// appears twice, and [`Refusal::LaneWithoutContract`] for an entry with no contract.
    pub fn new(lanes: impl IntoIterator<Item = LaneEntry>) -> Result<Self, Refusal> {
        let mut lanes: Vec<LaneEntry> = lanes.into_iter().collect();
        let mut names = BTreeSet::new();
        for entry in &lanes {
            require("lane", entry.name())?;
            if entry.contract().is_none() {
                return Err(Refusal::LaneWithoutContract {
                    lane: entry.name().to_owned(),
                });
            }
            if !names.insert(entry.name().to_owned()) {
                return Err(Refusal::DuplicateLane {
                    lane: entry.name().to_owned(),
                });
            }
        }
        lanes.sort_by(|left, right| left.name.cmp(&right.name));
        lanes.dedup_by(|left, right| left.name == right.name);
        Ok(Self { lanes })
    }

    /// The lanes, ascending by name.
    #[must_use]
    pub fn lanes(&self) -> &[LaneEntry] {
        &self.lanes
    }

    /// The lane with this name, when the registry carries it.
    #[must_use]
    pub fn lane(&self, name: &str) -> Option<&LaneEntry> {
        self.lanes.iter().find(|entry| entry.name == name)
    }

    /// How many lanes the registry carries.
    #[must_use]
    pub fn len(&self) -> usize {
        self.lanes.len()
    }

    /// Whether the registry carries no lane at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.lanes.is_empty()
    }

    /// The lane names, ascending.
    #[must_use]
    pub fn names(&self) -> Vec<&str> {
        self.lanes.iter().map(|entry| entry.name.as_str()).collect()
    }
}

/// The stored allowlist of a lane, in ascending order without repeats.
pub(crate) fn normalise(allowlist: &[String]) -> Vec<String> {
    let mut names = allowlist.to_vec();
    sort_unique(&mut names);
    names
}
