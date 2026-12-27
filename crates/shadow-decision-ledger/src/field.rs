//! The declared field set: what a ledger line is made of.
//!
//! [`Field`] is the whole of the format. There are [`Field::COUNT`] of them, each has one name, and
//! [`Field::ALL`] states the order a line carries them in. A line holds one slot per field and no
//! other slot, so a name this enum does not have is not a name a line can carry: it is not refused
//! later, it is not filtered out of a payload, it has no place to be written.
//!
//! The order is a declaration, not an accident of a map, a caller's iteration or an alphabet. It is
//! the order a reader's eye and a columnar reader both work in: when the run happened, whose event it
//! was, what the gate said, what the rule did, whether they agreed, and where the line is filed.
//!
//! Every field is one of a small number of shapes, and the shape is what keeps a line boring:
//! a [`Token`](crate::Token) is one printable ASCII word, a [`Text`](crate::Text) is bounded prose
//! that fits on one line, a [`Timestamp`](crate::Timestamp) is an instant the caller supplied, and a
//! number is a count or a confidence. None of them is a place a log line can be poured into.

use std::fmt;

/// One field a ledger line may carry.
///
/// A field names a fact about one decision, not a place to keep an event. The names are deliberately
/// dull: `reason_summary` is a bounded sentence about why the gate decided as it did, and
/// `reason_detail_ref` is a pointer to something larger the caller keeps elsewhere, which is why the
/// ledger can be read without opening a tenant's logs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Field {
    /// When the line was built, as the caller supplied it.
    Ts,
    /// The tenant the event belonged to.
    TenantId,
    /// The organization inside the tenant, when the caller declares one.
    Organization,
    /// The container the event came from, read from structured metadata and never from message text.
    Container,
    /// The mode the gate was asked to evaluate in, spelled by the caller.
    StateMode,
    /// The identifier the gate minted for this decision.
    DecisionId,
    /// A fingerprint of the state the gate was given.
    StateFingerprint,
    /// The model version the gate ran, so a later reader can tell two runs apart.
    ModelVersion,
    /// The question-set version the gate ran.
    QuestionsVersion,
    /// The code the gate's reasoning settled on.
    ReasonCode,
    /// One bounded sentence about the reasoning, never the text that was reasoned about.
    ReasonSummary,
    /// A pointer to the fuller reasoning, held by the caller and not by the ledger.
    ReasonDetailRef,
    /// The checks the gate consulted and found wanting, as names.
    FailedChecks,
    /// The thresholds the gate applied, as a named value each.
    ThresholdsApplied,
    /// What the gate would have done had it been allowed to act.
    WouldBeAction,
    /// The code that would have accompanied that action.
    WouldBeCode,
    /// Whether the gate reached a verdict at all.
    Evaluated,
    /// Whether the gate escalated.
    Escalated,
    /// Whether the gate could not answer.
    DecisionUnavailable,
    /// The severity the gate read.
    Severity,
    /// The fault class the gate read.
    FaultClass,
    /// The confidence the gate had in the severity.
    SeverityConfidence,
    /// The confidence the gate had in the fault class.
    ClassConfidence,
    /// The answers the gate gave, one row per question.
    Answers,
    /// How long the gate took, in milliseconds, as the caller measured it.
    LatencyMs,
    /// The model usage the gate reported.
    Usage,
    /// What the rule that actually ran did.
    RuleOutcome,
    /// Whether the shadow decision and that rule agreed.
    Agreement,
    /// Which way they disagreed, when they did.
    DisagreementType,
    /// Where the gate's policy came from.
    PolicySource,
    /// Which archive the line was filed to, and whether by right or by fallback.
    ArchiveSource,
}

impl Field {
    /// Every field a line carries, in the order a line carries them.
    ///
    /// This is the declaration of the format. Two lines built from the same decision render their
    /// fields in this order and in no other, and a field absent from this array does not exist. The
    /// list's own length is the array's, so a line's slots and a field's count cannot drift apart.
    pub const ALL: [Self; 31] = [
        Self::Ts,
        Self::TenantId,
        Self::Organization,
        Self::Container,
        Self::StateMode,
        Self::DecisionId,
        Self::StateFingerprint,
        Self::ModelVersion,
        Self::QuestionsVersion,
        Self::ReasonCode,
        Self::ReasonSummary,
        Self::ReasonDetailRef,
        Self::FailedChecks,
        Self::ThresholdsApplied,
        Self::WouldBeAction,
        Self::WouldBeCode,
        Self::Evaluated,
        Self::Escalated,
        Self::DecisionUnavailable,
        Self::Severity,
        Self::FaultClass,
        Self::SeverityConfidence,
        Self::ClassConfidence,
        Self::Answers,
        Self::LatencyMs,
        Self::Usage,
        Self::RuleOutcome,
        Self::Agreement,
        Self::DisagreementType,
        Self::PolicySource,
        Self::ArchiveSource,
    ];

    /// How many fields a line carries, which is how many the declaration holds.
    pub const COUNT: usize = Self::ALL.len();

    /// The field's name in a line.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Ts => "ts",
            Self::TenantId => "tenant_id",
            Self::Organization => "organization",
            Self::Container => "container",
            Self::StateMode => "state_mode",
            Self::DecisionId => "decision_id",
            Self::StateFingerprint => "state_fingerprint",
            Self::ModelVersion => "model_version",
            Self::QuestionsVersion => "questions_version",
            Self::ReasonCode => "reason_code",
            Self::ReasonSummary => "reason_summary",
            Self::ReasonDetailRef => "reason_detail_ref",
            Self::FailedChecks => "failed_checks",
            Self::ThresholdsApplied => "thresholds_applied",
            Self::WouldBeAction => "would_be_action",
            Self::WouldBeCode => "would_be_code",
            Self::Evaluated => "evaluated",
            Self::Escalated => "escalated",
            Self::DecisionUnavailable => "decision_unavailable",
            Self::Severity => "severity",
            Self::FaultClass => "fault_class",
            Self::SeverityConfidence => "severity_confidence",
            Self::ClassConfidence => "class_confidence",
            Self::Answers => "answers",
            Self::LatencyMs => "latency_ms",
            Self::Usage => "usage",
            Self::RuleOutcome => "rule_outcome",
            Self::Agreement => "agreement",
            Self::DisagreementType => "disagreement_type",
            Self::PolicySource => "policy_source",
            Self::ArchiveSource => "archive_source",
        }
    }

    /// The field's position in a line.
    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }

    /// The field with this name, when there is one.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|field| field.name() == name)
    }
}

impl fmt::Display for Field {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}
