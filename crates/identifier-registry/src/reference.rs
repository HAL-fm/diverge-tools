//! Cross-reference rules: a reference field may only point at an identifier of a permitted role.
//!
//! The reference checked a declared field against a list of prefixes. A prefix says who owns an
//! identifier; a role says what it is about, which is the question a reference actually asks. So a
//! rule here names a field and the roles that field may point at, and the profile validates the rule
//! when it loads: a rule that permits a role nobody declares, or that permits none at all, is refused
//! before it can silently pass everything or fail everything.
//!
//! # What a field can be wrong about, and the code it carries
//!
//! | code | finding |
//! |---|---|
//! | [`missing`](Finding::code) | the rule requires the field and it is absent, or a value is empty |
//! | [`bare_slug`](Finding::code) | the value is a bare name with no prefix, so nothing outside its own document can resolve it |
//! | [`dangling`](Finding::code) | the value does not classify as an identifier of this profile at all: an unregistered prefix, a malformed value, an undeclared role, a declaration |
//! | [`wrong_role`](Finding::code) | the value is an identifier, but its role is not one the rule permits |
//! | [`unresolved`](Finding::code) | the value is an identifier of a permitted role, and it is not among the targets the caller declared |
//!
//! `dangling` is the catch-all for "there is no identifier here", which the reference split between
//! `FORM` and its own refusal codes. The underlying refusal's [`code`](crate::Refusal::code) is not
//! thrown away: a caller that needs it classifies the value itself.
//!
//! # Order
//!
//! Findings come back sorted by field, then by value, then by code, and duplicates are collapsed.
//! Arrival order is not an input: a document that declares the same fields in another order, or the
//! same value twice, produces the same list.

use std::fmt;

use crate::classify::Classified;
use crate::grammar;
use crate::identifier::Identifier;
use crate::profile::Profile;

/// How serious a finding is. The rule declares it; the crate never decides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    /// The document is wrong.
    Error,
    /// The document is suspect, and a caller may choose to carry on.
    Warning,
}

impl Severity {
    /// The severity's stable name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
        }
    }

    /// Whether this severity is [`Severity::Error`].
    #[must_use]
    pub const fn is_error(self) -> bool {
        matches!(self, Self::Error)
    }
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A field that holds a reference, and the roles it may point at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrossReferenceRule {
    field: String,
    roles: Vec<String>,
    required: bool,
    severity: Severity,
}

impl CrossReferenceRule {
    /// A rule over `field`, permitting the declared roles.
    #[must_use]
    pub fn new(field: &str, roles: &[&str]) -> Self {
        Self {
            field: field.to_owned(),
            roles: roles.iter().map(|role| (*role).to_owned()).collect(),
            required: true,
            severity: Severity::Error,
        }
    }

    /// The field may be absent.
    #[must_use]
    pub fn optional(mut self) -> Self {
        self.required = false;
        self
    }

    /// Findings about this field are warnings.
    #[must_use]
    pub fn warning(mut self) -> Self {
        self.severity = Severity::Warning;
        self
    }

    /// The field this rule is about.
    #[must_use]
    pub fn field(&self) -> &str {
        &self.field
    }

    /// The roles this field may point at, sorted.
    #[must_use]
    pub fn roles(&self) -> &[String] {
        &self.roles
    }

    /// Whether the field must be present.
    #[must_use]
    pub const fn is_required(&self) -> bool {
        self.required
    }

    /// The severity its findings carry.
    #[must_use]
    pub const fn severity(&self) -> Severity {
        self.severity
    }

    /// Whether the rule permits a role.
    #[must_use]
    pub fn permits(&self, role: &str) -> bool {
        self.roles.iter().any(|permitted| permitted == role)
    }

    /// Sort the permitted roles, so a rule is canonical however it was declared.
    pub(crate) fn sort_roles(&mut self) {
        self.roles.sort();
    }
}

/// One field of a document, as the caller supplies it: typed values, not a parsed tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReferenceField {
    field: String,
    values: Vec<String>,
}

impl ReferenceField {
    /// The field's name, as the rule names it.
    #[must_use]
    pub fn field(&self) -> &str {
        &self.field
    }

    /// The values the field holds.
    #[must_use]
    pub fn values(&self) -> &[String] {
        &self.values
    }
}

/// The reference-bearing fields of one document.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ReferenceDoc {
    fields: Vec<ReferenceField>,
}

impl ReferenceDoc {
    /// A document with no fields.
    #[must_use]
    pub fn new() -> Self {
        Self { fields: Vec::new() }
    }

    /// Add a field, or add values to one already declared.
    #[must_use]
    pub fn with_field(mut self, field: &str, values: &[&str]) -> Self {
        self.push(field, values);
        self
    }

    /// Add a field in place.
    pub fn push(&mut self, field: &str, values: &[&str]) {
        match self
            .fields
            .iter_mut()
            .find(|entry| entry.field.as_str() == field)
        {
            Some(entry) => entry
                .values
                .extend(values.iter().map(|value| (*value).to_owned())),
            None => self.fields.push(ReferenceField {
                field: field.to_owned(),
                values: values.iter().map(|value| (*value).to_owned()).collect(),
            }),
        }
    }

    /// The fields this document declares.
    #[must_use]
    pub fn fields(&self) -> &[ReferenceField] {
        &self.fields
    }

    /// Every value the document holds for a field, in declaration order.
    fn values_of(&self, field: &str) -> Vec<&str> {
        self.fields
            .iter()
            .filter(|entry| entry.field.as_str() == field)
            .flat_map(|entry| entry.values.iter().map(String::as_str))
            .collect()
    }
}

/// One thing wrong with a cross-reference field.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Finding {
    field: String,
    value: String,
    code: &'static str,
    severity: Severity,
}

impl Finding {
    /// A stable code for this finding.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        self.code
    }

    /// The field the finding is about.
    #[must_use]
    pub fn field(&self) -> &str {
        &self.field
    }

    /// The value the finding is about, or the empty string when the field is absent.
    #[must_use]
    pub fn value(&self) -> &str {
        &self.value
    }

    /// The severity the rule declared.
    #[must_use]
    pub const fn severity(&self) -> Severity {
        self.severity
    }
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}: ", self.severity, self.field)?;
        match self.code {
            "missing" => f.write_str("a value is required and is absent or empty"),
            "bare_slug" => write!(
                f,
                "{:?} is a bare name with no prefix, so nothing outside this document can resolve \
                 it",
                self.value
            ),
            "dangling" => write!(
                f,
                "{:?} is not an identifier of this profile, so the reference goes nowhere",
                self.value
            ),
            "wrong_role" => write!(
                f,
                "{:?} points at an identifier whose role this field does not permit",
                self.value
            ),
            _ => write!(
                f,
                "{:?} names an identifier this document does not declare as a target",
                self.value
            ),
        }
    }
}

impl Profile {
    /// Check every declared cross-reference field against the rules this profile carries.
    ///
    /// Presence, shape and role are checked; whether the target exists is not, because no target set
    /// was supplied. Use [`check_references_against`](Profile::check_references_against) for that.
    #[must_use]
    pub fn check_references(&self, doc: &ReferenceDoc) -> Vec<Finding> {
        self.references(doc, None)
    }

    /// Check every declared cross-reference field, and resolve each reference against `targets`.
    ///
    /// A reference that classifies, carries a permitted role, and names no target is `unresolved`.
    /// An empty `targets` therefore reports every reference as unresolved, which is the fail-closed
    /// reading: a caller that has not collected its targets has not resolved anything.
    #[must_use]
    pub fn check_references_against(
        &self,
        doc: &ReferenceDoc,
        targets: &[Identifier],
    ) -> Vec<Finding> {
        self.references(doc, Some(targets))
    }

    /// The shared pass. `None` targets means "do not resolve".
    fn references(&self, doc: &ReferenceDoc, targets: Option<&[Identifier]>) -> Vec<Finding> {
        let mut findings: Vec<Finding> = Vec::new();
        for rule in self.rules() {
            let values = doc.values_of(rule.field());
            if values.is_empty() {
                if rule.is_required() {
                    findings.push(Finding {
                        field: rule.field().to_owned(),
                        value: String::new(),
                        code: "missing",
                        severity: rule.severity(),
                    });
                }
                continue;
            }
            for value in values {
                let code = if value.is_empty() {
                    // An empty string is not an identifier, whether or not the field is required.
                    "missing"
                } else {
                    match self.classify(value) {
                        Ok(Classified::Identifier(identifier)) => {
                            if !rule.permits(identifier.role().as_str()) {
                                "wrong_role"
                            } else if let Some(targets) = targets {
                                if targets.iter().any(|target| target == &identifier) {
                                    continue;
                                }
                                "unresolved"
                            } else {
                                continue;
                            }
                        }
                        Ok(Classified::Declaration(_)) => "dangling",
                        Err(_) => {
                            if grammar::is_bare_slug(value) {
                                "bare_slug"
                            } else {
                                "dangling"
                            }
                        }
                    }
                };
                findings.push(Finding {
                    field: rule.field().to_owned(),
                    value: value.to_owned(),
                    code,
                    severity: rule.severity(),
                });
            }
        }
        findings.sort();
        findings.dedup();
        findings
    }
}
