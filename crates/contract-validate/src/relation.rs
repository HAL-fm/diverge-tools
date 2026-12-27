//! The consistency layer: relations between fields, which no per-field spec can state.
//!
//! A relation names the fields it relates, so a violation is a finding that names both. Five kinds,
//! and each one is a sentence a reader can check against the document:
//!
//! | kind | what it states | violation |
//! |---|---|---|
//! | `equal` | the two fields hold the same value | `equal_mismatch` |
//! | `at-most` | the first is no greater than the second | `ordering_violated` |
//! | `member-of` | the first is one of the values the second lists | `membership_violated` |
//! | `one-of` | exactly one of the listed fields is declared | `one_of_conflict`, `one_of_absent` |
//! | `implies` | if the first holds a value, the second is declared and holds what it should | `implication_violated` |
//!
//! # An absent operand is counted, not skipped
//!
//! A relation is judged only when every field it names is present. An absent optional field is a
//! legitimate document, so an absent operand is not a finding - the structural layer is what
//! refuses a missing *required* field. But "the relation held" and "the relation never ran" are
//! different answers, and a report that could not judge a relation records its canonical form in
//! [`Report::unjudged`](crate::Report::unjudged) rather than returning the same silence.
//!
//! The one exception is `implies`, and it is the exception logic requires: a premise that is absent
//! does not hold, so the implication is satisfied vacuously and is counted as judged.
//!
//! # Two operands of the wrong type
//!
//! `at-most` orders integers and `member-of` reads text against a list of text. Given a text where
//! it needs an integer, a relation reports `ordering_not_comparable` or `membership_not_comparable`
//! instead of declining to judge: a document whose revision is the text `"7"` is a document whose
//! reader will be surprised, and a rule that quietly stops ordering is the fault this crate is
//! written against.
//!
//! Comparisons are typed and never coerced. The reference compared the text form of both sides, so
//! `"7"` and `7` agreed; here they do not, and the disagreement is a finding. See the crate docs.

use crate::Refusal;
use crate::finding::{Code, Finding};
use crate::value::{Value, path_problem};

/// A stated relation between fields of one document.
///
/// The variants are public so a caller can build a rule as a value. Nothing is judged until a
/// [`Validator`](crate::Validator) is built, and that construction is where an unusable relation is
/// refused. A relation read from data goes through [`Relation::parse`], which is the boundary at
/// which an unrecognised kind word is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Relation {
    /// The two fields hold the same value.
    Equal {
        /// The first field's path.
        left: String,
        /// The second field's path.
        right: String,
    },
    /// The first field is no greater than the second.
    AtMost {
        /// The field that must be the lesser.
        left: String,
        /// The field that must be the greater.
        right: String,
    },
    /// The first field's value is one of the entries of the second field's list.
    MemberOf {
        /// The field whose value is looked for.
        field: String,
        /// The field holding the list.
        within: String,
    },
    /// Exactly one of the listed fields is declared.
    OneOf {
        /// The fields, two or more.
        fields: Vec<String>,
    },
    /// If the first field holds a value, the second is declared and holds what it should.
    Implies {
        /// The field carrying the premise.
        if_field: String,
        /// The value that makes the premise hold.
        if_value: String,
        /// The field that must then be declared.
        then_field: String,
        /// The value it must then hold, when the relation names one.
        then_value: Option<String>,
    },
}

impl Relation {
    /// Every kind word this crate implements.
    ///
    /// A word outside this list is [`Refusal::UnknownRuleKind`]: the rule does not load, so it can
    /// never be a rule that silently does not fire.
    pub const KINDS: [&'static str; 5] = ["equal", "at-most", "member-of", "one-of", "implies"];

    /// The two fields hold the same value.
    #[must_use]
    pub fn equal(left: &str, right: &str) -> Self {
        Self::Equal {
            left: left.to_owned(),
            right: right.to_owned(),
        }
    }

    /// The first field is no greater than the second.
    #[must_use]
    pub fn at_most(left: &str, right: &str) -> Self {
        Self::AtMost {
            left: left.to_owned(),
            right: right.to_owned(),
        }
    }

    /// The first field's value is one of the entries of the second field's list.
    #[must_use]
    pub fn member_of(field: &str, within: &str) -> Self {
        Self::MemberOf {
            field: field.to_owned(),
            within: within.to_owned(),
        }
    }

    /// Exactly one of `fields` is declared.
    #[must_use]
    pub fn one_of(fields: &[&str]) -> Self {
        Self::OneOf {
            fields: fields.iter().map(|field| (*field).to_owned()).collect(),
        }
    }

    /// If `if_field` holds `if_value`, `then_field` is declared, and holds `then_value` when one is
    /// named.
    #[must_use]
    pub fn implies(
        if_field: &str,
        if_value: &str,
        then_field: &str,
        then_value: Option<&str>,
    ) -> Self {
        Self::Implies {
            if_field: if_field.to_owned(),
            if_value: if_value.to_owned(),
            then_field: then_field.to_owned(),
            then_value: then_value.map(str::to_owned),
        }
    }

    /// Read a rule from data: a kind word and its operands, in the order the kind declares them.
    ///
    /// This is the load boundary. `equal`, `at-most` and `member-of` take two field paths;
    /// `one-of` takes two or more; `implies` takes a field, a value, a field and an optional value.
    ///
    /// # Errors
    ///
    /// [`Refusal::UnknownRuleKind`] for any other kind word, including the schema-engine spellings
    /// (`allOf`, `oneOf`, `$ref`, `pattern`, `format`) and a miscased spelling of an implemented
    /// kind, and [`Refusal::MalformedRule`] when the operand count is not the one the kind declares.
    pub fn parse(kind: &str, operands: &[&str]) -> Result<Self, Refusal> {
        let malformed = |problem: &'static str| Refusal::MalformedRule {
            found: format!("{kind}({})", operands.join(", ")),
            problem,
        };
        match kind {
            "equal" if operands.len() == 2 => Ok(Self::equal(operands[0], operands[1])),
            "at-most" if operands.len() == 2 => Ok(Self::at_most(operands[0], operands[1])),
            "member-of" if operands.len() == 2 => Ok(Self::member_of(operands[0], operands[1])),
            "one-of" if operands.len() >= 2 => Ok(Self::OneOf {
                fields: operands
                    .iter()
                    .map(|operand| (*operand).to_owned())
                    .collect(),
            }),
            "implies" if operands.len() == 3 || operands.len() == 4 => Ok(Self::Implies {
                if_field: operands[0].to_owned(),
                if_value: operands[1].to_owned(),
                then_field: operands[2].to_owned(),
                then_value: operands.get(3).map(|value| (*value).to_owned()),
            }),
            "equal" | "at-most" | "member-of" => Err(malformed("it needs exactly two fields")),
            "one-of" => Err(malformed(
                "it needs at least two fields to say which one of them is declared",
            )),
            "implies" => Err(malformed(
                "it needs a field, a value and a field, and may name a value",
            )),
            _ => Err(Refusal::UnknownRuleKind {
                found: kind.to_owned(),
            }),
        }
    }

    /// The canonical text form, which is what an unjudged list records.
    ///
    /// It is a rendering of content and carries no index, so two rule lists that state the same
    /// relations render the same ids in any order.
    #[must_use]
    pub fn id(&self) -> String {
        match self {
            Self::Equal { left, right } => format!("equal({left}, {right})"),
            Self::AtMost { left, right } => format!("at-most({left}, {right})"),
            Self::MemberOf { field, within } => format!("member-of({field}, {within})"),
            Self::OneOf { fields } => format!("one-of({})", fields.join(", ")),
            Self::Implies {
                if_field,
                if_value,
                then_field,
                then_value,
            } => match then_value {
                Some(value) => {
                    format!("implies({if_field} = {if_value:?}, {then_field} = {value:?})")
                }
                None => format!("implies({if_field} = {if_value:?}, {then_field})"),
            },
        }
    }

    /// Every way this relation cannot be judged, so a load can refuse the least of them.
    pub(crate) fn faults(&self) -> Vec<Refusal> {
        let mut faults = Vec::new();
        match self {
            Self::Equal { left, right } => {
                paths_fault(self, &[left.as_str(), right.as_str()], &mut faults);
                distinct_fault(self, left, right, &mut faults);
            }
            Self::AtMost { left, right } => {
                paths_fault(self, &[left.as_str(), right.as_str()], &mut faults);
                distinct_fault(self, left, right, &mut faults);
            }
            Self::MemberOf { field, within } => {
                paths_fault(self, &[field.as_str(), within.as_str()], &mut faults);
                distinct_fault(self, field, within, &mut faults);
            }
            Self::OneOf { fields } => {
                if fields.len() < 2 {
                    faults.push(Refusal::MalformedRule {
                        found: self.id(),
                        problem: "it needs at least two fields to say which one of them is declared",
                    });
                }
                let paths: Vec<&str> = fields.iter().map(String::as_str).collect();
                paths_fault(self, &paths, &mut faults);
                let unique: std::collections::BTreeSet<&str> = paths.iter().copied().collect();
                if unique.len() != paths.len() {
                    faults.push(Refusal::MalformedRule {
                        found: self.id(),
                        problem: "one field is listed twice, so which one is declared is ambiguous",
                    });
                }
            }
            Self::Implies {
                if_field,
                if_value,
                then_field,
                then_value,
            } => {
                paths_fault(self, &[if_field.as_str(), then_field.as_str()], &mut faults);
                distinct_fault(self, if_field, then_field, &mut faults);
                if if_value.is_empty() {
                    faults.push(Refusal::MalformedRule {
                        found: self.id(),
                        problem: "the premise's value is empty, so it names no value to hold",
                    });
                }
                if then_value.as_ref().is_some_and(String::is_empty) {
                    faults.push(Refusal::MalformedRule {
                        found: self.id(),
                        problem: "the conclusion's value is empty, so it names no value to hold",
                    });
                }
            }
        }
        faults
    }

    /// Judge this relation against one document's body.
    pub(crate) fn check(
        &self,
        artifact: &str,
        body: &Value,
        out: &mut Vec<Finding>,
        unjudged: &mut Vec<String>,
    ) {
        match self {
            Self::Equal { left, right } => match (present(body, left), present(body, right)) {
                (Some(held), Some(other)) => {
                    if held != other {
                        out.push(finding(
                            artifact,
                            left,
                            Code::EqualMismatch,
                            format!(
                                "{left} is {} and {right} is {}, so the equality does not hold",
                                held.describe(),
                                other.describe()
                            ),
                            vec![left.clone(), right.clone()],
                        ));
                    }
                }
                _ => unjudged.push(self.id()),
            },
            Self::AtMost { left, right } => {
                let (Some(held), Some(other)) = (present(body, left), present(body, right)) else {
                    unjudged.push(self.id());
                    return;
                };
                match (held.as_integer(), other.as_integer()) {
                    (Some(low), Some(high)) => {
                        if low > high {
                            out.push(finding(
                                artifact,
                                left,
                                Code::OrderingViolated,
                                format!(
                                    "{left} is {low} and {right} is {high}; the rule allows {left} at most {right}"
                                ),
                                vec![left.clone(), right.clone()],
                            ));
                        }
                    }
                    _ => out.push(finding(
                        artifact,
                        left,
                        Code::OrderingNotComparable,
                        format!(
                            "the rule orders two integers, but {left} is {} and {right} is {}",
                            held.kind(),
                            other.kind()
                        ),
                        vec![left.clone(), right.clone()],
                    )),
                }
            }
            Self::MemberOf { field, within } => {
                let (Some(held), Some(list)) = (present(body, field), present(body, within)) else {
                    unjudged.push(self.id());
                    return;
                };
                let (Some(text), Some(items)) = (held.as_text(), list.as_list()) else {
                    out.push(finding(
                        artifact,
                        field,
                        Code::MembershipNotComparable,
                        format!(
                            "the rule looks a text up in a list, but {field} is {} and {within} is {}",
                            held.kind(),
                            list.kind()
                        ),
                        vec![field.clone(), within.clone()],
                    ));
                    return;
                };
                let mut members: Vec<&str> = Vec::with_capacity(items.len());
                for item in items {
                    match item.as_text() {
                        Some(member) => members.push(member),
                        None => {
                            out.push(finding(
                                artifact,
                                field,
                                Code::MembershipNotComparable,
                                format!(
                                    "the rule looks a text up in a list of text, but {within} carries a {}",
                                    item.kind()
                                ),
                                vec![field.clone(), within.clone()],
                            ));
                            return;
                        }
                    }
                }
                if !members.contains(&text) {
                    out.push(finding(
                        artifact,
                        field,
                        Code::MembershipViolated,
                        format!(
                            "{} is not a member of the list {within} declares: [{}]",
                            Value::text(text).describe(),
                            members.join(", ")
                        ),
                        vec![field.clone(), within.clone()],
                    ));
                }
            }
            Self::OneOf { fields } => {
                let declared: Vec<&String> = fields
                    .iter()
                    .filter(|field| present(body, field).is_some())
                    .collect();
                let names: Vec<String> = fields.clone();
                match declared.len() {
                    0 => out.push(finding(
                        artifact,
                        fields.first().map_or("root", String::as_str),
                        Code::OneOfAbsent,
                        format!(
                            "none of {} is declared; exactly one is required, and a field written as null declares nothing",
                            names.join(", ")
                        ),
                        names.clone(),
                    )),
                    1 => {}
                    _ => out.push(finding(
                        artifact,
                        fields.first().map_or("root", String::as_str),
                        Code::OneOfConflict,
                        format!(
                            "{} are all declared; exactly one is required",
                            declared
                                .iter()
                                .map(|field| field.as_str())
                                .collect::<Vec<_>>()
                                .join(", ")
                        ),
                        names.clone(),
                    )),
                }
            }
            Self::Implies {
                if_field,
                if_value,
                then_field,
                then_value,
            } => {
                let Some(premise) = present(body, if_field) else {
                    // The premise does not hold, so the implication is satisfied and judged.
                    return;
                };
                let Some(held) = premise.as_text() else {
                    out.push(finding(
                        artifact,
                        if_field,
                        Code::ImplicationNotComparable,
                        format!(
                            "the rule compares {if_field} to a text, but it is {}",
                            premise.kind()
                        ),
                        vec![if_field.clone(), then_field.clone()],
                    ));
                    return;
                };
                if held != if_value.as_str() {
                    return;
                }
                let fields = vec![if_field.clone(), then_field.clone()];
                let Some(conclusion) = present(body, then_field) else {
                    out.push(finding(
                        artifact,
                        if_field,
                        Code::ImplicationViolated,
                        format!(
                            "{if_field} is {if_value:?}, so {then_field} must be declared, and it is absent"
                        ),
                        fields,
                    ));
                    return;
                };
                if let Some(wanted) = then_value
                    && conclusion.as_text() != Some(wanted.as_str())
                {
                    out.push(finding(
                        artifact,
                        if_field,
                        Code::ImplicationViolated,
                        format!(
                            "{if_field} is {if_value:?}, so {then_field} must be {wanted:?}, and it is {}",
                            conclusion.describe()
                        ),
                        fields,
                    ));
                }
            }
        }
    }
}

/// A value that was written and is not null.
fn present<'a>(body: &'a Value, path: &str) -> Option<&'a Value> {
    body.get(path).filter(|value| value.present())
}

/// A relation and the fields it names, as a finding with both named.
fn finding(
    artifact: &str,
    location: &str,
    code: Code,
    detail: String,
    fields: Vec<String>,
) -> Finding {
    Finding::new(artifact, location, code, detail, fields)
}

/// Every path operand that is not a path.
fn paths_fault(relation: &Relation, paths: &[&str], faults: &mut Vec<Refusal>) {
    for path in paths {
        if let Some(problem) = path_problem(path) {
            faults.push(Refusal::MalformedRule {
                found: relation.id(),
                problem: problem_for(problem),
            });
        }
    }
}

/// Two operands that are the same field relate it to itself, which is not a relation.
fn distinct_fault(relation: &Relation, left: &str, right: &str, faults: &mut Vec<Refusal>) {
    if left == right {
        faults.push(Refusal::MalformedRule {
            found: relation.id(),
            problem: "both operands are the same field, so the relation is about nothing",
        });
    }
}

/// A path problem, reported as a rule problem.
fn problem_for(problem: &'static str) -> &'static str {
    match problem {
        "it is empty" => "an operand is empty, so it names no field",
        "it does not start with an ASCII letter" => {
            "an operand does not start with an ASCII letter"
        }
        "it carries a character outside ASCII letters, digits, '_' and '-'" => {
            "an operand carries a character outside ASCII letters, digits, '_' and '-'"
        }
        _ => "an operand is not a field path",
    }
}
