//! A finding: one thing a declaration said and a measurement does not support.
//!
//! A finding carries the three fields its fingerprint is made of (source, subject, evidence) and
//! three fields that make it useful to a reader (severity, kind, the instant the measurement was
//! taken). It never carries a proposed action: [`Finding::proposes`] is always `"review"`, and the
//! crate has no remediation path at all.
//!
//! # Ordering
//!
//! [`Findings`] is ordered by severity (high, then warning, then info), then by subject, then by
//! kind, then by fingerprint. Every one of those is a property of the finding's content, so the order
//! never depends on the order declarations or measurements arrived in. The fingerprint is the last
//! key, which makes the order total: two findings that agree on the first three keys cannot agree on
//! the fourth unless they are the same finding, and that case is collapsed.
//!
//! # Display
//!
//! One line per finding, stable across releases, ASCII only, with the evidence on a second line so
//! a human can copy it:
//!
//! ```text
//! [high] required-absent declared unit not active: api.service (inactive)
//!     evidence: systemctl is-active api.service
//! ```

use std::fmt;

use crate::fingerprint::Fingerprint;

/// How loudly a finding asks to be looked at.
///
/// Ordered from loudest to quietest, which is the order findings are listed in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    /// The subject is not what it declared itself to be.
    High,
    /// Something could not be established, or a declaration is unmet in a way that is not an
    /// outage. A collection that cannot be dated or read is reported here rather than skipped.
    Warning,
    /// Reported, never escalated: the declaration is optional and unmet.
    Info,
}

impl Severity {
    /// A stable code: `"high"`, `"warning"` or `"info"`.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::High => "high",
            Self::Warning => "warning",
            Self::Info => "info",
        }
    }

    /// Read a severity code.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "high" => Some(Self::High),
            "warning" => Some(Self::Warning),
            "info" => Some(Self::Info),
            _ => None,
        }
    }
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

/// What kind of thing the finding is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    /// A required unit was measured and is not running.
    RequiredAbsent,
    /// A declared listener was not among the ports the measurement saw.
    ListenerAbsent,
    /// An optional unit was measured and is not running.
    OptionalAbsent,
    /// A declared unit was not measured at all: a fault in the measurement, not a statement about
    /// the subject.
    Unmeasured,
    /// The measurement is not evidence: undated, unreadable, out of the window, or dated in the
    /// future.
    NotFresh,
}

impl Kind {
    /// A stable code. The first three are the reference's own kinds, character for character, so a
    /// stored finding keeps its identity across the port.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::RequiredAbsent => "required-absent",
            Self::ListenerAbsent => "listener-absent",
            Self::OptionalAbsent => "optional-absent",
            Self::Unmeasured => "unmeasured",
            Self::NotFresh => "evidence-not-fresh",
        }
    }

    /// Read a kind code.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "required-absent" => Some(Self::RequiredAbsent),
            "listener-absent" => Some(Self::ListenerAbsent),
            "optional-absent" => Some(Self::OptionalAbsent),
            "unmeasured" => Some(Self::Unmeasured),
            "evidence-not-fresh" => Some(Self::NotFresh),
            _ => None,
        }
    }
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

/// One unmet declaration, named and evidenced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    source: String,
    subject: String,
    evidence: String,
    severity: Severity,
    kind: Kind,
    observed: Option<String>,
    fingerprint: Fingerprint,
}

impl Finding {
    /// Build a finding from the fields it is made of.
    ///
    /// Private on purpose: every field has already been through its own validation by the time a
    /// finding is built (the names and ports by [`Declaration`](crate::Declaration) and
    /// [`Observation`](crate::Observation)), and a subject line and an evidence command are prose
    /// this crate composes rather than validates. Construction is therefore total, and the
    /// fingerprint is computed here so that there is exactly one place it can be computed.
    pub(crate) fn new(
        source: String,
        subject: String,
        evidence: String,
        severity: Severity,
        kind: Kind,
        observed: Option<String>,
    ) -> Self {
        let fingerprint = Fingerprint::of(&source, &subject, &evidence);
        Self {
            source,
            subject,
            evidence,
            severity,
            kind,
            observed,
            fingerprint,
        }
    }

    /// What the finding is about, at the level of the measured party: `host:<subject>`.
    ///
    /// The prefix is part of the fingerprint's input, so it is part of the wire contract rather than
    /// a label: changing it would change every digest.
    #[must_use]
    pub fn source(&self) -> &str {
        &self.source
    }

    /// The subject line: what is wrong, in the terms a reader asked for.
    #[must_use]
    pub fn subject(&self) -> &str {
        &self.subject
    }

    /// The command a reader can run in five minutes and get the same answer.
    ///
    /// A finding whose evidence cannot be re-run is not admissible, which is why this is a command
    /// and not a sentence.
    #[must_use]
    pub fn evidence(&self) -> &str {
        &self.evidence
    }

    /// How loudly it asks to be looked at.
    #[must_use]
    pub const fn severity(&self) -> Severity {
        self.severity
    }

    /// What kind of thing it is.
    #[must_use]
    pub const fn kind(&self) -> Kind {
        self.kind
    }

    /// The instant the measurement carried, exactly as it was carried, if it carried one.
    #[must_use]
    pub fn observed(&self) -> Option<&str> {
        self.observed.as_deref()
    }

    /// The digest that names this finding: `hex(sha256("source|subject|evidence"))`.
    #[must_use]
    pub const fn fingerprint(&self) -> &Fingerprint {
        &self.fingerprint
    }

    /// The short label a tracking system can carry: `finding:` and the first 16 hex digits.
    ///
    /// A prefix rather than a bare digest so a label is recognisable in a list, and 16 digits
    /// because that is what the reference used; the full digest is always on the finding.
    #[must_use]
    pub fn story_label(&self) -> String {
        format!("finding:{}", self.fingerprint.label_suffix())
    }

    /// What the finding asks for: always `"review"`. This crate has no action to propose.
    #[must_use]
    pub const fn proposes(&self) -> &'static str {
        "review"
    }

    /// What admitted the finding: `"declaration"`, because the declaration is the claim that was
    /// not met. This crate has no other admission path.
    #[must_use]
    pub const fn admitted_by(&self) -> &'static str {
        "declaration"
    }
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "[{}] {} {}\n    evidence: {}",
            self.severity, self.kind, self.subject, self.evidence
        )
    }
}

/// Which severities a caller treats as a failure.
///
/// The reference had this as a command-line choice; the mapping is the same, it is just a value
/// here instead of a flag (deviation: no command line). `Warning` escalates everything, including
/// `Info`, exactly as the reference's `--fail-on warning` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Threshold {
    /// Only [`Severity::High`] escalates.
    High,
    /// Anything at all escalates.
    Warning,
    /// Nothing escalates: report without failing.
    None,
}

impl Threshold {
    /// A stable code: `"high"`, `"warning"` or `"none"`.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::High => "high",
            Self::Warning => "warning",
            Self::None => "none",
        }
    }
}

impl fmt::Display for Threshold {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

/// The findings from one check, in canonical order.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Findings {
    rows: Vec<Finding>,
}

impl Findings {
    /// Put findings in canonical order, collapsing a repeated fingerprint.
    ///
    /// A repeat is dropped rather than kept: two findings with one fingerprint are one finding, and
    /// the ledger would count the second as a recurrence of the first on the same run, which is not
    /// what a recurrence means.
    pub(crate) fn assemble(rows: Vec<Finding>) -> Self {
        let mut rows = rows;
        rows.sort_by(|left, right| {
            left.severity
                .cmp(&right.severity)
                .then_with(|| left.subject.cmp(&right.subject))
                .then_with(|| left.kind.cmp(&right.kind))
                .then_with(|| left.fingerprint.cmp(&right.fingerprint))
        });
        rows.dedup_by(|left, right| left.fingerprint == right.fingerprint);
        Self { rows }
    }

    /// The findings, in canonical order.
    #[must_use]
    pub fn rows(&self) -> &[Finding] {
        &self.rows
    }

    /// How many findings there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether the check came back clean.
    ///
    /// Clean means the measurement was fresh **and** every declared unit and listener was met: an
    /// unfresh measurement produces a finding of its own, so there is no way to read "no findings"
    /// out of evidence that was never taken.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The findings of one kind.
    pub fn of_kind(&self, kind: Kind) -> impl Iterator<Item = &Finding> {
        self.rows.iter().filter(move |finding| finding.kind == kind)
    }

    /// Whether anything escalates at `threshold`.
    #[must_use]
    pub fn escalates(&self, threshold: Threshold) -> bool {
        match threshold {
            Threshold::None => false,
            Threshold::Warning => !self.rows.is_empty(),
            Threshold::High => self.rows.iter().any(|f| f.severity == Severity::High),
        }
    }

    /// The severities present, loudest first.
    #[must_use]
    pub fn severities(&self) -> Vec<Severity> {
        let mut seen = Vec::new();
        for finding in &self.rows {
            if !seen.contains(&finding.severity) {
                seen.push(finding.severity);
            }
        }
        seen
    }
}

impl fmt::Display for Findings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.rows.is_empty() {
            return f.write_str("no findings");
        }
        write!(f, "{} finding(s)", self.rows.len())?;
        for finding in &self.rows {
            write!(f, "\n{finding}")?;
        }
        Ok(())
    }
}
