//! Assigning a template a class, a reason and a confidence.
//!
//! The order of the checks is the reference's `classify` (L92-115) and it is the whole contract:
//! first match wins, and an earlier class beats a later one. A sensitive path beats an auth
//! surface; an auth surface beats a scanner user agent; a 5xx-only status set beats a routine path,
//! which is why `/` under nothing but 500s is an `error` and not an `access`.
//!
//! `unknown` is an answer, not a failure. It is the ninth step, it carries confidence `0.0`, and
//! nothing in this crate can turn it into an error unless the input itself is malformed.

use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;

use crate::rules::Rules;

/// The vocabulary a template can be classified into.
///
/// A closed set: a class the reference did not have cannot be spelled here, so a caller counting,
/// filtering or alerting on classes has no string to parse.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Class {
    /// Ordinary traffic for the purpose of the site.
    Access,
    /// The edge or origin failed the request.
    Error,
    /// Probing for files, panels or frameworks that are not there.
    Recon,
    /// The request itself carries an attack payload.
    Injection,
    /// Hitting an authentication or administration surface.
    AuthProbe,
    /// An automated client whose intent is not (yet) a probe.
    Tooling,
    /// Our own or known-benign automation.
    Noise,
    /// Cannot tell from the template. Ships, never silences.
    Unknown,
}

impl Class {
    /// Every class, in the order the vocabulary is written.
    pub const ALL: [Class; 8] = [
        Class::Access,
        Class::Error,
        Class::Recon,
        Class::Injection,
        Class::AuthProbe,
        Class::Tooling,
        Class::Noise,
        Class::Unknown,
    ];

    /// The name this class carries in the table the edge loads.
    pub fn as_str(self) -> &'static str {
        match self {
            Class::Access => "access",
            Class::Error => "error",
            Class::Recon => "recon",
            Class::Injection => "injection",
            Class::AuthProbe => "auth_probe",
            Class::Tooling => "tooling",
            Class::Noise => "noise",
            Class::Unknown => "unknown",
        }
    }
}

impl fmt::Display for Class {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Why a template got its class.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Reason {
    /// A path the site publishes on purpose.
    Routine,
    /// The deployment's own automation, matched exactly.
    InternalClient,
    /// A traversal or an injection marker is in the template.
    InjectionMarker,
    /// A path or suffix that exists only to be found by someone who is not a user.
    SensitivePath,
    /// An authentication or administration surface.
    AuthEndpoint,
    /// A user agent that names a scanner.
    ScannerUa,
    /// Every counted status is a 5xx.
    ErrorResponse,
    /// Nothing matched.
    Unclassified,
}

impl Reason {
    /// Every reason, in the order the checks run.
    pub const ALL: [Reason; 8] = [
        Reason::Routine,
        Reason::InternalClient,
        Reason::InjectionMarker,
        Reason::SensitivePath,
        Reason::AuthEndpoint,
        Reason::ScannerUa,
        Reason::ErrorResponse,
        Reason::Unclassified,
    ];

    /// The name this reason carries in the table the edge loads.
    pub fn as_str(self) -> &'static str {
        match self {
            Reason::Routine => "routine",
            Reason::InternalClient => "internal_client",
            Reason::InjectionMarker => "injection_marker",
            Reason::SensitivePath => "sensitive_path",
            Reason::AuthEndpoint => "auth_endpoint",
            Reason::ScannerUa => "scanner_ua",
            Reason::ErrorResponse => "error_response",
            Reason::Unclassified => "unclassified",
        }
    }
}

impl fmt::Display for Reason {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// A confidence, held as hundredths so that it can be compared and ordered exactly.
///
/// The reference wrote it with two decimals (`0.75`), and every value in the vocabulary is exact in
/// hundredths, so nothing is rounded and no floating-point comparison is ever made. A caller that
/// needs the number the edge loads asks for [`Confidence::hundredths`]; a caller that needs the text
/// uses the [`Display`](fmt::Display) form.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Confidence(u16);

impl Confidence {
    /// 0.00 -- the confidence of `unknown`.
    pub const UNCLASSIFIED: Confidence = Confidence(0);

    /// 0.85 -- a routine path reached by the last rule rather than the first.
    pub const ROUTINE_WEAK: Confidence = Confidence(85);

    /// 0.90 -- a routine path, a sensitive path or an injection marker.
    pub const ROUTINE_STRONG: Confidence = Confidence(90);

    /// 0.75 -- an auth surface.
    pub const AUTH_ENDPOINT: Confidence = Confidence(75);

    /// 0.80 -- a scanner user agent or a 5xx-only status set.
    pub const AUTOMATED: Confidence = Confidence(80);

    /// 0.95 -- the deployment's own automation.
    pub const INTERNAL_CLIENT: Confidence = Confidence(95);

    /// A confidence from hundredths, or `None` if that is more than 1.00.
    ///
    /// A confidence above one is not a weaker answer, it is a broken one, so it is refused rather
    /// than clamped.
    pub fn from_hundredths(hundredths: u16) -> Option<Confidence> {
        if hundredths > 100 {
            None
        } else {
            Some(Confidence(hundredths))
        }
    }

    /// The confidence in hundredths: `75` for `0.75`.
    pub fn hundredths(self) -> u16 {
        self.0
    }
}

impl fmt::Display for Confidence {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}.{:02}", self.0 / 100, self.0 % 100)
    }
}

/// A class, the reason for it and how sure the rules are.
///
/// Ordered by class, then reason, then confidence: comparing two verdicts never compares their
/// rendering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Verdict {
    /// What the template is.
    pub class: Class,
    /// Why it is that.
    pub reason: Reason,
    /// How sure the rules are, in hundredths.
    pub confidence: Confidence,
}

impl Verdict {
    /// A verdict.
    pub fn new(class: Class, reason: Reason, confidence: Confidence) -> Verdict {
        Verdict {
            class,
            reason,
            confidence,
        }
    }

    /// The verdict for a template nothing matched.
    pub fn unknown() -> Verdict {
        Verdict::new(
            Class::Unknown,
            Reason::Unclassified,
            Confidence::UNCLASSIFIED,
        )
    }
}

impl fmt::Display for Verdict {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{}/{}/{}",
            self.class.as_str(),
            self.reason.as_str(),
            self.confidence
        )
    }
}

/// A count as a caller's corpus carries it: a signed integer, refused when negative.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Count(u64);

impl Count {
    /// No observation at all.
    const ZERO: Count = Count(0);

    /// A count from a signed integer. A negative count is refused: see [`Statuses::insert`].
    fn new(raw: i64) -> Result<Count, ClassifyError> {
        match u64::try_from(raw) {
            Ok(value) => Ok(Count(value)),
            Err(_) => Err(ClassifyError::NegativeCount { count: raw }),
        }
    }

    /// A count from the text a log line carries.
    fn parse(text: &str) -> Result<Count, ClassifyError> {
        let raw = text
            .parse::<i64>()
            .map_err(|_| ClassifyError::CountNotAnInteger {
                text: text.to_owned(),
            })?;
        Count::new(raw)
    }

    /// The value.
    fn value(self) -> u64 {
        self.0
    }

    /// The sum, or `None` rather than a wrapped value.
    fn checked_add(self, other: Count) -> Option<Count> {
        self.0.checked_add(other.0).map(Count)
    }
}

/// The status codes observed for one template, with how often each was seen.
///
/// A key is a string, exactly as the reference's dictionary had it, and it is matched by **prefix**:
/// `"5"` counts as a 5xx and `"0500"` does not. That is the reference's behaviour, kept deliberately
/// -- the edge writes the status as it saw it, and a padded status is a different key, not a
/// different status.
///
/// A count is an integer that may arrive negative from a malformed record. A negative count is
/// refused with [`ClassifyError::NegativeCount`] instead of being summed: in the reference a
/// negative count could cancel a real error out of the total and change the class.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Statuses {
    table: BTreeMap<String, Count>,
}

impl Statuses {
    /// No observations.
    pub fn new() -> Statuses {
        Statuses::default()
    }

    /// Record one observation of `status_key`, adding to what is already there.
    ///
    /// # Errors
    ///
    /// [`ClassifyError::NegativeCount`] when `count` is negative, and
    /// [`ClassifyError::TotalOverflow`] when the entries for one key no longer fit in a `u64`.
    pub fn insert(&mut self, status_key: &str, count: i64) -> Result<(), ClassifyError> {
        self.add(status_key, Count::new(count)?)
    }

    /// Record one observation from the text of a log line.
    ///
    /// # Errors
    ///
    /// [`ClassifyError::CountNotAnInteger`] when the text is not an integer, and everything
    /// [`Statuses::insert`] refuses.
    pub fn insert_parsed(&mut self, status_key: &str, count: &str) -> Result<(), ClassifyError> {
        self.add(status_key, Count::parse(count)?)
    }

    /// Add an already-checked count to one key.
    fn add(&mut self, status_key: &str, count: Count) -> Result<(), ClassifyError> {
        let entry = self
            .table
            .entry(status_key.to_owned())
            .or_insert(Count::ZERO);
        *entry = entry
            .checked_add(count)
            .ok_or(ClassifyError::TotalOverflow)?;
        Ok(())
    }

    /// The count for one key, if it was observed.
    pub fn get(&self, status_key: &str) -> Option<u64> {
        self.table.get(status_key).map(|count| count.value())
    }

    /// Every observed key with its count, in key order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, u64)> {
        self.table
            .iter()
            .map(|(key, count)| (key.as_str(), count.value()))
    }

    /// How many distinct keys were observed.
    pub fn len(&self) -> usize {
        self.table.len()
    }

    /// Was nothing observed?
    pub fn is_empty(&self) -> bool {
        self.table.is_empty()
    }

    /// The total the class rules compare against, and the part of it that is 5xx.
    ///
    /// A total of zero becomes one, exactly as the reference's `sum(...) or 1` did: a set of keys
    /// that were each counted zero times is not an error, and the comparison against a total of one
    /// is what makes that so.
    fn totals(&self) -> Result<(u64, u64), ClassifyError> {
        let mut total = 0u64;
        let mut five_xx = 0u64;
        for (key, count) in &self.table {
            total = total
                .checked_add(count.value())
                .ok_or(ClassifyError::TotalOverflow)?;
            if key.starts_with('5') {
                five_xx = five_xx
                    .checked_add(count.value())
                    .ok_or(ClassifyError::TotalOverflow)?;
            }
        }
        Ok((if total == 0 { 1 } else { total }, five_xx))
    }
}

/// Every user agent observed for one template, as a set.
///
/// # Why a set and not one string
///
/// The reference kept the **first** record's user agent per template and dropped the rest, so the
/// same traffic, ordered differently, could classify as `tooling` or as `unknown`. That is an
/// order-dependent verdict, and a table baked from it is not reproducible from the same corpus.
///
/// This crate takes the whole set instead and a scanner wins if **any** observed agent is one, so
/// the answer does not depend on the order the records arrived in. Two orders of the same records
/// give one verdict. That is a deliberate difference from the reference and it is pinned by
/// `tests/gotchas.rs`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UserAgents {
    observed: std::collections::BTreeSet<String>,
}

impl UserAgents {
    /// No user agent was observed.
    pub fn new() -> UserAgents {
        UserAgents::default()
    }

    /// A set from anything that iterates over user agents.
    pub fn of<I, S>(observed: I) -> UserAgents
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut agents = UserAgents::new();
        for user_agent in observed {
            agents.insert(user_agent.as_ref());
        }
        agents
    }

    /// Add one observed user agent. An agent seen twice is stored once.
    pub fn insert(&mut self, user_agent: &str) {
        self.observed.insert(user_agent.to_owned());
    }

    /// Every observed user agent, in sorted order.
    pub fn iter(&self) -> impl Iterator<Item = &str> {
        self.observed.iter().map(String::as_str)
    }

    /// How many distinct user agents were observed.
    pub fn len(&self) -> usize {
        self.observed.len()
    }

    /// Was no user agent observed?
    pub fn is_empty(&self) -> bool {
        self.observed.is_empty()
    }
}

/// Why a classification could not be made.
///
/// Every one of these is a malformed input, never an inability to classify: a template that cannot
/// be told apart is [`Class::Unknown`], which is an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClassifyError {
    /// A count was negative.
    NegativeCount {
        /// The count as it arrived.
        count: i64,
    },
    /// A count arrived as text that is not an integer.
    CountNotAnInteger {
        /// The text as it arrived.
        text: String,
    },
    /// Summing the counts for one template no longer fits in a `u64`.
    TotalOverflow,
}

impl ClassifyError {
    /// A stable code, for a caller that logs or counts refusals.
    pub fn code(&self) -> &'static str {
        match self {
            ClassifyError::NegativeCount { .. } => "negative_count",
            ClassifyError::CountNotAnInteger { .. } => "count_not_an_integer",
            ClassifyError::TotalOverflow => "total_overflow",
        }
    }
}

impl fmt::Display for ClassifyError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ClassifyError::NegativeCount { count } => {
                write!(formatter, "negative status count: {count}")
            }
            ClassifyError::CountNotAnInteger { text } => {
                write!(formatter, "status count is not an integer: {text}")
            }
            ClassifyError::TotalOverflow => {
                formatter.write_str("status counts no longer fit in a u64")
            }
        }
    }
}

impl Error for ClassifyError {}

/// Paths the site publishes on purpose, which are `access` at 0.9 even when they 404.
const ROUTINE_PATHS: [&str; 4] = ["/robots.txt", "/favicon.ico", "/sitemap.xml", "/index.html"];

/// Markers of a traversal, exactly as the reference looked for them. Case-sensitive, and all of
/// them need the marker itself: `/x/..`, `/..` and a backslash form carry none.
const TRAVERSAL_MARKERS: [&str; 5] = ["../", "%2e%2e", "%252e", "/etc/passwd", "%00"];

/// Markers of an injection, lowercased, that need no surrounding structure.
const INJECTION_LITERALS: [&str; 5] = ["sleep(", "benchmark(", "<script", "%3cscript", "${jndi:"];

/// Classify one template.
///
/// The checks run in this order and the first match wins:
///
/// 1. `/.well-known/...` or one of the four routine paths -- `access`/`routine`/0.90;
/// 2. the deployment's own automation, matched exactly -- `noise`/`internal_client`/0.95;
/// 3. a traversal or injection marker -- `injection`/`injection_marker`/0.90;
/// 4. a sensitive path or suffix -- `recon`/`sensitive_path`/0.90;
/// 5. an auth surface -- `auth_probe`/`auth_endpoint`/0.75;
/// 6. any observed user agent names a scanner -- `tooling`/`scanner_ua`/0.80;
/// 7. every counted status is 5xx, and at least one was counted -- `error`/`error_response`/0.80;
/// 8. `/` (the only routine path that reaches this step) -- `access`/`routine`/0.85;
/// 9. otherwise -- `unknown`/`unclassified`/0.00.
///
/// # Errors
///
/// [`ClassifyError::TotalOverflow`] if the counts no longer fit in a `u64`. A negative count cannot
/// reach here: it was refused when it was inserted.
pub fn classify(
    template: &str,
    statuses: &Statuses,
    user_agents: &UserAgents,
    rules: &Rules,
) -> Result<Verdict, ClassifyError> {
    if template.starts_with("/.well-known/") || ROUTINE_PATHS.contains(&template) {
        return Ok(Verdict::new(
            Class::Access,
            Reason::Routine,
            Confidence::ROUTINE_STRONG,
        ));
    }
    if rules.is_own_automation(template) {
        return Ok(Verdict::new(
            Class::Noise,
            Reason::InternalClient,
            Confidence::INTERNAL_CLIENT,
        ));
    }
    let lowered = template.to_lowercase();
    if has_traversal(template) || has_injection(&lowered) {
        return Ok(Verdict::new(
            Class::Injection,
            Reason::InjectionMarker,
            Confidence::ROUTINE_STRONG,
        ));
    }
    if rules.is_sensitive(&lowered) {
        return Ok(Verdict::new(
            Class::Recon,
            Reason::SensitivePath,
            Confidence::ROUTINE_STRONG,
        ));
    }
    if rules.is_auth(&lowered) {
        return Ok(Verdict::new(
            Class::AuthProbe,
            Reason::AuthEndpoint,
            Confidence::AUTH_ENDPOINT,
        ));
    }
    if user_agents
        .iter()
        .any(|user_agent| rules.matches_scanner(&user_agent.to_lowercase()))
    {
        return Ok(Verdict::new(
            Class::Tooling,
            Reason::ScannerUa,
            Confidence::AUTOMATED,
        ));
    }
    let (total, five_xx) = statuses.totals()?;
    if five_xx == total {
        return Ok(Verdict::new(
            Class::Error,
            Reason::ErrorResponse,
            Confidence::AUTOMATED,
        ));
    }
    if template == "/" {
        return Ok(Verdict::new(
            Class::Access,
            Reason::Routine,
            Confidence::ROUTINE_WEAK,
        ));
    }
    Ok(Verdict::unknown())
}

/// Does the template carry a traversal marker?
fn has_traversal(template: &str) -> bool {
    TRAVERSAL_MARKERS
        .iter()
        .any(|marker| template.contains(marker))
}

/// Does the lowered template carry an injection marker?
fn has_injection(lowered: &str) -> bool {
    if INJECTION_LITERALS
        .iter()
        .any(|literal| lowered.contains(literal))
    {
        return true;
    }
    has_union_select(lowered)
        || has_or_one_equals_one(lowered)
        || has_semicolon_cat(lowered)
        || has_pipe_shell(lowered)
}

/// `union[\s+]+select`, anywhere in the string.
fn has_union_select(lowered: &str) -> bool {
    any_occurrence(lowered, "union", |rest| {
        one_or_more(rest, is_gap).is_some_and(|tail| tail.starts_with("select"))
    })
}

/// `or[\s+]+1=1`, anywhere in the string.
fn has_or_one_equals_one(lowered: &str) -> bool {
    any_occurrence(lowered, "or", |rest| {
        one_or_more(rest, is_gap).is_some_and(|tail| tail.starts_with("1=1"))
    })
}

/// `;\s*cat\s`, anywhere in the string.
fn has_semicolon_cat(lowered: &str) -> bool {
    any_occurrence(lowered, ";", |rest| {
        let tail = none_or_more(rest, char::is_whitespace);
        tail.strip_prefix("cat")
            .is_some_and(|after| after.chars().next().is_some_and(char::is_whitespace))
    })
}

/// `\|\s*(nc|bash|sh)\s`, anywhere in the string.
fn has_pipe_shell(lowered: &str) -> bool {
    any_occurrence(lowered, "|", |rest| {
        let tail = none_or_more(rest, char::is_whitespace);
        ["nc", "bash", "sh"].iter().any(|shell| {
            tail.strip_prefix(shell)
                .is_some_and(|after| after.chars().next().is_some_and(char::is_whitespace))
        })
    })
}

/// A space or a plus sign, the two separators the reference's `[\s\+]` allowed.
fn is_gap(character: char) -> bool {
    character.is_whitespace() || character == '+'
}

/// Run `check` on the text after every occurrence of `needle`.
fn any_occurrence(lowered: &str, needle: &str, mut check: impl FnMut(&str) -> bool) -> bool {
    for (position, _) in lowered.match_indices(needle) {
        let Some(rest) = lowered.get(position + needle.len()..) else {
            continue;
        };
        if check(rest) {
            return true;
        }
    }
    false
}

/// The text after one or more characters matching `separator`.
fn one_or_more(text: &str, separator: impl Fn(char) -> bool) -> Option<&str> {
    let (rest, seen) = consume(text, separator);
    if seen { Some(rest) } else { None }
}

/// The text after any number of characters matching `separator`.
fn none_or_more(text: &str, separator: impl Fn(char) -> bool) -> &str {
    consume(text, separator).0
}

/// Split off the leading run of `separator` characters, and say whether there was one.
fn consume(text: &str, separator: impl Fn(char) -> bool) -> (&str, bool) {
    let mut consumed = 0;
    let mut seen = false;
    for character in text.chars() {
        if !separator(character) {
            break;
        }
        seen = true;
        consumed += character.len_utf8();
    }
    (text.get(consumed..).unwrap_or(""), seen)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_count_refuses_negatives() {
        assert_eq!(
            Count::new(-1),
            Err(ClassifyError::NegativeCount { count: -1 })
        );
        assert_eq!(Count::new(0), Ok(Count(0)));
    }

    #[test]
    fn separator_scanning_does_not_split_a_character() {
        assert_eq!(one_or_more("\u{a0}+x", is_gap), Some("x"));
        assert_eq!(one_or_more("x", is_gap), None);
        assert_eq!(none_or_more("\u{a0}x", char::is_whitespace), "x");
    }
}
