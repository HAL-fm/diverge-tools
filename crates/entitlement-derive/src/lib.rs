//! `entitlement-derive` -- which lanes a participant record is entitled to, and the plan that turns
//! those entitlements into per-lane allowlists.
//!
//! A participant record is the source of truth for who may use which lane. For each active record
//! this crate answers the lanes that record is entitled to and the rule that decided it
//! ([`derive`]); given a registry of lanes with their current allowlists it answers one [`LanePlan`]
//! per registry lane, the participants it could not entitle ([`Gap`]) and everything about the input
//! it could not make sense of ([`Finding`]) ([`plan`]).
//!
//! ```text
//! let derivation = derive(&records, &policy, Coverage::Complete)?;
//! let plan = plan(&registry, &derivation, true)?;
//! for lane in plan.changes() {
//!     let _ = (lane.lane(), lane.before(), lane.after());
//! }
//! let next = plan.updated_registry()?;   // the caller writes it back, not this crate
//! ```
//!
//! # The four rules, in order
//!
//! [`lanes_for`] decides one record in four steps, and the first step that answers is the answer:
//!
//! | step | condition | lanes | basis |
//! |---|---|---|---|
//! | 1 | the record declares at least one explicit profile | exactly those profiles | `explicit inference.profiles` |
//! | 2 | a grant matches the declared grammar | see below | `grant <gateway>/<scope>` |
//! | 3 | the record holds the reviewer role | the reviewer lane | `role <role>` |
//! | 4 | nothing above answered | none; a gap if the record consumes inference | `no inference grant` |
//!
//! A grant's scope is either `*`, which admits every lane the vocabulary calls wildcard and never the
//! reviewer lane, or `model:<alias>`, which admits one lane under least privilege: the local lane when
//! the alias starts with the declared prefix, the primary lane when the alias is the declared
//! reviewer-pool alias, and otherwise the worker lanes plus the reviewer lane when the record holds
//! the role. An empty explicit list is not an explicit list, so step 2 runs.
//!
//! # What this crate will not do
//!
//! * **It does not mutate its input.** [`plan`] takes the registry and the derivation by reference
//!   and answers a value; a second call on the same arguments sees exactly what the first call saw.
//!   (The reference binds the caller's registry and writes each allowlist into it - `plan` lines
//!   145-178 - so a second call there reports no changes. That is the one behaviour this crate was
//!   built not to copy: a plan a caller can re-read is a plan a caller can review before applying.)
//! * **It does not invent a lane.** The reference inserts two lanes into the registry when they are
//!   absent, from templates that name a model, a host and a pool (`plan` lines 146-150). There is no
//!   such template here. A lane a participant needs and the registry lacks is a
//!   [`Finding::LaneNotInRegistry`], and a lane entry that carries no contract is refused outright
//!   rather than written into a dictionary the store does not hold.
//! * **It does not let arrival order decide authority.** Two records for one participant are a
//!   conflict: both are reported, and the merged entitlement is the intersection of what they grant,
//!   decided by the least of them under (lane count, basis, kind). The reference keeps the last
//!   record it read (`plan` line 166), so reordering the input changes who may use what.
//! * **It does not match a grant inside a larger string.** A grant must be exactly the declared head,
//!   one separator and one scope. The reference searches the grant text
//!   (`GRANT_RE.search`, lines 41 and 119), so a grant that denies a thing - or a word that merely
//!   ends in the head - grants everything.
//! * **It does not read anything.** No environment, no file, no socket, no clock, no process, no
//!   randomness, no unsafe. The record source, the registry store and the write back are the
//!   caller's; this crate takes parsed records and current allowlists as arguments.
//!
//! # A refused plan
//!
//! Every refusal carries a stable [`code`](Refusal::code): `empty_field`, `duplicate_lane`,
//! `lane_without_contract`, `unknown_lane`, `incomplete_records`. An `Err` means no plan was
//! produced, never a partial one. Findings are the other half of the same idea - a plan that is
//! still usable but was built over something the caller should see: `duplicate_participant`,
//! `unidentifiable_record`, `lane_not_in_registry`, `duplicate_allowlist_entry`.
//!
//! # Ordering
//!
//! Entitlements are ordered by participant, lanes, basis and kind; gaps by participant, kind and
//! basis; findings by variant and then fields; registry lanes by lane name. A plan is therefore a
//! function of the record set and the allowlists and not of the order either arrived in, and nothing
//! is ordered by a rendered string or by a delimiter inside a field.
//!
//! # Example
//!
//! ```rust
//! use entitlement_derive::{
//!     Coverage, GrantGrammar, LaneEntry, LaneVocabulary, Policy, Record, Registry, derive, plan,
//! };
//!
//! let vocabulary = LaneVocabulary::new(
//!     vec!["lane-a".to_owned(), "lane-b".to_owned()],
//!     vec!["lane-a".to_owned(), "lane-b".to_owned(), "lane-c".to_owned()],
//!     "lane-r".to_owned(),
//!     "lane-a".to_owned(),
//!     "lane-b".to_owned(),
//! )
//! .expect("a vocabulary whose local and primary lanes it holds");
//! let grammar = GrantGrammar::new("inference:urn:example:gateway", "gateway").expect("a grammar");
//! let policy = Policy::new(vocabulary, "example:role:reviewer", grammar).expect("a policy");
//!
//! let records = vec![
//!     Record::new("alice")
//!         .with_grants(["inference:urn:example:gateway:model:alias-x".to_owned()]),
//!     Record::new("dave").with_roles(["example:role:reviewer"]),
//! ];
//! let derivation = derive(&records, &policy, Coverage::Complete).expect("a derivation");
//! assert_eq!(derivation.entitlements().len(), 2);
//!
//! let registry = Registry::new([
//!     LaneEntry::new("lane-a", Vec::<&str>::new()).expect("a lane name"),
//!     LaneEntry::new("lane-b", Vec::<&str>::new()).expect("a lane name"),
//!     LaneEntry::new("lane-r", Vec::<&str>::new()).expect("a lane name"),
//! ])
//! .expect("a registry");
//!
//! // A plan is a value: reading it does not apply it.
//! let lands = plan(&registry, &derivation, false).expect("a plan");
//! let lane_a = lands
//!     .lanes()
//!     .iter()
//!     .find(|lane| lane.lane() == "lane-a")
//!     .expect("the registry holds lane-a");
//! assert_eq!(lane_a.after().to_vec(), ["alice".to_owned()]);
//! let lane_r = lands
//!     .lanes()
//!     .iter()
//!     .find(|lane| lane.lane() == "lane-r")
//!     .expect("the registry holds lane-r");
//! assert_eq!(lane_r.after().to_vec(), ["dave".to_owned()]);
//!
//! // Prune over a record set the caller declared incomplete is refused.
//! let incomplete = derive(&records, &policy, Coverage::Partial).expect("a derivation");
//! let refused = plan(&registry, &incomplete, true).expect_err("prune over an incomplete set");
//! assert_eq!(refused.code(), "incomplete_records");
//! ```

#![deny(missing_docs)]

use std::fmt;

pub mod derive;
pub mod finding;
pub mod grant;
pub mod plan;
pub mod policy;
pub mod record;
pub mod registry;

pub use derive::{Basis, Derivation, Entitlement, Gap, derive, lanes_for};
pub use finding::Finding;
pub use plan::{LanePlan, Plan, plan, plan_records};
pub use policy::{GrantGrammar, Identity, LaneVocabulary, Policy};
pub use record::{Coverage, DEFAULT_KIND, Record, consumes_inference};
pub use registry::{LaneContract, LaneEntry, Registry};

/// Why an operation was refused.
///
/// Every variant carries a stable [`code`](Self::code) and a readable message. A refusal is never a
/// partial answer: an `Err` means no policy, no derivation and no plan was produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// A required string was empty, or whitespace only.
    EmptyField {
        /// The field that was empty, as the caller spelled it: `lane`, `role`, `grant`, `profile`,
        /// `runtime_marker`, `head`, `gateway`, `status` or `kind`.
        field: String,
    },
    /// A list of lane names held the same name twice.
    DuplicateLane {
        /// The repeated lane name.
        lane: String,
    },
    /// A registry lane entry carried no contract.
    ///
    /// A lane entry is a name and a contract, and the contract is what holds the allowlist. Writing
    /// an allowlist into a contract the registry does not carry is how the reference reports an
    /// update that is never stored (`plan` lines 170-176: a fresh empty dict is bound, the allowlist
    /// is written into it, and the change is reported while the lane entry still has none). This
    /// crate will not fabricate the contract, so it refuses the entry and names the lane.
    LaneWithoutContract {
        /// The lane whose entry carried no contract.
        lane: String,
    },
    /// A lane name was not one the policy vocabulary holds.
    ///
    /// A profile is iterated and matched as a lane name, so a name the vocabulary does not hold
    /// would grant nothing while looking as though it granted something - and under prune it would
    /// empty every other allowlist on its way past. The reference accepts it (line 115) and leaves
    /// the operator to notice.
    UnknownLane {
        /// The lane name that is not in the vocabulary.
        lane: String,
    },
    /// A prune was asked for over a record set the caller declared incomplete.
    ///
    /// Prune replaces an allowlist, so a record that is missing from the set loses access as though
    /// it had been retired. The reference's loader skips an unreadable record (`load_crew` lines
    /// 93-98) and prints a warning, which under `--prune` revokes that participant's access. This
    /// crate will not turn an absence into a revocation, so it refuses the plan; a union over an
    /// incomplete set is still answered, because a union can only add.
    IncompleteRecords,
}

impl Refusal {
    /// A stable code for this refusal.
    ///
    /// A consumer routes on this string and a log line carries it. It does not change between
    /// releases of a minor version.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::EmptyField { .. } => "empty_field",
            Self::DuplicateLane { .. } => "duplicate_lane",
            Self::LaneWithoutContract { .. } => "lane_without_contract",
            Self::UnknownLane { .. } => "unknown_lane",
            Self::IncompleteRecords => "incomplete_records",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyField { field } => {
                write!(
                    f,
                    "the required field {field:?} is empty or whitespace only"
                )
            }
            Self::DuplicateLane { lane } => {
                write!(f, "the lane {lane:?} is named twice in one list")
            }
            Self::LaneWithoutContract { lane } => write!(
                f,
                "the lane {lane:?} has no contract, so it has nowhere to hold an allowlist"
            ),
            Self::UnknownLane { lane } => write!(
                f,
                "the lane {lane:?} is not one the policy vocabulary declares"
            ),
            Self::IncompleteRecords => f.write_str(
                "the record set is declared incomplete, so a prune would revoke access for a \
                 record that was never read",
            ),
        }
    }
}

impl std::error::Error for Refusal {}

/// Refuse an empty required string, naming the field.
pub(crate) fn require(field: &str, value: &str) -> Result<(), Refusal> {
    if value.trim().is_empty() {
        Err(Refusal::EmptyField {
            field: field.to_owned(),
        })
    } else {
        Ok(())
    }
}

/// Sort a list of names ascending and drop the repeats.
///
/// Every list this crate answers goes through here before it is compared or returned, so the order a
/// caller supplied cannot reach an answer, and a repeat in a stored allowlist cannot hide behind a
/// set comparison.
pub(crate) fn sort_unique(values: &mut Vec<String>) {
    values.sort();
    values.dedup();
}
