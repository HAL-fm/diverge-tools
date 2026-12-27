//! The claim a token carries, and the bytes its signature covers.
//!
//! A claim names a commission by its ledger identifier and states who the agent is and on whose
//! behalf it acts. It is signed, and the signature is what stops somebody editing the naming in
//! flight. It is **not** the authority: every term that decides anything is read from the ledger row
//! the claim names, never from this structure.
//!
//! # The signed bytes are the reference's, escape for escape
//!
//! The bytes are JSON with keys in sorted order and the compact separators `,` and `:`; the signature
//! field itself is not covered. Non-ASCII characters are written as lower-case `\uXXXX` escapes and a
//! character outside the basic plane becomes a UTF-16 surrogate pair, because the reference's
//! serializer escapes to ASCII by default.
//!
//! That single fact is why this crate does not use the workspace's `canonical-json`: that crate
//! writes UTF-8 for a non-ASCII string, so every signature the reference made over a claim naming an
//! agent with a non-ASCII character would fail to verify. The bytes pinned in
//! `tests/signature.rs` include the escaped form, and the crate keeps `canonical-json` out of its
//! dependency list for exactly this reason.
//!
//! ```text
//! reference: {"actor":"ag\u00e9nt","on_behalf_of":"p","uid":"c-002"}     55 ASCII bytes, signed
//! UTF-8:     the same document with the character written as itself     54 bytes, not signed
//! ```

use crate::{base64, keys::KeyRing, keys::SignatureScheme, seams::Verifier};

/// The signed naming of a commission.
///
/// `uid` is the ledger identifier the claim names. A token that spells the field `commission_id`
/// is the adapter's problem: the adapter maps it here, and a token with neither field is
/// [`Delegation::Unreadable`](crate::Delegation::Unreadable).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claim {
    /// The ledger identifier of the row the claim names.
    pub uid: String,
    /// The agent the commission was granted to.
    pub actor: String,
    /// The person who granted it.
    pub on_behalf_of: String,
    /// The acts the claim lists, when the token carried the field at all.
    ///
    /// The field is optional because the reference signs whatever keys the claim object had: a claim
    /// without an `actions` key signs bytes without one, and a claim with an empty list signs empty
    /// brackets. This crate never reads these acts for a decision; see
    /// [`CommissionRow::actions`](crate::CommissionRow::actions).
    pub actions: Option<Vec<String>>,
}

impl Claim {
    /// A claim naming a commission, with no `actions` field.
    pub fn new(
        uid: impl Into<String>,
        actor: impl Into<String>,
        on_behalf_of: impl Into<String>,
    ) -> Self {
        Self {
            uid: uid.into(),
            actor: actor.into(),
            on_behalf_of: on_behalf_of.into(),
            actions: None,
        }
    }

    /// Carry an `actions` list. An empty iterator is an empty list, which is signed as `[]` and is
    /// not the same bytes as an absent field.
    #[must_use]
    pub fn with_actions<I, S>(mut self, actions: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.actions = Some(actions.into_iter().map(Into::into).collect());
        self
    }

    /// The JSON text a signature covers: this claim without its signature.
    ///
    /// Keys are sorted (`actions`, `actor`, `on_behalf_of`, `uid`), separators are `,` and `:`, and
    /// every non-ASCII or control character is escaped, so the result is ASCII.
    #[must_use]
    pub fn signed_bytes(&self) -> String {
        let mut out = String::new();
        out.push('{');
        if let Some(actions) = &self.actions {
            out.push_str("\"actions\":[");
            for (index, action) in actions.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                escape_into(&mut out, action);
            }
            out.push_str("],");
        }
        out.push_str("\"actor\":");
        escape_into(&mut out, &self.actor);
        out.push_str(",\"on_behalf_of\":");
        escape_into(&mut out, &self.on_behalf_of);
        out.push_str(",\"uid\":");
        escape_into(&mut out, &self.uid);
        out.push('}');
        out
    }
}

/// Write one JSON string, escaped the way the reference's ASCII serializer escapes it.
fn escape_into(out: &mut String, text: &str) {
    out.push('"');
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\u{0c}' => out.push_str("\\f"),
            '\r' => out.push_str("\\r"),
            character if is_escaped(character) => {
                let code = u32::from(character);
                if code <= 0xffff {
                    push_escape(out, code);
                } else {
                    // Outside the basic plane: a surrogate pair, high then low.
                    let adjusted = code - 0x1_0000;
                    push_escape(out, 0xd800 + (adjusted >> 10));
                    push_escape(out, 0xdc00 + (adjusted & 0x3ff));
                }
            }
            character => out.push(character),
        }
    }
    out.push('"');
}

/// Whether a character is escaped rather than written as itself.
fn is_escaped(character: char) -> bool {
    let code = u32::from(character);
    code < 0x20 || code == 0x7f || code > 0x7f
}

/// Write `\uXXXX` with four lower-case hexadecimal digits.
fn push_escape(out: &mut String, code: u32) {
    use std::fmt::Write as _;
    // Writing into a `String` cannot fail; the ignored result is not a possible error path.
    let _ = write!(out, "\\u{code:04x}");
}

/// Checks a claim's signature against the keys a deployment honours.
///
/// The verifier is caller-supplied because there is no signature library in this workspace and this
/// crate will not add one. A caller with an Ed25519 implementation wraps it in [`Verifier`] and
/// hands the ring, the scheme and the verifier here once.
pub struct ClaimVerifier<'a> {
    ring: &'a KeyRing,
    scheme: &'a SignatureScheme,
    verifier: &'a dyn Verifier,
}

impl<'a> ClaimVerifier<'a> {
    /// Wire a key set, a wire scheme and a signature implementation together.
    #[must_use]
    pub const fn new(
        ring: &'a KeyRing,
        scheme: &'a SignatureScheme,
        verifier: &'a dyn Verifier,
    ) -> Self {
        Self {
            ring,
            scheme,
            verifier,
        }
    }

    /// Whether the signature covers exactly this claim under one of the honoured keys.
    ///
    /// Rotation is this loop: every key is tried, and any match is a pass. A wrong or missing scheme
    /// prefix, a body that is not canonical base64, an empty signature and an empty ring are all
    /// `false`, which the caller reports as `unsigned`.
    #[must_use]
    pub fn verify(&self, claim: &Claim, signature: &str) -> bool {
        let Some(body) = self.scheme.body(signature) else {
            return false;
        };
        let Some(raw) = base64::decode(body) else {
            return false;
        };
        if raw.is_empty() {
            return false;
        }
        let message = claim.signed_bytes();
        self.ring
            .keys()
            .iter()
            .any(|key| self.verifier.verify(key, message.as_bytes(), &raw))
    }
}

#[cfg(test)]
mod tests {
    use super::Claim;

    #[test]
    fn an_absent_actions_field_signs_without_one() {
        let claim = Claim::new("c-001", "agent-a", "person-p");
        assert_eq!(
            claim.signed_bytes(),
            "{\"actor\":\"agent-a\",\"on_behalf_of\":\"person-p\",\"uid\":\"c-001\"}"
        );
    }

    #[test]
    fn an_empty_actions_list_signs_empty_brackets() {
        let claim = Claim::new("c-001", "agent-a", "person-p").with_actions(Vec::<String>::new());
        assert_eq!(
            claim.signed_bytes(),
            "{\"actions\":[],\"actor\":\"agent-a\",\"on_behalf_of\":\"person-p\",\"uid\":\"c-001\"}"
        );
    }

    #[test]
    fn text_that_looks_like_json_is_escaped_not_interpolated() {
        let claim = Claim::new("c\"001", "agent\\a", "person\np");
        assert_eq!(
            claim.signed_bytes(),
            "{\"actor\":\"agent\\\\a\",\"on_behalf_of\":\"person\\np\",\"uid\":\"c\\\"001\"}"
        );
    }

    #[test]
    fn control_characters_take_the_reference_escapes() {
        let claim = Claim::new("c\u{0}\u{1f}", "agent\u{7f}", "p");
        assert_eq!(
            claim.signed_bytes(),
            "{\"actor\":\"agent\\u007f\",\"on_behalf_of\":\"p\",\"uid\":\"c\\u0000\\u001f\"}"
        );
    }

    #[test]
    fn a_character_outside_the_basic_plane_is_a_surrogate_pair() {
        let claim = Claim::new("c-003", "a\u{1f600}b", "p");
        assert_eq!(
            claim.signed_bytes(),
            "{\"actor\":\"a\\ud83d\\ude00b\",\"on_behalf_of\":\"p\",\"uid\":\"c-003\"}"
        );
    }
}
