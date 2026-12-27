//! The naming profile: the vocabulary a caller supplies, validated when it loads.
//!
//! A profile is data. It declares which prefixes are registered, which dialects each prefix admits,
//! which roles exist, which prefixes are prohibited and what a cross-reference field may point at.
//! Nothing here is a constant except the generic default, and every declaration is checked at
//! [`build`](ProfileBuilder::build) time rather than at first use, because a profile that loaded is
//! one a caller can trust for the lifetime of the process.
//!
//! The profile's *declared order is not an input to any output*: prefixes, roles, dialects,
//! prohibitions and rules are all sorted while the profile is built, and a refusal names the
//! alphabetically first offending pair. Two callers who declare the same vocabulary in a different
//! order hold the same profile, and a profile refused in one order is refused with the same message
//! in the other. `tests/determinism.rs` proves that by building every permutation.

use std::fmt;

use crate::classify::{Classified, Declaration, Refusal};
use crate::grammar::{self, Grammar, Kind};
use crate::identifier::{Dialect, Id, Identifier, Prefix, Role};
use crate::reference::CrossReferenceRule;

/// The root the generic default profile mints under: `diverge:<role>:<id>`.
///
/// The estate name sits at the first index, which is the position an operator's own name occupies.
/// It is a root and not an alias: a profile rooted at `acme:` refuses `diverge:store:a1`.
pub const DEFAULT_ROOT: &str = "diverge";

/// The roles the generic default profile declares.
///
/// Generic on purpose: `store`, `reader` and `gate` are shapes of thing, not names of anybody's
/// system. An operator that needs other roles builds a profile and declares them.
pub const DEFAULT_ROLES: &[&str] = &["store", "reader", "gate"];

/// Why a profile was refused at load.
///
/// Every variant carries a stable [`code`](ProfileRefusal::code). A profile that cannot be used is
/// refused here, once, with a message naming the declaration at fault, rather than producing a
/// classifier whose answers depend on which malformed entry it met first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfileRefusal {
    /// The profile declares no registered prefix, so it could accept nothing.
    NoPrefixes,
    /// The profile declares no role, so every identifier would be refused as an unknown role.
    NoRoles,
    /// The grammar's separator or bounds cannot describe a segment.
    InvalidGrammar {
        /// What is wrong with it.
        detail: &'static str,
    },
    /// The estate name handed to [`Profile::default_profile_for_estate`] is not a name.
    InvalidEstate {
        /// The name as given.
        estate: String,
    },
    /// A prefix, registered or prohibited, is empty.
    EmptyPrefix {
        /// Whether the entry was registered or prohibited.
        kind: &'static str,
    },
    /// A prefix does not end with the grammar's separator, so its boundary is ambiguous.
    PrefixWithoutSeparator {
        /// Whether the entry was registered or prohibited.
        kind: &'static str,
        /// The prefix as given.
        prefix: String,
    },
    /// The same prefix, registered or prohibited, is declared twice.
    DuplicatePrefix {
        /// Whether the entry was registered or prohibited.
        kind: &'static str,
        /// The prefix as given.
        prefix: String,
    },
    /// Two prefixes overlap, so one token would have two parses or one entry would be unreachable.
    AmbiguousPrefix {
        /// The lexicographically first of the pair.
        first: String,
        /// The other one.
        second: String,
        /// Which overlap it is.
        detail: &'static str,
    },
    /// A declared role does not match the role grammar.
    InvalidRoleName {
        /// The role as given.
        role: String,
        /// What is wrong with it.
        detail: String,
    },
    /// The same role is declared twice.
    DuplicateRole {
        /// The role as given.
        role: String,
    },
    /// A prefix declares a dialect with no name.
    EmptyDialect {
        /// The prefix that declares it.
        prefix: String,
    },
    /// A declared dialect does not match the dialect grammar.
    InvalidDialectName {
        /// The prefix that declares it.
        prefix: String,
        /// The dialect as given.
        dialect: String,
        /// What is wrong with it.
        detail: String,
    },
    /// The same dialect is declared twice under one prefix.
    DuplicateDialect {
        /// The prefix that declares it.
        prefix: String,
        /// The dialect as given.
        dialect: String,
    },
    /// A prohibited prefix carries no reason, so a refusal could not say why.
    EmptyReason {
        /// The prefix as given.
        prefix: String,
    },
    /// A cross-reference rule names no field.
    EmptyField {
        /// The rule's position in the declaration, counting from one.
        ordinal: usize,
    },
    /// A cross-reference rule permits no role, so every value it sees would be a wrong role.
    EmptyRuleRoles {
        /// The field the rule is about.
        field: String,
    },
    /// A cross-reference rule permits a role the profile does not declare.
    UnknownRuleRole {
        /// The field the rule is about.
        field: String,
        /// The role the rule permits.
        role: String,
    },
    /// Two cross-reference rules name the same field.
    DuplicateRule {
        /// The field they are about.
        field: String,
    },
}

impl ProfileRefusal {
    /// A stable code for this refusal.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::NoPrefixes => "no_prefixes",
            Self::NoRoles => "no_roles",
            Self::InvalidGrammar { .. } => "invalid_grammar",
            Self::InvalidEstate { .. } => "invalid_estate",
            Self::EmptyPrefix { .. } => "empty_prefix",
            Self::PrefixWithoutSeparator { .. } => "prefix_without_separator",
            Self::DuplicatePrefix { .. } => "duplicate_prefix",
            Self::AmbiguousPrefix { .. } => "ambiguous_prefix",
            Self::InvalidRoleName { .. } => "invalid_role_name",
            Self::DuplicateRole { .. } => "duplicate_role",
            Self::EmptyDialect { .. } => "empty_dialect",
            Self::InvalidDialectName { .. } => "invalid_dialect_name",
            Self::DuplicateDialect { .. } => "duplicate_dialect",
            Self::EmptyReason { .. } => "empty_reason",
            Self::EmptyField { .. } => "empty_field",
            Self::EmptyRuleRoles { .. } => "empty_rule_roles",
            Self::UnknownRuleRole { .. } => "unknown_rule_role",
            Self::DuplicateRule { .. } => "duplicate_rule",
        }
    }
}

impl fmt::Display for ProfileRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoPrefixes => f.write_str("a profile must register at least one prefix"),
            Self::NoRoles => f.write_str("a profile must declare at least one role"),
            Self::InvalidGrammar { detail } => write!(f, "invalid grammar: {detail}"),
            Self::InvalidEstate { estate } => write!(
                f,
                "the estate name {estate:?} must match [a-z0-9][a-z0-9-]{{0,30}} and may not end \
                 with a hyphen"
            ),
            Self::EmptyPrefix { kind } => write!(f, "an empty {kind} prefix admits no token"),
            Self::PrefixWithoutSeparator { kind, prefix } => write!(
                f,
                "the {kind} prefix {prefix:?} does not end with the grammar's separator, so where \
                 it ends is ambiguous"
            ),
            Self::DuplicatePrefix { kind, prefix } => {
                write!(f, "the {kind} prefix {prefix:?} is declared twice")
            }
            Self::AmbiguousPrefix {
                first,
                second,
                detail,
            } => write!(
                f,
                "the prefixes {first:?} and {second:?} are ambiguous: {detail}"
            ),
            Self::InvalidRoleName { role, detail } => {
                write!(f, "the role {role:?} is not a role segment, {detail}")
            }
            Self::DuplicateRole { role } => write!(f, "the role {role:?} is declared twice"),
            Self::EmptyDialect { prefix } => {
                write!(f, "prefix {prefix:?} declares an empty dialect")
            }
            Self::InvalidDialectName {
                prefix,
                dialect,
                detail,
            } => write!(
                f,
                "prefix {prefix:?} declares the dialect {dialect:?}, which is not a name segment, \
                 {detail}"
            ),
            Self::DuplicateDialect { prefix, dialect } => write!(
                f,
                "prefix {prefix:?} declares the dialect {dialect:?} twice"
            ),
            Self::EmptyReason { prefix } => write!(
                f,
                "the prohibited prefix {prefix:?} carries no reason, so a refusal could not say why"
            ),
            Self::EmptyField { ordinal } => {
                write!(f, "cross-reference rule {ordinal} names no field")
            }
            Self::EmptyRuleRoles { field } => write!(
                f,
                "the cross-reference rule for {field:?} permits no role, so every value it sees \
                 would be a wrong role"
            ),
            Self::UnknownRuleRole { field, role } => write!(
                f,
                "the cross-reference rule for {field:?} permits the role {role:?}, which this \
                 profile does not declare"
            ),
            Self::DuplicateRule { field } => write!(
                f,
                "two cross-reference rules name the field {field:?}; one field has one rule"
            ),
        }
    }
}

impl std::error::Error for ProfileRefusal {}

/// A registered prefix, as the caller declares it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrefixDecl {
    text: String,
    dialects: Vec<String>,
}

impl PrefixDecl {
    /// Declare a registered prefix. It must end with the grammar's separator.
    #[must_use]
    pub fn new(text: &str) -> Self {
        Self {
            text: text.to_owned(),
            dialects: Vec::new(),
        }
    }

    /// Add one dialect to this prefix's vocabulary.
    ///
    /// A prefix that declares a vocabulary makes the segment after it a dialect; a prefix that
    /// declares none makes that segment the role.
    #[must_use]
    pub fn dialect(mut self, name: &str) -> Self {
        self.dialects.push(name.to_owned());
        self
    }

    /// Add several dialects at once.
    #[must_use]
    pub fn dialects(mut self, names: &[&str]) -> Self {
        self.dialects
            .extend(names.iter().map(|name| (*name).to_owned()));
        self
    }

    /// The prefix as declared.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }
}

/// A prohibited prefix, as the caller declares it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProhibitedDecl {
    text: String,
    reason: String,
    replacement: Option<String>,
}

impl ProhibitedDecl {
    /// Prohibit a prefix, with the reason a refusal will quote.
    #[must_use]
    pub fn new(text: &str, reason: &str) -> Self {
        Self {
            text: text.to_owned(),
            reason: reason.to_owned(),
            replacement: None,
        }
    }

    /// Say what the caller should use instead.
    #[must_use]
    pub fn replacing(mut self, text: &str) -> Self {
        self.replacement = Some(text.to_owned());
        self
    }

    /// The prefix as declared.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }
}

/// A prefix the profile registers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PrefixEntry {
    pub(crate) prefix: Prefix,
    pub(crate) dialects: Vec<String>,
}

impl PrefixEntry {
    /// Whether this prefix declares a dialect vocabulary, and so a dialect segment.
    pub(crate) fn has_dialects(&self) -> bool {
        !self.dialects.is_empty()
    }
}

/// A prefix the profile prohibits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prohibited {
    prefix: Prefix,
    reason: String,
    replacement: Option<String>,
}

impl Prohibited {
    /// The prohibited prefix.
    #[must_use]
    pub fn prefix(&self) -> &Prefix {
        &self.prefix
    }

    /// Why it is prohibited.
    #[must_use]
    pub fn reason(&self) -> &str {
        &self.reason
    }

    /// What to use instead, when the profile says.
    #[must_use]
    pub fn replacement(&self) -> Option<&str> {
        self.replacement.as_deref()
    }
}

/// Builds a [`Profile`], and refuses one that could not be trusted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileBuilder {
    grammar: Grammar,
    prefixes: Vec<PrefixDecl>,
    roles: Vec<String>,
    prohibited: Vec<ProhibitedDecl>,
    rules: Vec<CrossReferenceRule>,
}

impl ProfileBuilder {
    /// An empty builder using the default grammar.
    #[must_use]
    pub fn new() -> Self {
        Self {
            grammar: Grammar::colon(),
            prefixes: Vec::new(),
            roles: Vec::new(),
            prohibited: Vec::new(),
            rules: Vec::new(),
        }
    }

    /// Use another grammar.
    #[must_use]
    pub fn grammar(mut self, grammar: Grammar) -> Self {
        self.grammar = grammar;
        self
    }

    /// Register a prefix.
    #[must_use]
    pub fn prefix(mut self, declaration: PrefixDecl) -> Self {
        self.prefixes.push(declaration);
        self
    }

    /// Declare a role.
    #[must_use]
    pub fn role(mut self, name: &str) -> Self {
        self.roles.push(name.to_owned());
        self
    }

    /// Prohibit a prefix.
    #[must_use]
    pub fn prohibit(mut self, declaration: ProhibitedDecl) -> Self {
        self.prohibited.push(declaration);
        self
    }

    /// Declare a cross-reference rule.
    #[must_use]
    pub fn rule(mut self, rule: CrossReferenceRule) -> Self {
        self.rules.push(rule);
        self
    }

    /// Validate every declaration, sort the profile, and hand it back.
    ///
    /// # Errors
    ///
    /// The first declaration at fault in this order: the grammar, then the absence of prefixes or
    /// roles, then registered prefixes, roles, dialects, prefix ambiguity, prohibitions, and finally
    /// cross-reference rules. Within each group the alphabetically first entry at fault is the one
    /// reported, so the refusal does not depend on declaration order. See [`ProfileRefusal`] for the
    /// code each fault carries.
    pub fn build(self) -> Result<Profile, ProfileRefusal> {
        let separator = self.grammar.separator();
        if let Some(detail) = self.grammar.fault() {
            return Err(ProfileRefusal::InvalidGrammar { detail });
        }
        if self.prefixes.is_empty() {
            return Err(ProfileRefusal::NoPrefixes);
        }
        if self.roles.is_empty() {
            return Err(ProfileRefusal::NoRoles);
        }

        let mut prefix_texts: Vec<String> = self
            .prefixes
            .iter()
            .map(|declaration| declaration.text.clone())
            .collect();
        prefix_texts.sort();
        for text in &prefix_texts {
            check_prefix_text("registered", text, separator)?;
        }
        for pair in prefix_texts.windows(2) {
            if let [first, second] = pair
                && first == second
            {
                return Err(ProfileRefusal::DuplicatePrefix {
                    kind: "registered",
                    prefix: first.clone(),
                });
            }
        }

        let mut roles = self.roles;
        roles.sort();
        for role in &roles {
            if let Some(detail) = self.grammar.segment_fault(role, Kind::Role) {
                return Err(ProfileRefusal::InvalidRoleName {
                    role: role.clone(),
                    detail,
                });
            }
        }
        for pair in roles.windows(2) {
            if let [first, second] = pair
                && first == second
            {
                return Err(ProfileRefusal::DuplicateRole {
                    role: first.clone(),
                });
            }
        }

        // Validated in prefix-text order rather than declaration order: two prefixes at fault must
        // answer the same way whichever was written first, which is what `build` promises.
        let mut declared_prefixes = self.prefixes;
        declared_prefixes.sort_by(|left, right| left.text.as_str().cmp(right.text.as_str()));
        let mut prefixes: Vec<PrefixEntry> = Vec::with_capacity(declared_prefixes.len());
        for declaration in declared_prefixes {
            let mut dialects = declaration.dialects;
            dialects.sort();
            for dialect in &dialects {
                if dialect.is_empty() {
                    return Err(ProfileRefusal::EmptyDialect {
                        prefix: declaration.text.clone(),
                    });
                }
                if let Some(detail) = self.grammar.segment_fault(dialect, Kind::Dialect) {
                    return Err(ProfileRefusal::InvalidDialectName {
                        prefix: declaration.text.clone(),
                        dialect: dialect.clone(),
                        detail,
                    });
                }
            }
            for pair in dialects.windows(2) {
                if let [first, second] = pair
                    && first == second
                {
                    return Err(ProfileRefusal::DuplicateDialect {
                        prefix: declaration.text.clone(),
                        dialect: first.clone(),
                    });
                }
            }
            prefixes.push(PrefixEntry {
                prefix: Prefix::from_text(declaration.text, separator),
                dialects,
            });
        }
        // Longest first, so a nested prefix is matched before its parent. Ties cannot occur: a
        // duplicate text was refused above.
        prefixes.sort_by(|a, b| {
            b.prefix
                .as_str()
                .len()
                .cmp(&a.prefix.as_str().len())
                .then_with(|| a.prefix.as_str().cmp(b.prefix.as_str()))
        });
        check_ambiguity(&prefixes, separator)?;

        // Checked in prefix-text order for the same reason as the dialects above: the first entry at
        // fault must be the alphabetically first one, not the one the caller happened to write first.
        let mut declared_prohibited = self.prohibited;
        declared_prohibited.sort_by(|left, right| left.text.as_str().cmp(right.text.as_str()));
        let mut prohibited: Vec<Prohibited> = Vec::with_capacity(declared_prohibited.len());
        let mut prohibited_texts: Vec<String> = Vec::with_capacity(declared_prohibited.len());
        for declaration in declared_prohibited {
            check_prefix_text("prohibited", &declaration.text, separator)?;
            if declaration.reason.trim().is_empty() {
                return Err(ProfileRefusal::EmptyReason {
                    prefix: declaration.text.clone(),
                });
            }
            prohibited_texts.push(declaration.text.clone());
            prohibited.push(Prohibited {
                prefix: Prefix::from_text(declaration.text, separator),
                reason: declaration.reason,
                replacement: declaration.replacement,
            });
        }
        prohibited_texts.sort();
        for pair in prohibited_texts.windows(2) {
            if let [first, second] = pair
                && first == second
            {
                return Err(ProfileRefusal::DuplicatePrefix {
                    kind: "prohibited",
                    prefix: first.clone(),
                });
            }
        }
        prohibited.sort_by(|a, b| a.prefix.as_str().cmp(b.prefix.as_str()));

        // A prohibition that a registered prefix could shadow, or that shadows one, is an escape
        // hatch: whichever text is shorter would decide every token under it.
        for bad in &prohibited {
            for entry in &prefixes {
                let registered = entry.prefix.as_str();
                let forbidden = bad.prefix.as_str();
                if registered.starts_with(forbidden) || forbidden.starts_with(registered) {
                    let (first, second) = ordered(registered, forbidden);
                    return Err(ProfileRefusal::AmbiguousPrefix {
                        first,
                        second,
                        detail: "one of them is registered and the other is prohibited, so a token \
                                 under the shorter text has two owners",
                    });
                }
            }
        }

        let mut rules = self.rules;
        rules.sort_by(|a, b| a.field().cmp(b.field()));
        for (index, rule) in rules.iter().enumerate() {
            if rule.field().is_empty() {
                return Err(ProfileRefusal::EmptyField { ordinal: index + 1 });
            }
            if rule.roles().is_empty() {
                return Err(ProfileRefusal::EmptyRuleRoles {
                    field: rule.field().to_owned(),
                });
            }
            let mut permitted: Vec<&String> = rule.roles().iter().collect();
            permitted.sort();
            for role in permitted {
                if !roles
                    .binary_search_by(|declared| declared.as_str().cmp(role.as_str()))
                    .is_ok()
                {
                    return Err(ProfileRefusal::UnknownRuleRole {
                        field: rule.field().to_owned(),
                        role: role.clone(),
                    });
                }
            }
        }
        for pair in rules.windows(2) {
            if let [first, second] = pair
                && first.field() == second.field()
            {
                return Err(ProfileRefusal::DuplicateRule {
                    field: first.field().to_owned(),
                });
            }
        }
        // The permitted roles are sorted so that two callers who list them in another order hold
        // the same rule, and so `roles()` can promise sorted output.
        for rule in &mut rules {
            rule.sort_roles();
        }

        Ok(Profile {
            grammar: self.grammar,
            prefixes,
            roles,
            prohibited,
            rules,
        })
    }
}

impl Default for ProfileBuilder {
    fn default() -> Self {
        Self::new()
    }
}

/// Refuse a prefix that is empty or does not end at a segment boundary.
fn check_prefix_text(
    kind: &'static str,
    text: &str,
    separator: char,
) -> Result<(), ProfileRefusal> {
    if text.is_empty() {
        return Err(ProfileRefusal::EmptyPrefix { kind });
    }
    if !text.ends_with(separator) {
        return Err(ProfileRefusal::PrefixWithoutSeparator {
            kind,
            prefix: text.to_owned(),
        });
    }
    Ok(())
}

/// The pair in alphabetical order, so a refusal does not depend on which one was declared first.
fn ordered(first: &str, second: &str) -> (String, String) {
    if first <= second {
        (first.to_owned(), second.to_owned())
    } else {
        (second.to_owned(), first.to_owned())
    }
}

/// Refuse a pair of registered prefixes that one token could satisfy two ways.
///
/// A prefix that extends another is normally resolved by taking the longest, which is deterministic
/// and not ambiguous. It becomes ambiguous exactly when the shorter prefix declares a dialect
/// vocabulary and the longer prefix's extension is one of those dialects: then `a1:b7:store:c9` is a
/// complete identifier under both `a1:` (dialect `b7`, role `store`, id `c9`) and `a1:b7:` (role
/// `store`, id `c9`). One token, two parses - refused at load rather than resolved silently.
fn check_ambiguity(prefixes: &[PrefixEntry], separator: char) -> Result<(), ProfileRefusal> {
    for shorter in prefixes {
        for longer in prefixes {
            let text = longer.prefix.as_str();
            if text == shorter.prefix.as_str() {
                continue;
            }
            let Some(extension) = text.strip_prefix(shorter.prefix.as_str()) else {
                continue;
            };
            let extension = extension.trim_end_matches(separator);
            if extension.is_empty() || extension.contains(separator) {
                continue;
            }
            if shorter.dialects.iter().any(|dialect| dialect == extension) {
                let (first, second) = ordered(shorter.prefix.as_str(), text);
                return Err(ProfileRefusal::AmbiguousPrefix {
                    first,
                    second,
                    detail: "the longer prefix extends the shorter one by a dialect the shorter \
                             one declares, so one token has two complete parses",
                });
            }
        }
    }
    Ok(())
}

/// A validated naming profile: the vocabulary, and every rule that reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    grammar: Grammar,
    prefixes: Vec<PrefixEntry>,
    roles: Vec<String>,
    prohibited: Vec<Prohibited>,
    rules: Vec<CrossReferenceRule>,
}

impl Profile {
    /// Start a profile from nothing.
    #[must_use]
    pub fn builder() -> ProfileBuilder {
        ProfileBuilder::new()
    }

    /// The generic default profile: `diverge:<role>:<id>`, with [`DEFAULT_ROLES`] declared.
    ///
    /// This is the only vocabulary the crate ships. It carries no dialect, no prohibition and no
    /// cross-reference rule, so a caller that needs any of those declares them.
    #[must_use]
    pub fn default_profile() -> Self {
        Self::named(DEFAULT_ROOT)
    }

    /// The default profile with the estate name chosen by the operator.
    ///
    /// `default_profile_for_estate("acme")` yields `acme:<role>:<id>`, so a deployment makes its own
    /// name rather than borrowing one. The name is a root, not an alias: the profile returned here
    /// refuses an identifier minted under any other root, and should.
    ///
    /// # Errors
    ///
    /// A name that is not `[a-z0-9][a-z0-9-]{0,30}`, or that ends with a hyphen.
    pub fn default_profile_for_estate(estate: &str) -> Result<Self, ProfileRefusal> {
        if !is_estate_name(estate) {
            return Err(ProfileRefusal::InvalidEstate {
                estate: estate.to_owned(),
            });
        }
        Ok(Self::named(estate))
    }

    /// The default shape, built directly: the root is a constant or has been validated.
    fn named(root: &str) -> Self {
        let mut roles: Vec<String> = DEFAULT_ROLES
            .iter()
            .map(|role| (*role).to_owned())
            .collect();
        roles.sort();
        Self {
            grammar: Grammar::colon(),
            prefixes: vec![PrefixEntry {
                prefix: Prefix::from_text(format!("{root}:"), Grammar::colon().separator()),
                dialects: Vec::new(),
            }],
            roles,
            prohibited: Vec::new(),
            rules: Vec::new(),
        }
    }

    /// The grammar every segment of this profile is measured against.
    #[must_use]
    pub const fn grammar(&self) -> Grammar {
        self.grammar
    }

    /// The registered prefixes, longest first.
    pub fn prefixes(&self) -> impl Iterator<Item = &Prefix> {
        self.prefixes.iter().map(|entry| &entry.prefix)
    }

    /// The roles this profile declares, sorted.
    #[must_use]
    pub fn roles(&self) -> &[String] {
        &self.roles
    }

    /// Whether this profile declares a role.
    #[must_use]
    pub fn declares_role(&self, role: &str) -> bool {
        self.roles
            .binary_search_by(|declared| declared.as_str().cmp(role))
            .is_ok()
    }

    /// The dialects declared under a prefix, sorted, or an empty slice when the prefix registers
    /// none or is not registered.
    #[must_use]
    pub fn dialects_of(&self, prefix: &str) -> &[String] {
        match self
            .prefixes
            .iter()
            .find(|entry| entry.prefix.as_str() == prefix)
        {
            Some(entry) => &entry.dialects,
            None => &[],
        }
    }

    /// The prohibited prefixes, sorted.
    pub fn prohibited(&self) -> impl Iterator<Item = &Prohibited> {
        self.prohibited.iter()
    }

    /// The cross-reference rules, sorted by field.
    #[must_use]
    pub fn rules(&self) -> &[CrossReferenceRule] {
        &self.rules
    }

    /// Whether a token starts with a prefix this profile watches, registered or prohibited.
    ///
    /// A caller scanning prose uses this to skip tokens that are not this profile's business at all.
    /// It says nothing about whether the token is well formed; [`classify`](Self::classify) does.
    #[must_use]
    pub fn in_scope(&self, token: &str) -> bool {
        self.prefixes
            .iter()
            .any(|entry| token.starts_with(entry.prefix.as_str()))
            || self
                .prohibited
                .iter()
                .any(|entry| token.starts_with(entry.prefix.as_str()))
    }

    /// The longest registered prefix the token starts with.
    #[must_use]
    pub fn match_prefix(&self, token: &str) -> Option<&Prefix> {
        self.prefixes
            .iter()
            .find(|entry| token.starts_with(entry.prefix.as_str()))
            .map(|entry| &entry.prefix)
    }

    /// Classify one token against this profile.
    ///
    /// The order the checks run in, and why, is documented on [`Refusal`](crate::Refusal) and proved
    /// by `tests/determinism.rs`.
    ///
    /// # Errors
    ///
    /// The fault at the lowest position in the token: see [`Refusal`](crate::Refusal).
    pub fn classify(&self, token: &str) -> Result<Classified, Refusal> {
        if token.is_empty() {
            return Err(Refusal::Empty);
        }
        if let Some(offset) = grammar::first_control(token) {
            return Err(Refusal::ControlCharacter {
                value: token.to_owned(),
                offset,
            });
        }
        if let Some(offset) = grammar::first_non_ascii(token) {
            return Err(Refusal::NonAscii {
                value: token.to_owned(),
                offset,
            });
        }
        if token.chars().count() > self.grammar.max_token_len() {
            return Err(Refusal::NameTooLong {
                value: token.to_owned(),
                limit: self.grammar.max_token_len(),
            });
        }

        for entry in &self.prefixes {
            if token == entry.prefix.as_str() || token == entry.prefix.root() {
                return Ok(Classified::Declaration(Declaration::PrefixMention {
                    prefix: entry.prefix.clone(),
                }));
            }
        }

        for entry in &self.prohibited {
            if token.starts_with(entry.prefix.as_str()) {
                return Err(Refusal::Prohibited {
                    prefix: entry.prefix.as_str().to_owned(),
                    reason: entry.reason.clone(),
                    replacement: entry.replacement.clone(),
                });
            }
        }

        let Some(entry) = self
            .prefixes
            .iter()
            .find(|entry| token.starts_with(entry.prefix.as_str()))
        else {
            return Err(Refusal::Unregistered {
                value: token.to_owned(),
            });
        };
        let Some(remainder) = token.strip_prefix(entry.prefix.as_str()) else {
            return Err(Refusal::Unregistered {
                value: token.to_owned(),
            });
        };
        let separator = self.grammar.separator();
        let segments: Vec<&str> = remainder.split(separator).collect();

        let mut index = 0;
        let mut dialect = None;
        if entry.has_dialects() {
            let Some(name) = segment_at(&segments, 0) else {
                return Err(Refusal::Malformed {
                    value: token.to_owned(),
                    position: 0,
                    detail: "this prefix declares a dialect vocabulary, so a dialect segment is \
                             required"
                        .to_owned(),
                });
            };
            if let Some(detail) = self.grammar.segment_fault(name, Kind::Dialect) {
                return Err(Refusal::Malformed {
                    value: token.to_owned(),
                    position: 0,
                    detail,
                });
            }
            if !entry.dialects.iter().any(|declared| declared == name) {
                return Err(Refusal::UnknownDialect {
                    value: token.to_owned(),
                    dialect: name.to_owned(),
                    position: 0,
                });
            }
            // A prefix and a declared dialect, and nothing else, names a namespace root.
            if segments.len() == 1 {
                return Ok(Classified::Declaration(Declaration::NamespaceRoot {
                    prefix: entry.prefix.clone(),
                    dialect: Dialect::new(name.to_owned()),
                }));
            }
            dialect = Some(Dialect::new(name.to_owned()));
            index = 1;
        }

        let Some(role_segment) = segment_at(&segments, index) else {
            return Err(Refusal::Malformed {
                value: token.to_owned(),
                position: index,
                detail: format!("a role segment is required at segment {index}"),
            });
        };
        if let Some(detail) = self.grammar.segment_fault(role_segment, Kind::Role) {
            return Err(Refusal::Malformed {
                value: token.to_owned(),
                position: index,
                detail,
            });
        }
        if !self.declares_role(role_segment) {
            return Err(Refusal::UnknownRole {
                value: token.to_owned(),
                role: role_segment.to_owned(),
                position: index,
            });
        }

        let id_index = index + 1;
        let Some(id_segment) = segment_at(&segments, id_index) else {
            return Err(Refusal::Malformed {
                value: token.to_owned(),
                position: id_index,
                detail: format!("an id segment is required at segment {id_index}"),
            });
        };
        if let Some(detail) = self.grammar.segment_fault(id_segment, Kind::Id) {
            return Err(Refusal::Malformed {
                value: token.to_owned(),
                position: id_index,
                detail,
            });
        }
        if let Some(extra) = segment_at(&segments, id_index + 1) {
            return Err(Refusal::Malformed {
                value: token.to_owned(),
                position: id_index + 1,
                detail: format!(
                    "an identifier ends at segment {id_index}; {extra:?} is one segment too many"
                ),
            });
        }

        Ok(Classified::Identifier(Identifier::new(
            entry.prefix.clone(),
            dialect,
            Role::new(role_segment.to_owned()),
            Id::new(id_segment.to_owned()),
        )))
    }
}

/// The segment at an index, when the index is inside the slice.
fn segment_at<'a>(segments: &[&'a str], index: usize) -> Option<&'a str> {
    segments.get(index).copied()
}

/// Whether a string is shaped like an estate name: `[a-z0-9][a-z0-9-]{0,30}`, no trailing hyphen.
fn is_estate_name(name: &str) -> bool {
    if name.is_empty() || name.len() > 31 || name.ends_with('-') {
        return false;
    }
    let mut characters = name.chars();
    match characters.next() {
        Some(first) if first.is_ascii_lowercase() || first.is_ascii_digit() => {}
        _ => return false,
    }
    characters.all(|character| {
        character.is_ascii_lowercase() || character.is_ascii_digit() || character == '-'
    })
}
