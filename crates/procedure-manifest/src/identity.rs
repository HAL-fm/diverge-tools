//! Identities derived from a declaration, and the encoding that makes them collision-free.
//!
//! # The rule, stated
//!
//! An identity is the canonical text of the declaration it names, not a digest of it:
//!
//! ```text
//! <kind>/v1/<count>:<len>:<bytes><len>:<bytes>...
//! ```
//!
//! `<kind>` is `procedure`, `step`, `child`, `lease` or `backflow`. The payload is a field list: the
//! number of fields in decimal, a colon, then for each field its length in bytes in decimal, a
//! colon, and exactly that many bytes. Reading left to right, every decision is made by the bytes
//! already read - a run of decimal digits ended by a colon gives the exact length of the field that
//! follows - so the text decodes without a delimiter, an escape character or lookahead, and one text
//! decodes to exactly one field list.
//!
//! The encoding is canonical as well as decodable. A number is written without a leading zero, every
//! field is printable ASCII with no space, and nothing follows the last field, so a declaration has
//! one text and not a family of them. Every field this crate puts in is a validated lowercase slug or
//! another identity, both of which already are printable ASCII without spaces, so the property holds
//! of the derivation rather than by hope; [`ProcedureIdentity::parse`] and its siblings enforce it on
//! the way back in, which is what makes a stored identity equal to the one this crate would derive.
//!
//! # Why that cannot collide
//!
//! Encoding is injective. The decoder reconstructs the field list from the text and is a left
//! inverse of the encoder, so two distinct field lists cannot encode to one text. Each kind derives
//! its fields from the whole of what it names:
//!
//! ```text
//! procedure  the procedure id, the number of steps, and per step in declared order:
//!              the step name, the number of pre-hooks and each role and name,
//!              the number of post-hooks and each role and name,
//!              the number of children and each child procedure id
//! step       the procedure identity, then the step's index in declared order
//! child      the step identity, the child's index, then the child procedure id
//! lease      the step identity, then the declared holder's token
//! backflow   the step identity, the reason code, then the stage and hook name of a refused hook
//! ```
//!
//! Every count is explicit, so the flat field list is a complete encoding of the tree and two
//! declarations that differ anywhere - an identifier, a name, a role, the stage a hook sits in, the
//! order of two steps - differ in at least one field, hence in the text, hence in the identity. Two
//! identities of different kinds cannot agree either, because the kind is the first thing in the
//! text and the prefix ends in a `/` that no kind contains.
//!
//! A digest of the same fields would have made the same derivation *probable* to be collision-free.
//! This one makes it true by construction, which is the difference between a property a reviewer can
//! check and one they have to trust.
//!
//! # What is not a field
//!
//! No clock reading, no counter, no random value and no ambient state. A step's index is a position
//! in the declaration and not a sequence number; a lease is derived from the step and the holder and
//! is never numbered per claim. So the same declaration always yields the same identities, on any
//! host, in any process, in any order, and a changed declaration always yields different ones.
//!
//! One consequence is stated rather than discovered: because a step identity includes the procedure
//! identity, and the procedure identity includes every step, editing any step of a procedure changes
//! the identity of every step in it. That is deliberate - an identity that survived an edit would
//! name a step that no declaration describes any more.

use std::fmt;

use crate::Refusal;

/// The version tag every identity of this crate carries.
///
/// Part of the text and not a comment, so an identity minted under a changed rule cannot be read as
/// one minted under this rule.
const VERSION: &str = "v1";

/// The canonical text of a declaration: `<kind>/v1/<field list>`.
///
/// Private on purpose. The four public kinds wrap it, so a step identity and a lease identity are
/// different types and cannot be passed for one another, while the encoding itself exists once.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct Identity(String);

impl Identity {
    /// The text.
    fn as_str(&self) -> &str {
        &self.0
    }

    /// Build an identity of `kind` from its fields.
    fn mint(kind: &str, fields: &[&str]) -> Self {
        let mut text = String::with_capacity(48);
        text.push_str(kind);
        text.push('/');
        text.push_str(VERSION);
        text.push('/');
        encode(&mut text, fields);
        Self(text)
    }

    /// Read a `kind` identity back, if `text` is one in canonical form.
    fn adopt(kind: &str, text: &str) -> Option<Self> {
        let prefix = format!("{kind}/{VERSION}/");
        let payload = text.strip_prefix(&prefix)?;
        if well_formed(payload) {
            Some(Self(text.to_owned()))
        } else {
            None
        }
    }
}

/// Write a field list: the field count, then each field's length and bytes.
fn encode(out: &mut String, fields: &[&str]) {
    out.push_str(&fields.len().to_string());
    out.push(':');
    for field in fields {
        out.push_str(&field.len().to_string());
        out.push(':');
        out.push_str(field);
    }
}

/// Whether `payload` decodes as a canonical field list with nothing left over.
fn well_formed(payload: &str) -> bool {
    let bytes = payload.as_bytes();
    let mut at = 0;
    let Some(fields) = read_number(bytes, &mut at) else {
        return false;
    };
    for _ in 0..fields {
        let Some(len) = read_number(bytes, &mut at) else {
            return false;
        };
        let Some(end) = at.checked_add(len) else {
            return false;
        };
        let Some(field) = bytes.get(at..end) else {
            return false;
        };
        if !field.iter().all(|byte| (0x21..=0x7e).contains(byte)) {
            return false;
        }
        at = end;
    }
    at == bytes.len()
}

/// Read one decimal number and its colon, refusing a leading zero and an overflowing value.
fn read_number(bytes: &[u8], at: &mut usize) -> Option<usize> {
    let start = *at;
    let mut value = 0usize;
    while let Some(&byte) = bytes.get(*at) {
        if !byte.is_ascii_digit() {
            break;
        }
        value = value
            .checked_mul(10)?
            .checked_add(usize::from(byte - b'0'))?;
        *at += 1;
    }
    let digits = *at - start;
    if digits == 0 {
        return None;
    }
    if digits > 1 && bytes[start] == b'0' {
        return None;
    }
    if bytes.get(*at) != Some(&b':') {
        return None;
    }
    *at += 1;
    Some(value)
}

/// Declare one public identity kind over [`Identity`].
///
/// The four kinds differ in nothing but the tag they mint under and the fields they are derived
/// from, so the reading, writing and formatting live here once instead of four times.
macro_rules! identity_kind {
    ($(#[$doc:meta])* $name:ident, $kind:literal) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(Identity);

        impl $name {
            /// The identity as written: `<kind>/v1/<field list>`.
            #[must_use]
            pub fn as_str(&self) -> &str {
                self.0.as_str()
            }

            /// Read one of these identities back from the text it was written as.
            ///
            /// # Errors
            ///
            /// [`Refusal::InvalidIdentity`] when the text is not this kind of identity in canonical
            /// form: a different kind, a number with a leading zero, a length that overruns the
            /// text, a field with a space or a non-ASCII byte, or bytes after the last field.
            pub fn parse(text: impl Into<String>) -> Result<Self, Refusal> {
                let text = text.into();
                match Identity::adopt($kind, &text) {
                    Some(inner) => Ok(Self(inner)),
                    None => Err(Refusal::InvalidIdentity { kind: $kind, text }),
                }
            }

            /// Derive an identity of this kind from its fields.
            pub(crate) fn derive(fields: &[&str]) -> Self {
                Self(Identity::mint($kind, fields))
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.0.as_str())
            }
        }
    };
}

identity_kind!(
    /// The identity of a whole procedure declaration.
    ///
    /// Derived from the declaration and from nothing else: the identifier, then every step with its
    /// name, its hooks in declared order and its children. See the [module docs](self) for the exact
    /// field list.
    ProcedureIdentity,
    "procedure"
);

identity_kind!(
    /// The identity of one step, within the declaration that declares it.
    ///
    /// Derived from the procedure identity and the step's position, so it names a step of a
    /// particular declaration rather than a name that might mean something else elsewhere.
    StepIdentity,
    "step"
);

identity_kind!(
    /// The identity of one child procedure a step invokes.
    ///
    /// Derived from the step identity, the child's position and the child procedure's name, so two
    /// invocations of one child from one step are two identities and one invocation from two steps
    /// is two as well.
    ChildIdentity,
    "child"
);

identity_kind!(
    /// The identity of one lease on one step, held by one declared holder.
    ///
    /// Derived from the step identity and the holder's token. There is no counter, so the same
    /// holder claiming the same step again derives the same lease: a second claim is visibly the
    /// same lease rather than a new one, which is what lets a lease store refuse it instead of
    /// handing out two.
    LeaseIdentity,
    "lease"
);

identity_kind!(
    /// The identity of one backflow entry: a step, a reason and the hook that refused, if any.
    ///
    /// The queue is keyed by this, so one shape of failure is one entry however many times it
    /// happens, and the drain order is this identity's byte order.
    BackflowIdentity,
    "backflow"
);

impl StepIdentity {
    /// The identity of the step declared at `index` in `procedure`.
    pub fn of(procedure: &ProcedureIdentity, index: usize) -> Self {
        Self::derive(&[procedure.as_str(), &index.to_string()])
    }
}

impl ChildIdentity {
    /// The identity of the child declared at `index` of `step`, invoking `procedure`.
    pub fn of(step: &StepIdentity, index: usize, procedure: &str) -> Self {
        Self::derive(&[step.as_str(), &index.to_string(), procedure])
    }
}

impl LeaseIdentity {
    /// The lease `holder` claims on `step`.
    ///
    /// Neither argument is checked here: a step identity was derived from a declaration, and the
    /// holder is checked by [`StepRef::lease`](crate::StepRef::lease), which is the door a caller
    /// uses. This function is the rule itself, exposed so the rule can be tested against it.
    pub fn of(step: &StepIdentity, holder: &str) -> Self {
        Self::derive(&[step.as_str(), holder])
    }
}

impl BackflowIdentity {
    /// The identity of an entry for `step` with `code`, refused by `hook` in `stage`, if any.
    ///
    /// A stage and a hook name are present together or not at all, and an absent pair is two empty
    /// fields rather than fewer fields, so the arity never varies and a body failure cannot encode
    /// as a hook refusal.
    pub fn of(step: &StepIdentity, code: &str, refusal: Option<(&str, &str)>) -> Self {
        let (stage, hook) = match refusal {
            Some((stage, hook)) => (stage, hook),
            None => ("", ""),
        };
        Self::derive(&[step.as_str(), code, stage, hook])
    }
}
