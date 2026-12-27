//! Rules as data: what to rewrite, into what, and what must not survive.
//!
//! # Why patterns are typed and not regular expressions
//!
//! The reference expressed every rule as a regular expression string and compiled it with Python's
//! `re`. This crate has no dependencies, and a hand-rolled regular-expression engine would be a
//! second thing to trust inside the one crate whose job is not to be trusted. A [`Pattern`] is
//! therefore a typed spec with four kinds, each matched exactly by this crate, and a spec whose kind
//! it does not know is [`Refusal::UnknownPattern`] rather than a rule that quietly never fires.
//!
//! The four kinds cover the shapes a publication actually redacts:
//!
//! | spec | matches | captures |
//! |---|---|---|
//! | `word:secret-alpha` | that token, with a non-word byte on each side | none |
//! | `prefixed:fixturecred-` | that prefix and the run of word bytes after it | the run |
//! | `address:10.30.40` | that dotted prefix and the octets after it | each remaining octet |
//! | `subdomain:example.internal` | one label, a dot, and that apex | the label |
//!
//! # Stand-ins are a pure function of the text they replace
//!
//! A [`StandIn`] is either a literal (`text:primary-node`) or a template over the pattern's capture
//! groups (`template:192.0.2.\1`). Nothing in a stand-in counts matches, remembers what it has seen,
//! or consults the file it is in. That is what makes the stand-in *stable*: the same private token
//! becomes the same public token on every page and on every run, so a public tree diffs cleanly
//! against the last one, and an address that keeps its host octet (`10.30.40.7` becoming
//! `192.0.2.7`) still reads as a coherent system rather than as a smear of placeholders.
//!
//! # A forbidden pattern must have a stand-in
//!
//! [`RuleSet`] refuses to exist when a forbidden pattern is not covered by some rewrite rule (see
//! [`Pattern::covers`]). Two lists that must be kept in step by hand are exactly how the reference
//! let a pattern be hunted and never rewritten; making the coverage structural means the verifier
//! and the rewriter cannot drift apart without the rule set being refused.

use std::fmt;

use crate::refusal::Refusal;

/// The only rule-set version this crate implements.
pub const SUPPORTED_VERSION: u32 = 1;

/// Whether a byte is part of a word, for boundary purposes.
///
/// The reference wrote `\b`, which in Python is Unicode-aware. This crate draws the boundary on ASCII
/// word bytes, so a token next to a non-ASCII letter matches here where the reference would not have.
/// Paths are ASCII by type; text is not, and the divergence is named rather than hidden.
const fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// Whether a byte may sit inside a subdomain label.
const fn is_label_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'-'
}

/// Whether a match may start at `index`: nothing word-like immediately before it.
fn boundary_before(haystack: &str, index: usize) -> bool {
    match index.checked_sub(1) {
        None => true,
        Some(previous) => haystack
            .as_bytes()
            .get(previous)
            .is_none_or(|byte| !is_word_byte(*byte)),
    }
}

/// Whether a match may end at `index`: nothing word-like immediately after it.
fn boundary_after(haystack: &str, index: usize) -> bool {
    boundary_after_bytes(haystack.as_bytes(), index)
}

/// [`boundary_after`] over bytes, for the address scanner.
fn boundary_after_bytes(bytes: &[u8], index: usize) -> bool {
    bytes.get(index).is_none_or(|byte| !is_word_byte(*byte))
}

/// How many ASCII digits start at `at`, counted only far enough to tell three from four.
fn digit_run(bytes: &[u8], at: usize) -> usize {
    let mut count = 0;
    while count < 4 && bytes.get(at + count).is_some_and(u8::is_ascii_digit) {
        count += 1;
    }
    count
}

/// How many word bytes start at `at`.
fn word_run(bytes: &[u8], at: usize) -> usize {
    let mut count = 0;
    while bytes
        .get(at + count)
        .is_some_and(|byte| is_word_byte(*byte))
    {
        count += 1;
    }
    count
}

/// The fixed octets of an address, then the octets that follow it, captured group by group.
///
/// Every captured octet is one to three ASCII digits, and the octet after the last one must not be
/// word-like. That is the reference's `(\d{1,3})\b` repeated, including its refusal to match a fourth
/// digit rather than matching the first three of them.
fn address_tail(bytes: &[u8], at: usize, want: usize) -> Option<(usize, Vec<String>)> {
    let mut cursor = at;
    let mut captures = Vec::with_capacity(want);
    for index in 0..want {
        let run = digit_run(bytes, cursor);
        if run == 0 || run > 3 {
            return None;
        }
        let end = cursor + run;
        let octet: String = bytes
            .get(cursor..end)?
            .iter()
            .map(|byte| char::from(*byte))
            .collect();
        captures.push(octet);
        cursor = end;
        if index + 1 < want {
            if bytes.get(cursor) != Some(&b'.') {
                return None;
            }
            cursor += 1;
        }
    }
    if !boundary_after_bytes(bytes, cursor) {
        return None;
    }
    Some((cursor, captures))
}

/// A match specification, as data.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Pattern {
    /// A literal token, matched only where the bytes on both sides are not word bytes.
    Word {
        /// The token.
        token: String,
    },
    /// A prefix ending in a non-word byte, followed by one or more word bytes, which are captured.
    Prefixed {
        /// The prefix, including its trailing separator.
        prefix: String,
    },
    /// A dotted address whose leading octets are fixed; every remaining octet is captured.
    Address {
        /// The fixed leading octets, one to three of them.
        octets: Vec<u8>,
    },
    /// One label, a dot, and an apex; the label is captured.
    Subdomain {
        /// The apex, at least two labels.
        apex: String,
    },
}

/// One match inside a text, with what it captured.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// Byte offset of the match's first byte.
    pub start: usize,
    /// Byte offset one past the match's last byte.
    pub end: usize,
    /// The capture groups, one-based in the spec's terms, in order.
    pub captures: Vec<String>,
}

impl Pattern {
    /// Read a pattern spec.
    ///
    /// The spec's leading word is its kind. A kind this crate does not match is
    /// [`Refusal::UnknownPattern`], never a known prefix with an unexpected body, and never a
    /// silent skip.
    ///
    /// # Errors
    ///
    /// [`Refusal::UnknownPattern`] for an unknown kind or a spec with no kind, [`Refusal::BadPattern`]
    /// for a kind whose body does not parse.
    pub fn parse(spec: &str) -> Result<Self, Refusal> {
        let Some((kind, body)) = spec.split_once(':') else {
            return Err(Refusal::UnknownPattern {
                spec: spec.to_owned(),
            });
        };
        match kind {
            "word" => {
                if body.is_empty() {
                    return Err(bad_pattern(spec, "a word pattern needs a token"));
                }
                if !body.is_ascii() {
                    return Err(bad_pattern(spec, "a token is ASCII"));
                }
                if body.bytes().any(|byte| byte.is_ascii_whitespace()) {
                    return Err(bad_pattern(spec, "a token cannot contain whitespace"));
                }
                Ok(Self::Word {
                    token: body.to_owned(),
                })
            }
            "prefixed" => {
                if body.is_empty() {
                    return Err(bad_pattern(spec, "a prefixed pattern needs a prefix"));
                }
                if !body.is_ascii() {
                    return Err(bad_pattern(spec, "a prefix is ASCII"));
                }
                if body.bytes().any(|byte| byte.is_ascii_whitespace()) {
                    return Err(bad_pattern(spec, "a prefix cannot contain whitespace"));
                }
                match body.as_bytes().last() {
                    Some(byte) if !is_word_byte(*byte) => Ok(Self::Prefixed {
                        prefix: body.to_owned(),
                    }),
                    _ => Err(bad_pattern(
                        spec,
                        "a prefix ends with a non-word byte, so the captured run has a boundary",
                    )),
                }
            }
            "address" => {
                let mut octets = Vec::new();
                for label in body.split('.') {
                    let value = read_octet(label).ok_or_else(|| {
                        bad_pattern(spec, "an address spec is one to three octets")
                    })?;
                    octets.push(value);
                }
                if octets.is_empty() || octets.len() >= 4 {
                    return Err(bad_pattern(
                        spec,
                        "an address spec fixes one to three leading octets; a whole address is a word",
                    ));
                }
                Ok(Self::Address { octets })
            }
            "subdomain" => {
                if !body.is_ascii() {
                    return Err(bad_pattern(spec, "an apex is ASCII"));
                }
                if !body.contains('.') {
                    return Err(bad_pattern(
                        spec,
                        "a subdomain spec needs an apex of at least two labels",
                    ));
                }
                for label in body.split('.') {
                    if label.is_empty()
                        || label.starts_with('-')
                        || label.ends_with('-')
                        || !label.bytes().all(is_label_byte)
                    {
                        return Err(bad_pattern(
                            spec,
                            "an apex label is one or more letters, digits or inner hyphens",
                        ));
                    }
                }
                Ok(Self::Subdomain {
                    apex: body.to_owned(),
                })
            }
            _ => Err(Refusal::UnknownPattern {
                spec: spec.to_owned(),
            }),
        }
    }

    /// How many capture groups this pattern has.
    #[must_use]
    pub fn captures(&self) -> usize {
        match self {
            Self::Word { .. } => 0,
            Self::Prefixed { .. } | Self::Subdomain { .. } => 1,
            Self::Address { octets } => 4_usize.saturating_sub(octets.len()),
        }
    }

    /// Whether every occurrence of `other` begins with an occurrence of `self`.
    ///
    /// This is the check that gives a forbidden pattern its stand-in. A rewrite rule covers a
    /// forbidden pattern when the rule fires wherever the verifier hunts: the same word, a prefix of
    /// the same run, or an address whose fixed octets start the forbidden one. Coverage is not a proof
    /// that the stand-in leaves nothing behind ([`crate::verify`] checks that), but an
    /// uncovered pattern is proof that nothing will even try.
    #[must_use]
    pub fn covers(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Word { token: mine }, Self::Word { token: theirs }) => mine == theirs,
            (Self::Prefixed { prefix: mine }, Self::Prefixed { prefix: theirs }) => {
                mine == theirs
                    || theirs
                        .strip_prefix(mine.as_str())
                        .is_some_and(|rest| rest.bytes().next().is_some_and(is_word_byte))
            }
            (Self::Address { octets: mine }, Self::Address { octets: theirs }) => {
                theirs.starts_with(mine)
            }
            (Self::Subdomain { apex: mine }, Self::Subdomain { apex: theirs }) => mine == theirs,
            _ => false,
        }
    }

    /// The first match at or after `from`.
    ///
    /// Matches never overlap: a scan resumes past the end of the match it just returned, which is
    /// what keeps a rewrite that stands in for a token with a token of the same shape from looping.
    #[must_use]
    pub fn find_from(&self, haystack: &str, from: usize) -> Option<Found> {
        match self {
            Self::Word { token } => {
                let mut search = from;
                loop {
                    let rest = haystack.get(search..)?;
                    let offset = rest.find(token.as_str())?;
                    let start = search + offset;
                    let end = start + token.len();
                    if boundary_before(haystack, start) && boundary_after(haystack, end) {
                        return Some(Found {
                            start,
                            end,
                            captures: Vec::new(),
                        });
                    }
                    // A token is ASCII, so one byte past its start is still a character boundary.
                    search = start + 1;
                }
            }
            Self::Prefixed { prefix } => {
                let mut search = from;
                loop {
                    let rest = haystack.get(search..)?;
                    let offset = rest.find(prefix.as_str())?;
                    let start = search + offset;
                    let after = start + prefix.len();
                    if boundary_before(haystack, start) {
                        let run = word_run(haystack.as_bytes(), after);
                        if run > 0 {
                            let end = after + run;
                            let captured = haystack.get(after..end).unwrap_or("").to_owned();
                            return Some(Found {
                                start,
                                end,
                                captures: vec![captured],
                            });
                        }
                    }
                    search = start + 1;
                }
            }
            Self::Address { octets } => {
                let needle = format!("{}.", join_octets(octets));
                let want = self.captures();
                let mut search = from;
                loop {
                    let rest = haystack.get(search..)?;
                    let offset = rest.find(needle.as_str())?;
                    let start = search + offset;
                    let after = start + needle.len();
                    if boundary_before(haystack, start)
                        && let Some((end, captures)) =
                            address_tail(haystack.as_bytes(), after, want)
                    {
                        return Some(Found {
                            start,
                            end,
                            captures,
                        });
                    }
                    search = start + 1;
                }
            }
            Self::Subdomain { apex } => {
                let needle = format!(".{apex}");
                let mut search = from;
                loop {
                    let rest = haystack.get(search..)?;
                    let offset = rest.find(needle.as_str())?;
                    let dot = search + offset;
                    let end = dot + needle.len();
                    if boundary_after(haystack, end) {
                        let bytes = haystack.as_bytes();
                        let mut start = dot;
                        while let Some(previous) = start.checked_sub(1) {
                            match bytes.get(previous) {
                                Some(byte) if is_label_byte(*byte) => start = previous,
                                _ => break,
                            }
                        }
                        if start < dot && start >= from && boundary_before(haystack, start) {
                            let label = haystack.get(start..dot).unwrap_or("").to_owned();
                            return Some(Found {
                                start,
                                end,
                                captures: vec![label],
                            });
                        }
                    }
                    search = dot + 1;
                }
            }
        }
    }
}

impl fmt::Display for Pattern {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Word { token } => write!(f, "word:{token}"),
            Self::Prefixed { prefix } => write!(f, "prefixed:{prefix}"),
            Self::Address { octets } => write!(f, "address:{}", join_octets(octets)),
            Self::Subdomain { apex } => write!(f, "subdomain:{apex}"),
        }
    }
}

/// One piece of a stand-in.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    /// Text copied through unchanged.
    Text(String),
    /// The text a capture group matched.
    Group(u8),
}

impl fmt::Display for Part {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Text(text) => f.write_str(text),
            Self::Group(group) => write!(f, "\\{group}"),
        }
    }
}

/// What a match is replaced with.
///
/// A stand-in is a pure function of the matched text: `text:primary-node` ignores it, and
/// `template:192.0.2.\1` uses only the capture groups. Nothing here counts, sorts or remembers, which
/// is why the same private token always becomes the same public token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StandIn {
    parts: Vec<Part>,
}

impl StandIn {
    /// Read a stand-in spec: `text:<literal>` or `template:<literal with \1..\9>`.
    ///
    /// # Errors
    ///
    /// [`Refusal::BadStandIn`] for an unknown kind or a malformed body. An empty stand-in is refused:
    /// it is a deletion, and a publication that deletes the sentences it cannot publish is a
    /// publication nobody can diff or review.
    pub fn parse(spec: &str) -> Result<Self, Refusal> {
        let Some((kind, body)) = spec.split_once(':') else {
            return Err(bad_stand_in(
                spec,
                "a stand-in spec is 'text:<literal>' or 'template:<literal with \\1..\\9>'",
            ));
        };
        match kind {
            "text" => {
                if body.is_empty() {
                    return Err(bad_stand_in(
                        spec,
                        "an empty stand-in is a deletion, not a publication",
                    ));
                }
                if body.contains('\\') {
                    return Err(bad_stand_in(
                        spec,
                        "a text stand-in carries no group reference; use 'template:'",
                    ));
                }
                Ok(Self {
                    parts: vec![Part::Text(body.to_owned())],
                })
            }
            "template" => {
                if body.is_empty() {
                    return Err(bad_stand_in(spec, "a template needs at least one part"));
                }
                let mut parts: Vec<Part> = Vec::new();
                let mut literal = String::new();
                let mut chars = body.chars();
                while let Some(character) = chars.next() {
                    if character != '\\' {
                        literal.push(character);
                        continue;
                    }
                    let group = chars.next().and_then(group_index);
                    match group {
                        Some(group) => {
                            if !literal.is_empty() {
                                parts.push(Part::Text(std::mem::take(&mut literal)));
                            }
                            parts.push(Part::Group(group));
                        }
                        None => {
                            return Err(bad_stand_in(
                                spec,
                                "a template group is \\1..\\9; a bare backslash is not a literal",
                            ));
                        }
                    }
                }
                if !literal.is_empty() {
                    parts.push(Part::Text(literal));
                }
                Ok(Self { parts })
            }
            _ => Err(bad_stand_in(
                spec,
                "an unknown stand-in kind; use 'text' or 'template'",
            )),
        }
    }

    /// The highest capture group this stand-in refers to, or zero.
    #[must_use]
    pub fn groups(&self) -> u8 {
        self.parts
            .iter()
            .filter_map(|part| match part {
                Part::Group(group) => Some(*group),
                Part::Text(_) => None,
            })
            .max()
            .unwrap_or(0)
    }

    /// Render the stand-in for one match.
    ///
    /// # Errors
    ///
    /// [`Refusal::UnboundGroup`] when a group is referred to that the match did not capture. A
    /// [`Rule`] cannot be built with one, so this only fires for a rule set assembled by hand.
    pub fn render(&self, captures: &[String]) -> Result<String, Refusal> {
        let mut out = String::new();
        for part in &self.parts {
            match part {
                Part::Text(text) => out.push_str(text),
                Part::Group(group) => {
                    let index = usize::from(*group).saturating_sub(1);
                    let capture = captures.get(index).ok_or(Refusal::UnboundGroup {
                        group: *group,
                        captures: captures.len(),
                    })?;
                    out.push_str(capture);
                }
            }
        }
        Ok(out)
    }
}

impl fmt::Display for StandIn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.parts.as_slice() {
            [Part::Text(text)] => write!(f, "text:{text}"),
            parts => {
                f.write_str("template:")?;
                for part in parts {
                    write!(f, "{part}")?;
                }
                Ok(())
            }
        }
    }
}

/// One rewrite: a pattern, and the stand-in that replaces it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    kind: String,
    pattern: Pattern,
    stand_in: StandIn,
}

impl Rule {
    /// Build a rule.
    ///
    /// # Errors
    ///
    /// [`Refusal::BadKind`], [`Refusal::UnknownPattern`], [`Refusal::BadPattern`],
    /// [`Refusal::BadStandIn`] or [`Refusal::UnboundGroup`].
    pub fn new(kind: &str, pattern: &str, stand_in: &str) -> Result<Self, Refusal> {
        let kind = validate_kind(kind)?;
        let pattern = Pattern::parse(pattern)?;
        let stand_in = StandIn::parse(stand_in)?;
        let captures = pattern.captures();
        if usize::from(stand_in.groups()) > captures {
            return Err(Refusal::UnboundGroup {
                group: stand_in.groups(),
                captures,
            });
        }
        Ok(Self {
            kind,
            pattern,
            stand_in,
        })
    }

    /// The rule's kind, as it appears in a report key and a finding.
    #[must_use]
    pub fn kind(&self) -> &str {
        &self.kind
    }

    /// The rule's pattern.
    #[must_use]
    pub fn pattern(&self) -> &Pattern {
        &self.pattern
    }

    /// The rule's stand-in.
    #[must_use]
    pub fn stand_in(&self) -> &StandIn {
        &self.stand_in
    }

    /// The key this rule's substitution count is reported under: `kind:pattern`.
    #[must_use]
    pub fn key(&self) -> String {
        format!("{}:{}", self.kind, self.pattern)
    }

    /// Rewrite every non-overlapping match, and say how many there were.
    ///
    /// The scan resumes at the end of each match in the *original* text, so a stand-in is never
    /// rescanned by the rule that produced it: a rule set whose stand-ins do not themselves match
    /// their own patterns rewrites to a fixed point, and a stand-in that does reintroduce its token
    /// does not grow the text without bound. Either way [`crate::verify`], not this function, is what
    /// decides whether the result may leave.
    ///
    /// # Errors
    ///
    /// [`Refusal::UnboundGroup`] for a rule set that was not built through [`Rule::new`].
    pub fn apply(&self, text: &str) -> Result<(String, usize), Refusal> {
        let mut out = String::with_capacity(text.len());
        let mut copied = 0;
        let mut cursor = 0;
        let mut count = 0;
        while let Some(found) = self.pattern.find_from(text, cursor) {
            let stand_in = self.stand_in.render(&found.captures)?;
            out.push_str(text.get(copied..found.start).unwrap_or(""));
            out.push_str(&stand_in);
            copied = found.end;
            cursor = found.end;
            count += 1;
        }
        out.push_str(text.get(copied..).unwrap_or(""));
        Ok((out, count))
    }
}

/// One pattern that must not survive into the output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Forbidden {
    kind: String,
    pattern: Pattern,
    why: String,
}

impl Forbidden {
    /// Build a forbidden entry.
    ///
    /// # Errors
    ///
    /// [`Refusal::BadKind`], [`Refusal::UnknownPattern`] or [`Refusal::BadPattern`].
    pub fn new(kind: &str, pattern: &str, why: &str) -> Result<Self, Refusal> {
        Ok(Self {
            kind: validate_kind(kind)?,
            pattern: Pattern::parse(pattern)?,
            why: why.to_owned(),
        })
    }

    /// The entry's kind, as it appears in a finding.
    #[must_use]
    pub fn kind(&self) -> &str {
        &self.kind
    }

    /// The entry's pattern.
    #[must_use]
    pub fn pattern(&self) -> &Pattern {
        &self.pattern
    }

    /// Why the pattern must not appear. Carried into every finding, so a refusal explains itself.
    #[must_use]
    pub fn why(&self) -> &str {
        &self.why
    }
}

/// A versioned set of rewrite rules and forbidden patterns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleSet {
    version: u32,
    rules: Vec<Rule>,
    forbidden: Vec<Forbidden>,
}

impl RuleSet {
    /// A rule set at the supported version.
    ///
    /// # Errors
    ///
    /// As [`RuleSet::validate`].
    pub fn new(rules: Vec<Rule>, forbidden: Vec<Forbidden>) -> Result<Self, Refusal> {
        Self::versioned(SUPPORTED_VERSION, rules, forbidden)
    }

    /// A rule set at a declared version.
    ///
    /// # Errors
    ///
    /// [`Refusal::UnsupportedVersion`] when the version is not [`SUPPORTED_VERSION`], then as
    /// [`RuleSet::validate`].
    pub fn versioned(
        version: u32,
        rules: Vec<Rule>,
        forbidden: Vec<Forbidden>,
    ) -> Result<Self, Refusal> {
        let set = Self {
            version,
            rules,
            forbidden,
        };
        set.validate()?;
        Ok(set)
    }

    /// Check that this rule set can do both halves of its job.
    ///
    /// Called by [`rewrite`](crate::rewrite) and [`verify`](crate::verify) as well as by the
    /// constructors, because a rule set that arrived some other way is still a rule set a verifier
    /// has to be able to trust.
    ///
    /// # Errors
    ///
    /// [`Refusal::UnsupportedVersion`], [`Refusal::NoForbiddenPatterns`], or
    /// [`Refusal::ForbiddenWithoutStandIn`] naming the first uncovered pattern in `(kind, pattern)`
    /// order.
    pub fn validate(&self) -> Result<(), Refusal> {
        if self.version != SUPPORTED_VERSION {
            return Err(Refusal::UnsupportedVersion {
                document: "rule set",
                version: self.version,
            });
        }
        if self.forbidden.is_empty() {
            return Err(Refusal::NoForbiddenPatterns);
        }
        let mut uncovered: Vec<&Forbidden> = self
            .forbidden
            .iter()
            .filter(|forbidden| {
                !self
                    .rules
                    .iter()
                    .any(|rule| rule.pattern.covers(&forbidden.pattern))
            })
            .collect();
        uncovered
            .sort_by(|left, right| (&left.kind, &left.pattern).cmp(&(&right.kind, &right.pattern)));
        match uncovered.first() {
            Some(forbidden) => Err(Refusal::ForbiddenWithoutStandIn {
                kind: forbidden.kind.clone(),
                pattern: forbidden.pattern.to_string(),
            }),
            None => Ok(()),
        }
    }

    /// The declared version.
    #[must_use]
    pub fn version(&self) -> u32 {
        self.version
    }

    /// The rewrite rules, in the order they are applied.
    #[must_use]
    pub fn rules(&self) -> &[Rule] {
        &self.rules
    }

    /// The forbidden patterns, in the order they are declared. Findings are ordered by the output,
    /// not by this list.
    #[must_use]
    pub fn forbidden(&self) -> &[Forbidden] {
        &self.forbidden
    }
}

/// Refuse a pattern spec of a known kind that does not parse.
fn bad_pattern(spec: &str, problem: &'static str) -> Refusal {
    Refusal::BadPattern {
        spec: spec.to_owned(),
        problem,
    }
}

/// Refuse a stand-in spec that does not parse.
fn bad_stand_in(spec: &str, problem: &'static str) -> Refusal {
    Refusal::BadStandIn {
        spec: spec.to_owned(),
        problem,
    }
}

/// Read one octet of an address: one to three digits, no leading zero, at most 255.
fn read_octet(label: &str) -> Option<u8> {
    if label.is_empty() || label.len() > 3 || !label.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    if label.len() > 1 && label.starts_with('0') {
        return None;
    }
    label.parse::<u8>().ok()
}

/// The digits of a template group reference.
fn group_index(character: char) -> Option<u8> {
    match character {
        '1'..='9' => u8::try_from(character as u32 - u32::from(b'0')).ok(),
        _ => None,
    }
}

/// Join fixed octets back into dotted text.
fn join_octets(octets: &[u8]) -> String {
    let labels: Vec<String> = octets.iter().map(|octet| octet.to_string()).collect();
    labels.join(".")
}

/// Validate a rule or forbidden entry's kind.
///
/// A kind is a label, not prose: lowercase letters, digits and hyphens. That keeps the report key
/// `kind:pattern` unambiguous, since a colon in the kind would make the key unable to round-trip.
fn validate_kind(kind: &str) -> Result<String, Refusal> {
    if kind.is_empty() {
        return Err(Refusal::BadKind {
            kind: kind.to_owned(),
            problem: "a kind cannot be empty",
        });
    }
    if !kind.is_ascii() {
        return Err(Refusal::BadKind {
            kind: kind.to_owned(),
            problem: "a kind is ASCII",
        });
    }
    if !kind
        .bytes()
        .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    {
        return Err(Refusal::BadKind {
            kind: kind.to_owned(),
            problem: "a kind is lowercase letters, digits or '-'",
        });
    }
    Ok(kind.to_owned())
}
