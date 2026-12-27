//! Identifiers classified and validated by role, against a naming profile the caller supplies.
//!
//! An identifier is a prefix, an optional dialect, a role and an id: `diverge:store:a1`. This crate
//! splits one into those parts, or refuses it with exactly one typed reason. Which prefixes exist,
//! which dialects each admits, which roles exist and what a reference field may point at are
//! **profile data**, supplied by the caller as typed values. The crate ships one generic profile -
//! `diverge:<role>:<id>`, with the roles `store`, `reader` and `gate` - and knows nothing else.
//!
//! ```
//! use identifier_registry::{Classified, Identifier, Profile, Refusal};
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let profile = Profile::default_profile();
//! let classified = profile.classify("diverge:store:a1")?;
//! let identifier: &Identifier = match &classified {
//!     Classified::Identifier(identifier) => identifier,
//!     Classified::Declaration(_) => return Err("a declaration, not an identifier".into()),
//! };
//! assert_eq!(identifier.prefix().as_str(), "diverge:");
//! assert_eq!(identifier.dialect(), None);
//! assert_eq!(identifier.role().as_str(), "store");
//! assert_eq!(identifier.id().as_str(), "a1");
//! assert_eq!(identifier.to_string(), "diverge:store:a1");
//!
//! let refusal: Refusal = match profile.classify("diverge:audit:a1") {
//!     Err(refusal) => refusal,
//!     Ok(_) => return Err("expected a refusal".into()),
//! };
//! assert_eq!(refusal.code(), "unknown_role");
//! # Ok(())
//! # }
//! ```
//!
//! A profile that declares its own vocabulary is built once and validated as it is built:
//!
//! ```
//! use identifier_registry::{
//!     CrossReferenceRule, PrefixDecl, Profile, ProhibitedDecl, ReferenceDoc,
//! };
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let profile = Profile::builder()
//!     .prefix(PrefixDecl::new("lane:").dialects(&["cold", "warm"]))
//!     .prefix(PrefixDecl::new("dock:"))
//!     .role("store")
//!     .role("reader")
//!     .prohibit(ProhibitedDecl::new("legacy:", "retired scheme").replacing("dock:"))
//!     .rule(CrossReferenceRule::new("owner", &["store"]))
//!     .build()?;
//!
//! assert!(profile.classify("lane:cold:store:a1")?.identifier().is_some());
//! assert!(profile.classify("lane:hot:store:a1").is_err());
//!
//! let doc = ReferenceDoc::new().with_field("owner", &["dock:reader:b7"]);
//! let findings = profile.check_references(&doc);
//! assert_eq!(findings.len(), 1);
//! assert_eq!(findings[0].code(), "wrong_role");
//! # Ok(())
//! # }
//! ```
//!
//! # What this crate does not do
//!
//! It does not parse JSON and it does not evaluate a pattern. A profile arrives as typed data, and
//! the shape of a segment is fixed in [`Grammar`] rather than supplied as a regular expression, so
//! `[dependencies]` is empty and there is nothing in the crate that can read the environment, open a
//! socket, spawn a process, read a clock or panic. A caller with a registry in a file parses the file
//! with its own parser and hands the result here.
//!
//! # The parts
//!
//! | part | type | when it is present |
//! |---|---|---|
//! | prefix | [`Prefix`] | always: it is the root the identifier was minted under |
//! | dialect | [`Dialect`] | when the matched prefix declares a dialect vocabulary |
//! | role | [`Role`] | always: the profile must declare it |
//! | id | [`Id`] | always |
//!
//! A prefix that declares a dialect vocabulary makes the segment after it a dialect, and the two
//! segments after that the role and the id. A prefix that declares none makes the next segment the
//! role. The shape is decided by the prefix the profile matched, never by trying alternatives: one
//! token has one parse, and a profile that would give it two is refused at load.
//!
//! # Three outcomes, not two
//!
//! A token is an identifier ([`Classified::Identifier`]), a declaration ([`Classified::Declaration`]:
//! a bare prefix mention such as `diverge:`, or a namespace root such as `lane:cold`), or a refusal.
//! Keeping the middle outcome means a caller scanning prose does not have to treat the document's own
//! statement of its namespace as a malformed identifier.
//!
//! # Every refusal, and its code
//!
//! The order these are chosen in is stated on [`Refusal`], and it is proved by permuting a
//! multi-fault token in `tests/determinism.rs`.
//!
//! | code | when |
//! |---|---|
//! | [`empty`](Refusal::code) | the token is empty |
//! | [`control_character`](Refusal::code) | the token carries an ASCII control character |
//! | [`non_ascii`](Refusal::code) | the token carries a non-ASCII character |
//! | [`name_too_long`](Refusal::code) | the token exceeds [`Grammar::max_token_len`] |
//! | [`prohibited_prefix`](Refusal::code) | the token starts with a prefix the profile prohibits |
//! | [`unregistered_prefix`](Refusal::code) | no prefix in the profile matches, and registration comes before use |
//! | [`malformed`](Refusal::code) | a segment is empty, too long, has an illegal character, has the wrong first character, is missing, or is one too many |
//! | [`unknown_role`](Refusal::code) | the role segment is well formed and the profile does not declare it |
//! | [`unknown_dialect`](Refusal::code) | the dialect segment is well formed and the prefix does not declare it |
//!
//! # Every profile refusal, and its code
//!
//! A profile is validated when it is built. A profile that loaded is one whose every declaration can
//! be read one way.
//!
//! | code | when |
//! |---|---|
//! | [`no_prefixes`](ProfileRefusal::code) | nothing is registered, so nothing could be accepted |
//! | [`no_roles`](ProfileRefusal::code) | no role is declared, so every identifier would be refused |
//! | [`invalid_grammar`](ProfileRefusal::code) | the separator is not ASCII punctuation, or a bound is zero or inverted |
//! | [`invalid_estate`](ProfileRefusal::code) | the estate name is not `[a-z0-9][a-z0-9-]{0,30}` |
//! | [`empty_prefix`](ProfileRefusal::code) | a registered or prohibited prefix is empty |
//! | [`prefix_without_separator`](ProfileRefusal::code) | a prefix does not end with the separator, so its boundary is ambiguous |
//! | [`duplicate_prefix`](ProfileRefusal::code) | the same prefix is declared twice |
//! | [`ambiguous_prefix`](ProfileRefusal::code) | two prefixes overlap, or a registered and a prohibited prefix overlap |
//! | [`invalid_role_name`](ProfileRefusal::code) | a declared role is not a role segment |
//! | [`duplicate_role`](ProfileRefusal::code) | the same role is declared twice |
//! | [`empty_dialect`](ProfileRefusal::code) | a prefix declares a dialect with no name |
//! | [`invalid_dialect_name`](ProfileRefusal::code) | a declared dialect is not a name segment |
//! | [`duplicate_dialect`](ProfileRefusal::code) | the same dialect is declared twice under one prefix |
//! | [`empty_reason`](ProfileRefusal::code) | a prohibition carries no reason, so a refusal could not say why |
//! | [`empty_field`](ProfileRefusal::code) | a cross-reference rule names no field |
//! | [`empty_rule_roles`](ProfileRefusal::code) | a rule permits no role, so every value it saw would be a wrong role |
//! | [`unknown_rule_role`](ProfileRefusal::code) | a rule permits a role the profile does not declare |
//! | [`duplicate_rule`](ProfileRefusal::code) | two rules name the same field |
//!
//! # Cross-reference rules
//!
//! A rule names a field and the roles that field may point at, and the profile refuses a rule that
//! permits a role nobody declares. [`Profile::check_references`] reports presence, shape and role;
//! [`Profile::check_references_against`] also resolves each reference against the identifiers the
//! caller declares as targets. A field that holds a bare name nothing can resolve is `bare_slug`, a
//! value that is not an identifier of this profile at all is `dangling`, an identifier of the wrong
//! role is `wrong_role`, and a permitted identifier that names no target is `unresolved`. Findings
//! come back sorted by field, then value, then code, and duplicates are collapsed, so arrival order
//! is not an input.
//!
//! # Determinism
//!
//! Classification is a function of the token and the profile, and of nothing else: no clock, no
//! environment, no global state, no iteration over a hash map. Three properties are proved rather
//! than asserted:
//!
//! - **A profile's declared order is not an input.** Prefixes, roles, dialects, prohibitions and
//!   rules are sorted while the profile is built, and the refusal names the alphabetically first
//!   entry at fault. `tests/determinism.rs` builds every permutation of a profile's declarations and
//!   asserts one profile and one refusal message.
//! - **A multi-fault token reports the fault at the lowest position.** The same segments are permuted
//!   through the same slots and the reason is checked against the earliest faulty position each
//!   time.
//! - **A list of findings is sorted, not arrival-ordered.** The same document with its fields and
//!   values in another order produces an identical list, by value and by rendering.
//!
//! # What the port changed, and why
//!
//! Each change has a row in `tests/classify.rs` or `tests/references.rs` that pins the new answer.
//! The reference read `// ported:` citations name the source functions the kept behaviours come from.
//!
//! 1. **The reason is the leftmost fault, not the pattern failure.** The reference tested the whole
//!    token against a prefix's pattern and only then looked at the dialect, so a token whose dialect
//!    and role were both wrong reported the role, and a token whose role was wrong reported only
//!    "does not match the pattern". Here the segments are checked left to right, shape before
//!    vocabulary, so `unknown_dialect` and `unknown_role` are reported where the reference said
//!    `I6/PATTERN`, and the leftmost of two faults is the one reported.
//! 2. **A control character is refused wherever it appears.** The reference's patterns were end
//!    anchored, and Python's `$` matches before a trailing newline, so a token that ended with one
//!    was accepted. A value whose bytes are not printable is not a name, so it carries its own code.
//! 3. **A dialect vocabulary belongs to a prefix, not to one hardcoded root.** The reference
//!    compared the segment after one root it knew by name against a vocabulary registered for that
//!    root. Here any prefix may declare dialects, and the vocabulary is checked for every prefix that
//!    declares one. A profile that declares a vocabulary cannot be shadowed by a root the crate
//!    knows: it knows none.
//! 4. **A namespace root must name a declared dialect.** The reference reported any well-formed
//!    declaration pattern as a declaration, so `lane:unknown` declared a namespace under a dialect
//!    nobody had registered. Declaration is not an escape from registration, so an unknown dialect at
//!    the root is `unknown_dialect` here.
//! 5. **The profile is validated at load.** The reference read a registry and used it; a duplicate
//!    prefix, a duplicate role or an empty dialect produced answers that depended on entry order. Here
//!    each is a [`ProfileRefusal`], and an overlap between a registered and a prohibited prefix is
//!    refused rather than resolved by whichever check ran first.
//! 6. **An empty reference value is `missing` even when the field is optional.** The reference
//!    reported an empty element of a list field as a form failure, which points the reader at the
//!    syntax when the fix is to put a target there.
//!
//! # Behaviour kept
//!
//! - **Prohibited before unregistered.** A token with no registered prefix is checked against the
//!   prohibitions before it is called unregistered, so a prohibition can say why and what to use.
//! - **Longest prefix wins.** A nested prefix is matched before its parent, and the choice is
//!   deterministic because the profile was validated to have one parse per token.
//! - **A bare prefix, with or without its trailing separator, is a declaration.** `diverge:` and
//!   `diverge` both name the scheme rather than use it.
//! - **Nothing is normalised.** No trimming, no case folding, no percent-decoding: what classified is
//!   what renders.
//!
//! # Ported from
//!
//! - `// ported: scripts/validate_identifiers.py::Registry.classify`
//! - `// ported: scripts/validate_identifiers.py::Registry.dialect_error`
//! - `// ported: scripts/validate_identifiers.py::Registry.in_scope`
//! - `// ported: scripts/validate_identifiers.py::check_declared_fields`
//! - `// ported: orchestrator/hooks/identifier_gate.py::Registry.classify`

#![warn(missing_docs)]

mod classify;
mod grammar;
mod identifier;
mod profile;
mod reference;

pub use classify::{Classified, Declaration, Refusal};
pub use grammar::{Grammar, Kind};
pub use identifier::{Dialect, Id, Identifier, Prefix, Role};
pub use profile::{
    DEFAULT_ROLES, DEFAULT_ROOT, PrefixDecl, Profile, ProfileBuilder, ProfileRefusal, Prohibited,
    ProhibitedDecl,
};
pub use reference::{CrossReferenceRule, Finding, ReferenceDoc, ReferenceField, Severity};
