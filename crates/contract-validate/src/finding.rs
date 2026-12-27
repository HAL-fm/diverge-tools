//! Findings: what was found, and the one order they are ever reported in.
//!
//! A finding names its layer, the artifact, the location inside that artifact, a stable code and a
//! rendering. It carries no rule identity and no arrival index, which is what lets the order be a
//! function of content alone: permute the rules and the same findings come out in the same order.

use std::cmp::Ordering;
use std::fmt;

/// Which layer produced a finding.
///
/// The rank is the sort order and also the reading order: structure first, then the relations
/// between fields, then the retention vocabulary, then the integrity of pinned contracts. A
/// document whose structure is wrong is read before its retention is judged, because a class on a
/// wrongly shaped document may be a class this crate misread.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Layer {
    /// The structural spec: required, optional, typed, nested, unknown-field policy.
    Schema,
    /// Cross-field relations: equality, ordering, membership, one-of, implication.
    Consistency,
    /// The retention vocabulary: membership, permitted use, the window.
    Retention,
    /// Pinned artifacts: a digest that must not drift.
    Integrity,
    /// An old contract against a new one: what may be added, what may not be removed or retyped.
    Compatibility,
}

impl Layer {
    /// The word a rendered finding starts with.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Schema => "schema",
            Self::Consistency => "consistency",
            Self::Retention => "retention",
            Self::Integrity => "integrity",
            Self::Compatibility => "compatibility",
        }
    }

    /// Its place in the finding order: lower is reported first.
    #[must_use]
    pub const fn rank(self) -> u8 {
        match self {
            Self::Schema => 0,
            Self::Consistency => 1,
            Self::Retention => 2,
            Self::Integrity => 3,
            Self::Compatibility => 4,
        }
    }
}

/// The stable name of what was found.
///
/// A code is never renamed and a new fault gets a new code, so a caller can match on it and a
/// stored report stays readable. [`Code::layer`] is derived rather than stored beside it, so a
/// finding cannot claim one layer and carry another's code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Code {
    /// A required field was not declared.
    MissingField,
    /// A field the spec does not declare was declared anyway.
    UnknownField,
    /// A value is not the declared type.
    WrongType,
    /// A value is not one of the declared closed set.
    NotInSet,
    /// Two fields a relation equates do not hold the same value.
    EqualMismatch,
    /// A field ordered at most another is greater than it.
    OrderingViolated,
    /// An ordering relation has an operand that is not an integer.
    OrderingNotComparable,
    /// A field's value is not a member of another field's list.
    MembershipViolated,
    /// A membership relation has an operand that is not a text or a list of text.
    MembershipNotComparable,
    /// Two or more fields of an exactly-one-of relation are declared.
    OneOfConflict,
    /// No field of an exactly-one-of relation is declared.
    OneOfAbsent,
    /// An implication's premise holds and its conclusion does not.
    ImplicationViolated,
    /// An implication's premise is a value that is not text.
    ImplicationNotComparable,
    /// A document declares no retention at all.
    RetentionAbsent,
    /// A declared retention class is not in the vocabulary.
    RetentionUnregistered,
    /// A classed document carries no retention window.
    RetentionWindowAbsent,
    /// A restricted class on a document that declares no artifact kind.
    RetentionKindAbsent,
    /// A class is used on an artifact kind it is not permitted for.
    RetentionNotPermitted,
    /// The unclassed marker is used where a class is required.
    RetentionMarkerNotPermitted,
    /// An active pin names an artifact that was not supplied.
    PinAbsent,
    /// A vendored artifact's digest does not match its pin.
    DigestDrift,
    /// A field the old contract declared is gone from the new one.
    FieldRemoved,
    /// A field's type changed.
    TypeRetyped,
    /// A field that was optional, or absent, is required in the new contract.
    NewlyRequired,
    /// A closed set lost members, so a value the old set admitted is now refused.
    SetNarrowed,
    /// An object that ignored unknown fields now refuses them.
    UnknownPolicyTightened,
}

impl Code {
    /// The stable spelling, and the only one.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MissingField => "missing_field",
            Self::UnknownField => "unknown_field",
            Self::WrongType => "wrong_type",
            Self::NotInSet => "not_in_set",
            Self::EqualMismatch => "equal_mismatch",
            Self::OrderingViolated => "ordering_violated",
            Self::OrderingNotComparable => "ordering_not_comparable",
            Self::MembershipViolated => "membership_violated",
            Self::MembershipNotComparable => "membership_not_comparable",
            Self::OneOfConflict => "one_of_conflict",
            Self::OneOfAbsent => "one_of_absent",
            Self::ImplicationViolated => "implication_violated",
            Self::ImplicationNotComparable => "implication_not_comparable",
            Self::RetentionAbsent => "retention_absent",
            Self::RetentionUnregistered => "retention_unregistered",
            Self::RetentionWindowAbsent => "retention_window_absent",
            Self::RetentionKindAbsent => "retention_kind_absent",
            Self::RetentionNotPermitted => "retention_not_permitted",
            Self::RetentionMarkerNotPermitted => "retention_marker_not_permitted",
            Self::PinAbsent => "pin_absent",
            Self::DigestDrift => "digest_drift",
            Self::FieldRemoved => "field_removed",
            Self::TypeRetyped => "type_retyped",
            Self::NewlyRequired => "newly_required",
            Self::SetNarrowed => "set_narrowed",
            Self::UnknownPolicyTightened => "unknown_policy_tightened",
        }
    }

    /// The layer this code belongs to.
    #[must_use]
    pub const fn layer(self) -> Layer {
        match self {
            Self::MissingField | Self::UnknownField | Self::WrongType | Self::NotInSet => {
                Layer::Schema
            }
            Self::EqualMismatch
            | Self::OrderingViolated
            | Self::OrderingNotComparable
            | Self::MembershipViolated
            | Self::MembershipNotComparable
            | Self::OneOfConflict
            | Self::OneOfAbsent
            | Self::ImplicationViolated
            | Self::ImplicationNotComparable => Layer::Consistency,
            Self::RetentionAbsent
            | Self::RetentionUnregistered
            | Self::RetentionWindowAbsent
            | Self::RetentionKindAbsent
            | Self::RetentionNotPermitted
            | Self::RetentionMarkerNotPermitted => Layer::Retention,
            Self::PinAbsent | Self::DigestDrift => Layer::Integrity,
            Self::FieldRemoved
            | Self::TypeRetyped
            | Self::NewlyRequired
            | Self::SetNarrowed
            | Self::UnknownPolicyTightened => Layer::Compatibility,
        }
    }
}

impl fmt::Display for Code {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The whole document, when a finding is about a document rather than a field of it.
pub(crate) fn root_or(path: &str) -> &str {
    if path.is_empty() { "root" } else { path }
}

/// One thing found wrong with one artifact.
///
/// # The order
///
/// Findings order by `(layer rank, artifact, location, code, detail, named fields)`. Every one of
/// those is a property of the finding's content: there is no rule index, no sequence number and no
/// insertion counter anywhere in the type, so the order cannot depend on the order the caller listed
/// its rules, its documents or its pins in. See [`Report`] for the consequence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    artifact: String,
    location: String,
    code: Code,
    detail: String,
    fields: Vec<String>,
}

impl Finding {
    /// A finding.
    ///
    /// `fields` are the field paths this finding names, in the order the rule declared them. A
    /// relation names both of its operands here, so a caller never has to parse the detail to learn
    /// which two fields disagree.
    #[must_use]
    pub fn new(
        artifact: &str,
        location: &str,
        code: Code,
        detail: String,
        fields: Vec<String>,
    ) -> Self {
        Self {
            artifact: artifact.to_owned(),
            location: location.to_owned(),
            code,
            detail,
            fields,
        }
    }

    /// The artifact the finding is about.
    #[must_use]
    pub fn artifact(&self) -> &str {
        &self.artifact
    }

    /// Where inside it, as a dotted path, or `root`.
    #[must_use]
    pub fn location(&self) -> &str {
        &self.location
    }

    /// What was found.
    #[must_use]
    pub const fn code(&self) -> Code {
        self.code
    }

    /// The layer it came from, derived from the code.
    #[must_use]
    pub const fn layer(&self) -> Layer {
        self.code.layer()
    }

    /// The rendering, which names the fields and the values that disagree.
    #[must_use]
    pub fn detail(&self) -> &str {
        &self.detail
    }

    /// The fields named, in the order the rule declared them.
    #[must_use]
    pub fn fields(&self) -> &[String] {
        &self.fields
    }
}

impl Ord for Finding {
    fn cmp(&self, other: &Self) -> Ordering {
        self.layer()
            .rank()
            .cmp(&other.layer().rank())
            .then_with(|| self.artifact.cmp(&other.artifact))
            .then_with(|| self.location.cmp(&other.location))
            .then_with(|| self.code.as_str().cmp(other.code.as_str()))
            .then_with(|| self.detail.cmp(&other.detail))
            .then_with(|| self.fields.cmp(&other.fields))
    }
}

impl PartialOrd for Finding {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}: {}: {}: {}",
            self.layer().as_str(),
            self.artifact,
            self.location,
            self.detail
        )
    }
}

/// What validating one document found.
///
/// A report holds findings in the documented order, plus two sets that are deliberately *not*
/// findings:
///
/// - **unjudged** - the relations that could not be judged because a field they name is absent. An
///   absent optional field is legitimate, so this is not a finding; but a report that could not
///   judge a relation and a report where the relation held are different answers, and the caller
///   can tell them apart. Silence here is not a pass.
/// - **unclassed** - the documents that carry the vocabulary's marker instead of a class. That is a
///   state to be counted and drained, not a fault, so it is a list and not a finding.
///
/// # One refusal out of several
///
/// [`refusal`](Self::refusal) is the least finding under the order above. A caller that can report
/// one reason reports that one, and it is the same reason on every run: the sort is content, so it
/// does not matter which rule fired first or which document arrived first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    findings: Vec<Finding>,
    unjudged: Vec<String>,
    unclassed: Vec<String>,
}

impl Report {
    /// A report of exactly these findings, sorted and deduplicated.
    ///
    /// Two findings with the same content are one finding: a rule list that states the same
    /// relation twice has one thing wrong with the document, not two.
    #[must_use]
    pub fn from_findings(mut findings: Vec<Finding>) -> Self {
        sort_and_dedup(&mut findings);
        Self {
            findings,
            unjudged: Vec::new(),
            unclassed: Vec::new(),
        }
    }

    /// The report the validator assembles from its three sources.
    pub(crate) fn assemble(
        mut findings: Vec<Finding>,
        mut unjudged: Vec<String>,
        mut unclassed: Vec<String>,
    ) -> Self {
        sort_and_dedup(&mut findings);
        unjudged.sort();
        unjudged.dedup();
        unclassed.sort();
        unclassed.dedup();
        Self {
            findings,
            unjudged,
            unclassed,
        }
    }

    /// The findings, in the documented order.
    #[must_use]
    pub fn findings(&self) -> &[Finding] {
        &self.findings
    }

    /// The one finding to report as the refusal: the least under the documented order.
    #[must_use]
    pub fn refusal(&self) -> Option<&Finding> {
        self.findings.first()
    }

    /// Whether nothing was found.
    ///
    /// A clean report is not a certificate that every rule was judged; read
    /// [`unjudged`](Self::unjudged) for that. A report with no findings and no unjudged relations is
    /// the only one where every rule that was declared ran and held.
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.findings.is_empty()
    }

    /// The relations that could not be judged, by their canonical text form, sorted.
    #[must_use]
    pub fn unjudged(&self) -> &[String] {
        &self.unjudged
    }

    /// The artifacts that carry the unclassed marker, sorted.
    #[must_use]
    pub fn unclassed(&self) -> &[String] {
        &self.unclassed
    }

    /// The codes present, in order, with repetitions.
    #[must_use]
    pub fn codes(&self) -> Vec<&'static str> {
        self.findings
            .iter()
            .map(|finding| finding.code().as_str())
            .collect()
    }
}

/// Sort by the documented key and collapse identical findings.
fn sort_and_dedup(findings: &mut Vec<Finding>) {
    findings.sort();
    findings.dedup();
}
