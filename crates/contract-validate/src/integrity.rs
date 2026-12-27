//! The integrity layer: pinned digests, and one contract against another.
//!
//! Two questions, kept apart because their answers mean different things.
//!
//! # Drift
//!
//! A pinned artifact carries the digest of the bytes that were vetted. [`Pins::verify`] compares it
//! with the digest of the bytes the caller supplied, and reports `digest_drift` when they disagree
//! and `pin_absent` when a pinned artifact was not supplied at all. Nothing else is compared: a pin
//! is a claim about bytes, and the crate holds no opinion about what those bytes mean.
//!
//! A **superseded** pin is history and is not verified. Its bytes were replaced on disk by the
//! version that superseded it, one path per artifact, so hashing it would fail by construction; the
//! superseded digest is verified in the history of the repository that holds it, not here. This is
//! the reference's behaviour and it is kept deliberately - it is the difference between a lock that
//! can record a second version and a lock that cannot record a first.
//!
//! # Compatibility
//!
//! [`backward_compatibility`] answers one question: would every document that meets the old contract
//! still meet the new one? It answers with a list of typed [`Break`]s, not with a boolean, because
//! "incompatible" is not actionable and "the field `release.revision` changed from text to integer"
//! is.
//!
//! What may be added without a break:
//!
//! - a new optional field;
//! - a new member of a closed set (the set widens, so everything it admitted it still admits);
//! - dropping a requirement, so a field that was required is now optional;
//! - relaxing the unknown-field policy from `refuse` to `ignore`.
//!
//! What may not:
//!
//! - removing a field the old contract declared (`field_removed`);
//! - changing a field's type (`type_retyped`);
//! - requiring a field that was optional or absent (`newly_required`);
//! - removing a member of a closed set (`set_narrowed`);
//! - tightening the unknown-field policy from `ignore` to `refuse`
//!   (`unknown_policy_tightened`), which the reference could not see because it had no such policy
//!   and which is nonetheless the change most likely to turn a green repository red.
//!
//! A break is scoped to a path, and a nested object is walked: `release.checks[].name` is reported as
//! the path it is, not as "the release object changed".

use crate::Refusal;
use crate::finding::{Code, Finding, root_or};
use crate::schema::{FieldType, Spec, UnknownPolicy};
use crate::sha256;
use crate::value::{child, identifier_problem};

/// A digest is 64 lowercase hex digits, and nothing else.
const DIGEST_LEN: usize = 64;

/// Whether a pin is the live one or a record of a version that was replaced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinStatus {
    /// The pin a verification is against.
    Active,
    /// A version kept as history. Not verified: see the module docs.
    Superseded,
}

/// One pinned artifact: a name and the digest of the bytes that were vetted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pin {
    name: String,
    digest: String,
    status: PinStatus,
}

impl Pin {
    /// An active pin.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedPin`] when the name is not an identifier, and [`Refusal::MalformedDigest`]
    /// when the digest is not 64 lowercase hex digits.
    pub fn active(name: &str, digest: &str) -> Result<Self, Refusal> {
        Self::new(name, digest, PinStatus::Active)
    }

    /// A superseded pin, kept as history.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedPin`] when the name is not an identifier, and [`Refusal::MalformedDigest`]
    /// when the digest is not 64 lowercase hex digits.
    pub fn superseded(name: &str, digest: &str) -> Result<Self, Refusal> {
        Self::new(name, digest, PinStatus::Superseded)
    }

    /// Both constructors, in one place.
    fn new(name: &str, digest: &str, status: PinStatus) -> Result<Self, Refusal> {
        if let Some(problem) = identifier_problem(name) {
            return Err(Refusal::MalformedPin {
                found: name.to_owned(),
                problem,
            });
        }
        let problem = if digest.len() != DIGEST_LEN {
            Some("it is not 64 characters")
        } else if !digest
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            Some("it carries a character outside 0-9 and a-f")
        } else {
            None
        };
        if let Some(problem) = problem {
            return Err(Refusal::MalformedDigest {
                found: digest.to_owned(),
                problem,
            });
        }
        Ok(Self {
            name: name.to_owned(),
            digest: digest.to_owned(),
            status,
        })
    }

    /// The artifact it pins.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The digest it pins, as 64 lowercase hex digits.
    #[must_use]
    pub fn digest(&self) -> &str {
        &self.digest
    }

    /// Whether it is the live pin.
    #[must_use]
    pub const fn status(&self) -> PinStatus {
        self.status
    }

    /// Whether it is the live pin.
    #[must_use]
    pub const fn is_active(&self) -> bool {
        matches!(self.status, PinStatus::Active)
    }
}

/// The set of pins a verification runs against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pins {
    pins: Vec<Pin>,
}

impl Pins {
    /// A pin set.
    ///
    /// # Errors
    ///
    /// [`Refusal::DuplicatePin`] when one artifact is named twice at all, and
    /// [`Refusal::DuplicateActivePin`] when it carries two active pins - two live digests for one
    /// artifact is a contradiction, while a superseded pin beside an active one is history.
    pub fn new(pins: Vec<Pin>) -> Result<Self, Refusal> {
        let mut names: Vec<&str> = Vec::with_capacity(pins.len());
        for pin in &pins {
            if names.contains(&pin.name()) {
                if pins
                    .iter()
                    .filter(|other| other.name() == pin.name() && other.is_active())
                    .count()
                    > 1
                {
                    return Err(Refusal::DuplicateActivePin {
                        name: pin.name().to_owned(),
                    });
                }
                return Err(Refusal::DuplicatePin {
                    name: pin.name().to_owned(),
                });
            }
            names.push(pin.name());
        }
        Ok(Self { pins })
    }

    /// The pins, in the order they were given. The order cannot reach a finding.
    #[must_use]
    pub fn pins(&self) -> &[Pin] {
        &self.pins
    }

    /// Verify every active pin against the bytes the caller supplied.
    ///
    /// A vendored set is expected to name each artifact once. When a name appears more than once the
    /// pin holds if any copy matches, and a drift names the least mismatch, so the answer does not
    /// depend on the order the set was built in.
    #[must_use]
    pub fn verify(&self, vendored: &[Vendored<'_>]) -> Vec<Finding> {
        let mut out = Vec::new();
        for pin in self.pins.iter().filter(|pin| pin.is_active()) {
            let mut digests: Vec<String> = vendored
                .iter()
                .filter(|copy| copy.name() == pin.name())
                .map(|copy| sha256::hex(copy.bytes()))
                .collect();
            if digests.is_empty() {
                out.push(Finding::new(
                    pin.name(),
                    "artifact",
                    Code::PinAbsent,
                    format!(
                        "is pinned to {} and no bytes were supplied for it, so the pin cannot be met",
                        short(pin.digest())
                    ),
                    vec![pin.name().to_owned()],
                ));
                continue;
            }
            digests.sort();
            if !digests.iter().any(|digest| digest == pin.digest()) {
                let found = digests.first().map_or("", String::as_str);
                out.push(Finding::new(
                    pin.name(),
                    "digest",
                    Code::DigestDrift,
                    format!(
                        "pinned {}, computed {}; the bytes are not the bytes the pin records",
                        short(pin.digest()),
                        short(found)
                    ),
                    vec![pin.name().to_owned()],
                ));
            }
        }
        out.sort();
        out
    }
}

/// One artifact's bytes, as the caller read them.
///
/// The crate never reads a path: the bytes arrive here, or there is nothing to verify.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Vendored<'a> {
    name: &'a str,
    bytes: &'a [u8],
}

impl<'a> Vendored<'a> {
    /// `bytes` are the contents of the artifact this pin set calls `name`.
    #[must_use]
    pub const fn new(name: &'a str, bytes: &'a [u8]) -> Self {
        Self { name, bytes }
    }

    /// The name the pin set uses for it.
    #[must_use]
    pub const fn name(&self) -> &'a str {
        self.name
    }

    /// Its bytes.
    #[must_use]
    pub const fn bytes(&self) -> &'a [u8] {
        self.bytes
    }
}

/// The first twelve hex digits, which is what a finding shows.
///
/// Twelve is enough to tell two digests apart in a report and short enough to read. The full values
/// are the caller's own: the pin it supplied and the bytes it supplied.
fn short(digest: &str) -> String {
    digest.chars().take(12).collect()
}

/// How one contract breaks another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BreakKind {
    /// A field the old contract declared is gone.
    FieldRemoved,
    /// A field's type changed.
    TypeRetyped,
    /// A field that was optional, or absent, is required.
    NewlyRequired,
    /// A closed set lost members.
    SetNarrowed,
    /// An object that ignored unknown fields now refuses them.
    UnknownPolicyTightened,
}

impl BreakKind {
    /// Every kind, in the order the docs list them.
    pub const ALL: [Self; 5] = [
        Self::FieldRemoved,
        Self::TypeRetyped,
        Self::NewlyRequired,
        Self::SetNarrowed,
        Self::UnknownPolicyTightened,
    ];

    /// The finding code this break reports as.
    #[must_use]
    pub const fn code(self) -> Code {
        match self {
            Self::FieldRemoved => Code::FieldRemoved,
            Self::TypeRetyped => Code::TypeRetyped,
            Self::NewlyRequired => Code::NewlyRequired,
            Self::SetNarrowed => Code::SetNarrowed,
            Self::UnknownPolicyTightened => Code::UnknownPolicyTightened,
        }
    }

    /// Its place in the order of breaks at one path.
    #[must_use]
    pub const fn rank(self) -> u8 {
        match self {
            Self::FieldRemoved => 0,
            Self::TypeRetyped => 1,
            Self::NewlyRequired => 2,
            Self::SetNarrowed => 3,
            Self::UnknownPolicyTightened => 4,
        }
    }
}

/// One typed break between an old contract and a new one.
///
/// Ordering is `(path, kind, detail)` - all three are content, so permuting either contract's field
/// list cannot reorder the answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Break {
    path: String,
    kind: BreakKind,
    detail: String,
}

impl Break {
    /// A break at `path`.
    #[must_use]
    pub fn new(path: &str, kind: BreakKind, detail: String) -> Self {
        Self {
            path: path.to_owned(),
            kind,
            detail,
        }
    }

    /// Where it is, as a dotted path, or `root`.
    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }

    /// What kind of break it is.
    #[must_use]
    pub const fn kind(&self) -> BreakKind {
        self.kind
    }

    /// Why it breaks an existing instance.
    #[must_use]
    pub fn detail(&self) -> &str {
        &self.detail
    }
}

impl Ord for Break {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.path
            .cmp(&other.path)
            .then_with(|| self.kind.rank().cmp(&other.kind.rank()))
            .then_with(|| self.detail.cmp(&other.detail))
    }
}

impl PartialOrd for Break {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// Every way `new` breaks a document that meets `old`, sorted by path and kind.
///
/// An empty answer means the change is additive or at least not narrowing: every document that met
/// the old contract meets the new one. It does not mean the two contracts describe the same set - a
/// widened set is a change with no break, which is exactly the point.
#[must_use]
pub fn backward_compatibility(old: &Spec, new: &Spec) -> Vec<Break> {
    let mut breaks = Vec::new();
    walk(old, new, "", &mut breaks);
    breaks.sort();
    breaks.dedup();
    breaks
}

/// The typed breaks as findings, so a compatibility check can join one report.
#[must_use]
pub fn compatibility_findings(artifact: &str, breaks: &[Break]) -> Vec<Finding> {
    breaks
        .iter()
        .map(|found| {
            Finding::new(
                artifact,
                found.path(),
                found.kind().code(),
                found.detail().to_owned(),
                vec![found.path().to_owned()],
            )
        })
        .collect()
}

/// One spec against another, at one path.
fn walk(old: &Spec, new: &Spec, path: &str, out: &mut Vec<Break>) {
    if old.unknown_policy() == UnknownPolicy::Ignore
        && new.unknown_policy() == UnknownPolicy::Refuse
    {
        out.push(Break::new(
            root_or(path),
            BreakKind::UnknownPolicyTightened,
            "unknown fields were ignored and are now refused, so a document carrying an extra field stops validating".to_owned(),
        ));
    }

    for old_field in old.fields() {
        let at = child(path, old_field.name());
        let Some(new_field) = new.field(old_field.name()) else {
            out.push(Break::new(
                &at,
                BreakKind::FieldRemoved,
                format!(
                    "was declared as {} and is gone; a document that carries it no longer validates",
                    old_field.field_type().word()
                ),
            ));
            continue;
        };

        let old_type = old_field.field_type();
        let new_type = new_field.field_type();
        if old_type.word() == new_type.word() {
            match (old_type, new_type) {
                (FieldType::ClosedTextSet(old_set), FieldType::ClosedTextSet(new_set)) => {
                    let removed: Vec<&str> =
                        old_set.difference(new_set).map(String::as_str).collect();
                    if !removed.is_empty() {
                        out.push(Break::new(
                            &at,
                            BreakKind::SetNarrowed,
                            format!(
                                "the closed set no longer admits {}; a document that used one of them stops validating",
                                removed
                                    .iter()
                                    .map(|member| format!("{member:?}"))
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            ),
                        ));
                    }
                }
                (FieldType::Object(old_spec), FieldType::Object(new_spec))
                | (FieldType::ObjectList(old_spec), FieldType::ObjectList(new_spec)) => {
                    walk(old_spec, new_spec, &at, out);
                }
                _ => {}
            }
        } else {
            out.push(Break::new(
                &at,
                BreakKind::TypeRetyped,
                format!(
                    "was {} and is {}; a value the old contract admitted is a value of the wrong type now",
                    old_type.word(),
                    new_type.word()
                ),
            ));
        }

        if !old_field.is_required() && new_field.is_required() {
            out.push(Break::new(
                &at,
                BreakKind::NewlyRequired,
                "was optional and is required, so a document that omitted it stops validating"
                    .to_owned(),
            ));
        }
    }

    for new_field in new.fields() {
        if new_field.is_required() && old.field(new_field.name()).is_none() {
            out.push(Break::new(
                &child(path, new_field.name()),
                BreakKind::NewlyRequired,
                "did not exist in the old contract and is required in the new one, so every existing document stops validating".to_owned(),
            ));
        }
    }
}
