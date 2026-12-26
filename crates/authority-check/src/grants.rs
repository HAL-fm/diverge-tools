//! Which grant a procedure requires, and what it means for a grant to cover it.
//!
//! The source hardcoded three procedure families into an `if` chain: a procedure whose text contained one
//! word required one grant keyword, a procedure carrying one namespace prefix required another, and
//! everything else required its own name. That chain is the estate's vocabulary written into a decision,
//! and the contract puts vocabulary in data. So the chain becomes a [`GrantRules`] table: an ordered list
//! of [`GrantRule`], each pairing a [`ProcedureMatch`] with the keyword it implies, and a fallback of the
//! procedure itself when no rule matches.
//!
//! # Coverage
//!
//! A grant covers a required keyword when, after trimming:
//!
//! - the grant is `*` -- the wildcard that covers every procedure a participant could be asked to run,
//! - the grant is the keyword, character for character, or
//! - the grant is `<scope>:*` and the keyword starts with `<scope>:` -- a wildcard over one scope, so
//!   `repos:*` covers `repos:write` and does not cover `reports:write`.
//!
//! Nothing else covers. In particular a narrow grant does not cover a wider requirement: `repos:write`
//! does not cover `repos`, because a grant for the ability to write in a scope is not a grant for the
//! scope. The source matched the required keyword as a substring of the grant, which let `repos` be
//! covered by a grant named `unrelated-repos-and-more`, and let `repo` be covered by `repos`. That is the
//! one place this port is deliberately narrower, and `a_substring_grant_no_longer_covers` pins both
//! answers so the divergence is a decision rather than a drift.

use std::fmt;

use crate::{Refusal, trimmed};

/// The grant that covers every procedure.
pub const WILDCARD: &str = "*";

/// How a grant rule recognises the procedures it applies to.
///
/// The three shapes are the source's three hardcoded families written as data: it tested a substring, a
/// namespace prefix, and nothing at all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProcedureMatch {
    /// Every procedure, including the empty one -- though the gate refuses an empty procedure long before
    /// a grant rule is consulted.
    Any,
    /// The procedure, character for character.
    Exact(String),
    /// The procedure starts with this text.
    Prefix(String),
    /// The procedure contains this text anywhere.
    ///
    /// The loosest shape, and the one the source used for its first family. It is kept because a
    /// procedure namespace is not always a prefix -- `procedure::run:materialize:kb` carries its family in
    /// the middle -- and a table that could not say so would push that string test back into code.
    Contains(String),
}

impl ProcedureMatch {
    /// Whether this match selects `procedure`.
    #[must_use]
    pub fn matches(&self, procedure: &str) -> bool {
        let procedure = trimmed(procedure);
        match self {
            Self::Any => true,
            Self::Exact(text) => procedure == text,
            Self::Prefix(prefix) => procedure.starts_with(prefix.as_str()),
            Self::Contains(text) => procedure.contains(text.as_str()),
        }
    }

    /// The text this match is written with.
    #[must_use]
    pub fn text(&self) -> &str {
        match self {
            Self::Any => WILDCARD,
            Self::Exact(text) | Self::Prefix(text) | Self::Contains(text) => text,
        }
    }
}

impl fmt::Display for ProcedureMatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Any => f.write_str(WILDCARD),
            Self::Exact(text) => write!(f, "={text}"),
            Self::Prefix(prefix) => write!(f, "{prefix}*"),
            Self::Contains(text) => write!(f, "*{text}*"),
        }
    }
}

/// One rule of a grant table: a keyword, and the procedures it applies to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrantRule {
    /// How the rule recognises its procedures.
    pub when: ProcedureMatch,
    /// The grant keyword a participant must hold for them.
    pub grant: String,
}

impl GrantRule {
    /// A rule pairing a match with the keyword it requires.
    #[must_use]
    pub fn new(when: ProcedureMatch, grant: impl Into<String>) -> Self {
        Self {
            when,
            grant: grant.into(),
        }
    }
}

/// The grant table a gate consults, supplied as data.
///
/// Rules are tried in declaration order and the first matching rule wins, which is why the table is a
/// list and not a map: `Contains` and `Any` overlap by nature, and the order is how a deployment states
/// which one it meant.
///
/// An empty table is legal and is the default: every procedure then requires a grant named after itself,
/// which is the source's fallback branch and the least surprising rule for a deployment that has no table
/// at all.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GrantRules {
    rules: Vec<GrantRule>,
}

impl GrantRules {
    /// A table from these rules, in the order they should be tried.
    ///
    /// A rule with an empty keyword is refused: a grant that requires nothing is a rule that would
    /// authorise every participant that holds any grant, and a table written with one is more likely to
    /// be a mistake than an intent.
    pub fn new<I>(rules: I) -> Result<Self, Refusal>
    where
        I: IntoIterator<Item = GrantRule>,
    {
        let rules: Vec<GrantRule> = rules.into_iter().collect();
        for (index, rule) in rules.iter().enumerate() {
            if trimmed(&rule.grant).is_empty() {
                return Err(Refusal::InvalidGrantRule {
                    index,
                    problem: "grant keyword is empty",
                });
            }
            if !matches!(rule.when, ProcedureMatch::Any) && trimmed(rule.when.text()).is_empty() {
                return Err(Refusal::InvalidGrantRule {
                    index,
                    problem: "procedure match text is empty",
                });
            }
        }
        Ok(Self { rules })
    }

    /// The rules, in the order they are tried.
    #[must_use]
    pub fn rules(&self) -> &[GrantRule] {
        &self.rules
    }

    /// Whether the table has no rules, so every procedure requires a grant named after itself.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    /// The grant keyword `procedure` requires.
    ///
    /// Falls back to the procedure itself. The fallback is the source's `else` branch and it is a
    /// statement about the caller: a procedure nobody wrote a rule for is not thereby ungated, it is
    /// gated by a grant that names it exactly.
    #[must_use]
    pub fn required<'a>(&'a self, procedure: &'a str) -> &'a str {
        self.rules
            .iter()
            .find(|rule| rule.when.matches(procedure))
            .map_or_else(|| trimmed(procedure), |rule| trimmed(&rule.grant))
    }
}

/// Whether `grant` covers the required keyword.
///
/// See the module docs for the three shapes that cover and the reason a substring does not.
#[must_use]
pub fn covers(grant: &str, required: &str) -> bool {
    let grant = trimmed(grant);
    let required = trimmed(required);
    if grant.is_empty() || required.is_empty() {
        return false;
    }
    if grant == WILDCARD || grant == required {
        return true;
    }
    if let Some(scope) = grant.strip_suffix(":*") {
        if scope.is_empty() {
            return false;
        }
        return required
            .strip_prefix(scope)
            .is_some_and(|rest| rest.starts_with(':'));
    }
    false
}

/// The grant that covers `required`, if the participant holds one.
///
/// Returned rather than the boolean so a verdict can name the grant it was authorised by: "authorised"
/// without saying by what is the answer an auditor cannot check.
#[must_use]
pub fn covering<'a, I>(grants: I, required: &str) -> Option<&'a str>
where
    I: IntoIterator<Item = &'a String>,
{
    grants
        .into_iter()
        .map(String::as_str)
        .find(|grant| covers(grant, required))
}
