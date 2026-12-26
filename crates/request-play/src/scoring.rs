//! The declared scoring rule, and a bid made against it.

use crate::declaration::DeclarationError;
use crate::role::RoleId;

/// Which end of a scoring range wins.
///
/// The direction is declared by the rule rather than chosen by this crate: two deployments may score
/// cost and score coverage with the same numbers and opposite outcomes, and which one is intended is
/// data, not a default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Direction {
    /// A larger score wins.
    Higher,
    /// A smaller score wins.
    Lower,
}

impl Direction {
    /// The direction's name: `"higher"` or `"lower"`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Higher => "higher",
            Self::Lower => "lower",
        }
    }

    /// Read a declared direction.
    ///
    /// # Errors
    ///
    /// [`DeclarationError`] with code `invalid_direction` for text that names neither direction. A
    /// missing direction is not defaulted: which end wins is the one thing a scoring rule may not
    /// leave unsaid.
    pub fn parse(text: &str) -> Result<Self, DeclarationError> {
        match text {
            "higher" => Ok(Self::Higher),
            "lower" => Ok(Self::Lower),
            _ => Err(DeclarationError::new(
                "invalid_direction",
                "a direction is either \"higher\" or \"lower\"",
            )),
        }
    }
}

/// A scoring rule: a bounded range and the direction that wins inside it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScoringRule {
    floor: f64,
    ceiling: f64,
    direction: Direction,
}

impl ScoringRule {
    /// A rule scoring inside `floor..=ceiling`, where `direction` wins.
    ///
    /// # Errors
    ///
    /// [`DeclarationError`] with code `invalid_scoring_rule` when a bound is not a finite number
    /// (an unbounded or unreadable range is not a range) or when the floor is not strictly below the
    /// ceiling (an empty range admits no score, so the rule could never be satisfied).
    pub fn new(floor: f64, ceiling: f64, direction: Direction) -> Result<Self, DeclarationError> {
        if !floor.is_finite() || !ceiling.is_finite() {
            return Err(DeclarationError::new(
                "invalid_scoring_rule",
                "a scoring bound must be a finite number",
            ));
        }
        if floor >= ceiling {
            return Err(DeclarationError::new(
                "invalid_scoring_rule",
                "a scoring floor must be below its ceiling",
            ));
        }
        Ok(Self {
            floor,
            ceiling,
            direction,
        })
    }

    /// The lowest score the rule admits.
    #[must_use]
    pub const fn floor(&self) -> f64 {
        self.floor
    }

    /// The highest score the rule admits.
    #[must_use]
    pub const fn ceiling(&self) -> f64 {
        self.ceiling
    }

    /// The direction that wins.
    #[must_use]
    pub const fn direction(&self) -> Direction {
        self.direction
    }

    /// Whether `score` is a number this rule admits.
    ///
    /// The range is inclusive at both ends, and a score that is not a finite number is never inside
    /// it. This answers a question; it never projects a score onto the range.
    #[must_use]
    pub fn admits(&self, score: f64) -> bool {
        score.is_finite() && score >= self.floor && score <= self.ceiling
    }

    /// Whether `candidate` beats `current` under the declared direction.
    ///
    /// An equal score does not beat the incumbent, so a tie keeps the earlier bid and a ranking is
    /// stable against the order bids arrived in.
    #[must_use]
    pub fn beats(&self, candidate: f64, current: f64) -> bool {
        match self.direction {
            Direction::Higher => candidate > current,
            Direction::Lower => candidate < current,
        }
    }
}

/// A bid: who offers what, and what they cite.
///
/// A bid is not validated where it is built, because it is only meaningful against a rule, and the
/// rule lives on the request. [`Request::judge_bid`](crate::Request::judge_bid) is the one place a
/// bid becomes an accepted bid.
#[derive(Debug, Clone, PartialEq)]
pub struct Bid {
    /// The party making the bid.
    pub bidder: RoleId,
    /// The score offered.
    pub score: f64,
    /// What the bid cites in support of the score.
    pub evidence: Vec<crate::Evidence>,
}

impl Bid {
    /// A bid by `bidder` offering `score`, citing nothing yet.
    #[must_use]
    pub fn new(bidder: RoleId, score: f64) -> Self {
        Self {
            bidder,
            score,
            evidence: Vec::new(),
        }
    }

    /// The same bid, citing `evidence`.
    #[must_use]
    pub fn citing(mut self, evidence: Vec<crate::Evidence>) -> Self {
        self.evidence = evidence;
        self
    }
}
