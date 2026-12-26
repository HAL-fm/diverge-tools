//! Which actor a request comes from, resolved from attested signals by declared rules.
//!
//! Authority in this crate is about the producer -- the process that wants to run a procedure. The actor
//! is the different question a reviewer asks afterwards: on whose behalf. The answer is not configured
//! per caller and it is not inferred; it is a lookup over a [`ResolutionRules`] table, and the signals it
//! looks at arrive from an [`AttestationSource`]. That is the source's design, kept: the resolver never
//! reads an environment variable, it is handed the composite the attestation step assembled.
//!
//! # How a rule matches
//!
//! A rule consists of a procedure (optional, exact) and a set of [`Signal`]s, each a key with an
//! [`AttributeMatch`]. Every signal must hit -- the match is an AND, as in the source, where a rule that
//! declared a flow and a worker group needed both. A rule that declares nothing but its procedure matches
//! any attestation for that procedure; a rule that declares nothing at all matches every request, which is
//! what "no signals to check" means and is the shape a catch-all rule is written in.
//!
//! The supported match shapes are exact, exact-ignoring-case, contains-ignoring-case, basename and
//! prefix. The source compiled a glob for its flow path; a glob is a small language with its own edge
//! cases, and every flow path it was actually used with is one of these five. Expressing the pattern as a
//! declared shape keeps the match total -- there is no input a rule can fail to decide -- and inspectable,
//! which a compiled pattern is not.
//!
//! # Host capability
//!
//! A rule can require the host to attest a capability: nothing, any one leg, one specific leg, or every
//! named leg. This is where "the machine that is asking must have been attested by the machine" enters
//! the decision, and it is a requirement on the rule rather than a global switch, because the source put
//! it there.
//!
//! # Ambiguity
//!
//! The source resolved first-match-wins and did not look further, so two rules that both matched
//! silently resolved to whichever was written first. [`MatchMode::Unique`], the default, refuses that
//! case with [`crate::Refusal::AmbiguousActor`] unless every matching rule names the same actor -- two
//! rules agreeing is a redundant table, not a contradiction. [`MatchMode::FirstMatchWins`] restores the
//! source's behaviour for a deployment that relied on rule order, and says so in one word rather than in
//! a comment.

use std::collections::{BTreeMap, BTreeSet};

use crate::{Refusal, trimmed};

/// What the host attests about itself at the instant of the request.
///
/// `capabilities` are the legs the host proved -- a network identity, a hardware root, whatever this
/// deployment attests -- and `attributes` are named facts the resolver's rules can read, such as a flow
/// path or a permissioned-as principal. Neither is a credential: an attestation source is the thing that
/// decided these are true, and the gate does not re-derive them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Signals {
    capabilities: BTreeSet<String>,
    attributes: BTreeMap<String, String>,
}

impl Signals {
    /// Signals with nothing attested.
    ///
    /// Legal, and every rule requiring a capability or a signal will fail to match it. An empty set is
    /// how "the host attests nothing" is said, and it must be distinguishable from "the host could not
    /// be asked", which is [`crate::Refusal::AttestationUnavailable`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The same signals with this capability attested.
    #[must_use]
    pub fn with_capability(mut self, capability: impl Into<String>) -> Self {
        self.capabilities.insert(capability.into());
        self
    }

    /// The same signals with this attribute attested, replacing any earlier value for the key.
    #[must_use]
    pub fn with_attribute(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.attributes.insert(key.into(), value.into());
        self
    }

    /// Whether this capability was attested.
    #[must_use]
    pub fn has(&self, capability: &str) -> bool {
        self.capabilities.contains(capability)
    }

    /// The attributes, keyed by name.
    #[must_use]
    pub fn attributes(&self) -> &BTreeMap<String, String> {
        &self.attributes
    }

    /// An attribute's value, or the empty string when the host did not attest it.
    ///
    /// The empty string rather than `None` because a rule that names an attribute must not match when
    /// the attribute is absent, and every match shape treats the empty string as no match for a non-empty
    /// pattern. `None` here would only move that check into every match arm.
    #[must_use]
    pub fn attribute(&self, key: &str) -> &str {
        self.attributes.get(key).map_or("", String::as_str)
    }

    /// The attested capabilities, sorted, as a report lists them.
    #[must_use]
    pub fn attested(&self) -> Vec<String> {
        self.capabilities.iter().cloned().collect()
    }

    /// Whether nothing at all was attested.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.capabilities.is_empty() && self.attributes.is_empty()
    }
}

/// A source of attested signals.
///
/// This is the mechanical half of the decision: it answers "what does the host attest?" or reports that
/// it cannot answer. It is a trait so a deployment can wire in a trusted-platform module, a cloud
/// instance identity document, or a signed request header, and the tests can wire in a constant.
///
/// Returning `Err` is a refusal to decide, and the gate treats it as one: an attestation source that
/// cannot attest must not read as "attests nothing", because the empty set would then match a
/// catch-all rule and hand out an actor on the strength of an outage.
pub trait AttestationSource {
    /// What the host attests, or why it cannot say.
    fn attest(&self) -> Result<Signals, Refusal>;
}

/// An attestation source that returns what it was given.
///
/// Two constructors, because a test needs both halves of the seam: the signals it declares, and the
/// outage it simulates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InMemoryAttestation {
    attestation: Result<Signals, String>,
}

impl InMemoryAttestation {
    /// A source that attests these signals.
    #[must_use]
    pub fn new(signals: Signals) -> Self {
        Self {
            attestation: Ok(signals),
        }
    }

    /// A source that cannot attest, reporting `problem`.
    #[must_use]
    pub fn unavailable(problem: impl Into<String>) -> Self {
        Self {
            attestation: Err(problem.into()),
        }
    }
}

impl Default for InMemoryAttestation {
    fn default() -> Self {
        Self::new(Signals::new())
    }
}

impl AttestationSource for InMemoryAttestation {
    fn attest(&self) -> Result<Signals, Refusal> {
        self.attestation
            .clone()
            .map_err(|problem| Refusal::AttestationUnavailable { problem })
    }
}

/// How a rule compares an attested attribute against a declared pattern.
///
/// Every shape is total: no pattern and no attribute value makes a comparison that cannot be decided, and
/// an absent attribute is the empty string, which matches no non-empty pattern.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AttributeMatch {
    /// Character for character.
    Exact(String),
    /// Character for character, folding ASCII case on both sides.
    ExactIgnoreCase(String),
    /// The attested value contains the pattern, folding ASCII case on both sides.
    ///
    /// The source used this for its permissioned-as principal, which arrives as a decorated string such as
    /// `service-account:builder@example` and is matched by its middle.
    ContainsIgnoreCase(String),
    /// The last `/`-separated segment of the attested value equals the pattern.
    ///
    /// The source's fallback for flow paths, where a job path and its configured rule were written at
    /// different depths but named the same flow.
    Basename(String),
    /// The attested value starts with the pattern.
    Prefix(String),
}

impl AttributeMatch {
    /// Whether `value` satisfies this match.
    #[must_use]
    pub fn matches(&self, value: &str) -> bool {
        let value = trimmed(value);
        match self {
            Self::Exact(pattern) => value == pattern,
            Self::ExactIgnoreCase(pattern) => value.eq_ignore_ascii_case(pattern),
            Self::ContainsIgnoreCase(pattern) => value
                .to_ascii_lowercase()
                .contains(&pattern.to_ascii_lowercase()),
            Self::Basename(pattern) => value.rsplit('/').next().is_some_and(|last| last == pattern),
            Self::Prefix(prefix) => value.starts_with(prefix.as_str()),
        }
    }

    /// The pattern this match is written with.
    #[must_use]
    pub fn pattern(&self) -> &str {
        match self {
            Self::Exact(text)
            | Self::ExactIgnoreCase(text)
            | Self::ContainsIgnoreCase(text)
            | Self::Basename(text)
            | Self::Prefix(text) => text,
        }
    }
}

/// One attested attribute a rule requires, and the pattern it must satisfy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signal {
    /// The attribute name in the attestation.
    pub key: String,
    /// The pattern the attribute must satisfy.
    pub matcher: AttributeMatch,
}

impl Signal {
    /// A signal requiring `key` to satisfy `matcher`.
    #[must_use]
    pub fn new(key: impl Into<String>, matcher: AttributeMatch) -> Self {
        Self {
            key: key.into(),
            matcher,
        }
    }
}

/// What a rule requires the host to attest.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum CapabilityRequirement {
    /// Nothing: the rule does not care what the host attests.
    #[default]
    None,
    /// At least one leg, whichever it is.
    Any,
    /// One named leg.
    One(String),
    /// Every named leg.
    ///
    /// The source had a keyword for exactly two legs, hardcoded. `All` with two entries is that keyword
    /// with the legs still in the table where a deployment can read them.
    All(Vec<String>),
}

impl CapabilityRequirement {
    /// Whether the attested capabilities satisfy this requirement.
    #[must_use]
    pub fn satisfied(&self, attested: &Signals) -> bool {
        match self {
            Self::None => true,
            Self::Any => !attested.capabilities.is_empty(),
            Self::One(leg) => attested.has(leg),
            Self::All(legs) => !legs.is_empty() && legs.iter().all(|leg| attested.has(leg)),
        }
    }
}

/// What a rule requires before it applies.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Conditions {
    /// The procedure the rule applies to; `None` applies to every procedure.
    pub procedure: Option<String>,
    /// Attributes that must all hit; empty requires no attribute.
    pub signals: Vec<Signal>,
    /// The host capability the rule requires.
    pub capability: CapabilityRequirement,
}

impl Conditions {
    /// Conditions that require nothing, so the rule matches every request.
    ///
    /// This is the source's rule with an empty `when` block, kept as written: it is how a catch-all is
    /// expressed, and it is why a table puts its catch-all last.
    #[must_use]
    pub fn any() -> Self {
        Self::default()
    }

    /// Conditions for one procedure, requiring nothing else.
    #[must_use]
    pub fn for_procedure(procedure: impl Into<String>) -> Self {
        Self {
            procedure: Some(procedure.into()),
            ..Self::default()
        }
    }

    /// The same conditions requiring one more attested attribute.
    #[must_use]
    pub fn with_signal(mut self, key: impl Into<String>, matcher: AttributeMatch) -> Self {
        self.signals.push(Signal::new(key, matcher));
        self
    }

    /// The same conditions requiring this host capability.
    #[must_use]
    pub fn requiring(mut self, capability: CapabilityRequirement) -> Self {
        self.capability = capability;
        self
    }

    /// Whether these conditions hold for `procedure` and `signals`.
    #[must_use]
    pub fn holds(&self, procedure: &str, signals: &Signals) -> bool {
        let procedure_matches = self
            .procedure
            .as_deref()
            .is_none_or(|wanted| trimmed(wanted) == trimmed(procedure));
        procedure_matches
            && self
                .signals
                .iter()
                .all(|signal| signal.matcher.matches(signals.attribute(&signal.key)))
            && self.capability.satisfied(signals)
    }
}

/// One row of a resolution table: a name, an actor, and the conditions that select it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    /// The rule's name, which a verdict cites. Two rules may not share one.
    pub name: String,
    /// The actor this rule resolves. Never empty, and never a refusal marker: a rule that means "no
    /// actor" is written by leaving it out of the table, so a table cannot grant an unnamed actor by
    /// accident.
    pub actor: String,
    /// What the rule requires.
    pub when: Conditions,
}

impl Rule {
    /// A rule with no conditions, so it matches whatever is asked of it.
    #[must_use]
    pub fn new(name: impl Into<String>, actor: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            actor: actor.into(),
            when: Conditions::any(),
        }
    }

    /// The same rule with these conditions, replacing whatever it had.
    #[must_use]
    pub fn when(mut self, conditions: Conditions) -> Self {
        self.when = conditions;
        self
    }
}

/// How a table treats more than one matching rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MatchMode {
    /// Refuse when the matching rules name different actors.
    ///
    /// The default, because a table with overlapping rules is a table whose author did not know which one
    /// would win, and an authority decision is a bad place to discover that.
    #[default]
    Unique,
    /// Take the first matching rule and ignore the rest.
    ///
    /// The source's behaviour, available for a deployment that ordered its table deliberately.
    FirstMatchWins,
}

/// The actor a request resolved to, and the evidence that carried it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActorResolution {
    /// The actor.
    pub actor: String,
    /// The name of the rule that resolved it.
    pub rule: String,
    /// The capabilities the host attested, sorted.
    pub attested: Vec<String>,
}

/// The ordered table that maps attested signals to an actor.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResolutionRules {
    rules: Vec<Rule>,
    mode: MatchMode,
}

impl ResolutionRules {
    /// A table that refuses ambiguity.
    pub fn unique<I>(rules: I) -> Result<Self, Refusal>
    where
        I: IntoIterator<Item = Rule>,
    {
        Self::build(rules, MatchMode::Unique)
    }

    /// A table that takes the first matching rule.
    pub fn first_match_wins<I>(rules: I) -> Result<Self, Refusal>
    where
        I: IntoIterator<Item = Rule>,
    {
        Self::build(rules, MatchMode::FirstMatchWins)
    }

    /// A table from these rules, in this mode.
    ///
    /// The table is validated once, here, rather than on every request: a rule with no name, a rule with
    /// no actor, a duplicated name, a signal with no key, a pattern that is empty, or an `All`
    /// requirement that names no legs is refused with [`Refusal::InvalidRule`]. A table that is built is
    /// a table that can be used, which is the only reason a build step is worth having.
    pub fn build<I>(rules: I, mode: MatchMode) -> Result<Self, Refusal>
    where
        I: IntoIterator<Item = Rule>,
    {
        let rules: Vec<Rule> = rules.into_iter().collect();
        let mut names: BTreeSet<&str> = BTreeSet::new();
        for (index, rule) in rules.iter().enumerate() {
            if trimmed(&rule.name).is_empty() {
                return Err(Refusal::InvalidRule {
                    index,
                    problem: "rule name is empty",
                });
            }
            if trimmed(&rule.actor).is_empty() {
                return Err(Refusal::InvalidRule {
                    index,
                    problem: "rule actor is empty",
                });
            }
            if !names.insert(trimmed(&rule.name)) {
                return Err(Refusal::InvalidRule {
                    index,
                    problem: "rule name is duplicated",
                });
            }
            for signal in &rule.when.signals {
                if trimmed(&signal.key).is_empty() {
                    return Err(Refusal::InvalidRule {
                        index,
                        problem: "signal key is empty",
                    });
                }
                if trimmed(signal.matcher.pattern()).is_empty() {
                    return Err(Refusal::InvalidRule {
                        index,
                        problem: "signal pattern is empty",
                    });
                }
            }
            if let CapabilityRequirement::All(legs) = &rule.when.capability
                && (legs.is_empty() || legs.iter().any(|leg| trimmed(leg).is_empty()))
            {
                return Err(Refusal::InvalidRule {
                    index,
                    problem: "capability requirement names no leg",
                });
            }
            if let Some(procedure) = &rule.when.procedure
                && trimmed(procedure).is_empty()
            {
                return Err(Refusal::InvalidRule {
                    index,
                    problem: "procedure is empty",
                });
            }
        }
        Ok(Self { rules, mode })
    }

    /// The rules, in the order they are tried.
    #[must_use]
    pub fn rules(&self) -> &[Rule] {
        &self.rules
    }

    /// How this table treats more than one match.
    #[must_use]
    pub const fn mode(&self) -> MatchMode {
        self.mode
    }

    /// The rules whose conditions hold for this request, in declaration order.
    ///
    /// Public because "which rules would have matched" is the question an operator asks when a table
    /// refuses a request, and answering it from outside is the difference between a refusal an operator
    /// can fix and one they can only report.
    #[must_use]
    pub fn matching(&self, procedure: &str, signals: &Signals) -> Vec<&Rule> {
        self.rules
            .iter()
            .filter(|rule| rule.when.holds(procedure, signals))
            .collect()
    }

    /// Resolve the actor for this request.
    ///
    /// No matching rule is [`Refusal::ActorUnresolved`] -- the source returned `None` and failed closed at
    /// the caller; here the failure is the return value. More than one matching rule naming different
    /// actors is [`Refusal::AmbiguousActor`] in [`MatchMode::Unique`], and the first rule's actor in
    /// [`MatchMode::FirstMatchWins`].
    pub fn resolve(&self, procedure: &str, signals: &Signals) -> Result<ActorResolution, Refusal> {
        let matching = self.matching(procedure, signals);
        let first = matching.first().ok_or_else(|| Refusal::ActorUnresolved {
            procedure: trimmed(procedure).to_owned(),
        })?;
        match self.mode {
            MatchMode::FirstMatchWins => Ok(self.resolution(first, signals)),
            MatchMode::Unique => {
                let mut actors = BTreeSet::new();
                for rule in &matching {
                    actors.insert(trimmed(&rule.actor));
                }
                if actors.len() > 1 {
                    return Err(Refusal::AmbiguousActor {
                        procedure: trimmed(procedure).to_owned(),
                        rules: matching.iter().map(|rule| rule.name.clone()).collect(),
                    });
                }
                Ok(self.resolution(first, signals))
            }
        }
    }

    fn resolution(&self, rule: &Rule, signals: &Signals) -> ActorResolution {
        ActorResolution {
            actor: trimmed(&rule.actor).to_owned(),
            rule: rule.name.clone(),
            attested: signals.attested(),
        }
    }
}
