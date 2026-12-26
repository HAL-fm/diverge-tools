//! The precedence: which source wins, declared once, as data.
//!
//! A [`Precedence`] is an ordered list of sources, strongest first. Rank `0` is the strongest, and
//! the list is the tie-break table: the merge never asks a claim where it arrived, only what rank
//! its source carries.
//!
//! Three properties make the merge deterministic, and all three live here:
//!
//! - **Declared.** There is no built-in order and no default. A caller who wants a source to be
//!   ranked says so, and the list they build is the order they get.
//! - **Total.** A claim from a source the list does not rank refuses the projection
//!   ([`Refusal::UnrankedSource`]) instead of being ranked last. A default rank would be a
//!   precedence nobody declared, applied silently to whatever arrived that day.
//! - **Distinct.** A source is ranked at most once ([`Refusal::InvalidPrecedence`]), so two sources
//!   cannot share a rank and no comparison between them can be a tie. The merge therefore never
//!   needs to consult insertion order, and the same claims in any arrival order produce the same
//!   output.
//!
//! The one tie precedence cannot break is a single source asserting two different values for one
//! attribute; that is refused by the merge itself, not ranked here.

use std::collections::BTreeSet;

use crate::Refusal;
use crate::segment::SourceId;

/// An ordered list of sources, strongest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Precedence {
    order: Vec<SourceId>,
}

impl Precedence {
    /// Read a precedence, strongest first.
    ///
    /// # Errors
    ///
    /// [`Refusal::InvalidPrecedence`] naming the problem: an empty list, or a source ranked twice.
    pub fn new(order: Vec<SourceId>) -> Result<Self, Refusal> {
        if order.is_empty() {
            return Err(Refusal::InvalidPrecedence {
                detail: "a precedence ranks no sources, so every claim would be unranked"
                    .to_owned(),
            });
        }
        let mut seen: BTreeSet<&SourceId> = BTreeSet::new();
        for source in &order {
            if !seen.insert(source) {
                return Err(Refusal::InvalidPrecedence {
                    detail: format!(
                        "source {source:?} is ranked twice, so two claims from it could compare \
                         unequal on rank alone"
                    ),
                });
            }
        }
        Ok(Self { order })
    }

    /// The rank a source carries, `0` being the strongest, or `None` when it is not ranked.
    #[must_use]
    pub fn rank_of(&self, source: &SourceId) -> Option<usize> {
        self.order.iter().position(|ranked| ranked == source)
    }

    /// The sources in rank order, strongest first.
    pub fn sources(&self) -> impl Iterator<Item = &SourceId> {
        self.order.iter()
    }

    /// How many sources are ranked.
    #[must_use]
    pub fn len(&self) -> usize {
        self.order.len()
    }

    /// Whether the precedence ranks nothing. Always false: [`Precedence::new`] refuses an empty
    /// list.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }
}
