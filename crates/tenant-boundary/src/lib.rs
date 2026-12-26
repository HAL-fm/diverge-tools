//! Fail-closed tenant scope validation.
//!
//! A tenant is described by four required values and a list of peers: the identity scope its
//! principals are authenticated in, the storage scope its records live under, the routing subdomain
//! it answers on, its own network identifier, and the peers it is authorized to reach. A
//! [`Declaration`] carries those as text; [`TenantContext::validate`] checks every one of them and
//! either returns a [`TenantContext`] - a value that cannot be constructed any other way - or a
//! [`Refusal`] with a stable [`code`](Refusal::code).
//!
//! ```
//! use tenant_boundary::{Declaration, Refusal, TenantContext};
//!
//! # fn main() -> Result<(), Refusal> {
//! let context = TenantContext::validate(
//!     &Declaration::new("alpha-corp", "tenants/alpha", "alpha-fleet", "net-alpha")
//!         .peering_with(&["net-shared-02", "net-shared-01"]),
//! )?;
//!
//! assert_eq!(context.tenant_id().to_string(), "alpha-corp::alpha-fleet");
//! assert_eq!(context.peers().to_string(), "[net-shared-01, net-shared-02]");
//! # Ok(())
//! # }
//! ```
//!
//! # The rules, in the order they run
//!
//! 1. **Realm.** The identity scope, against the identifier grammar.
//! 2. **Scope.** The storage scope, against the scope grammar: a slash-separated path of identifier
//!    segments.
//! 3. **Subdomain.** The routing subdomain, against the DNS label grammar.
//! 4. **Network.** The tenant's own network identifier, against the identifier grammar.
//! 5. **Peers.** Every declared peer, against the identifier grammar; then the set is deduplicated
//!    and ordered.
//! 6. **Self-peering.** The tenant's own network may not appear among its peers.
//!
//! Every value runs the same fault ladder before its grammar is applied, and the ladder is what makes
//! the refusals say something useful: blank, then control character, then non-ASCII, then path
//! traversal, then over the bound, then grammar. [`grammar`] is where the ladder and the three
//! patterns are documented.
//!
//! # Every refusal, and its code
//!
//! | code | when |
//! |---|---|
//! | [`blank_name`](Refusal::code) | a value carries nothing but ASCII space, or nothing at all |
//! | [`control_character`](Refusal::code) | a value carries an ASCII control character: NUL, a tab, a newline |
//! | [`non_ascii_name`](Refusal::code) | a value carries a non-ASCII character |
//! | [`path_traversal`](Refusal::code) | a value carries `..`, or a separator a single-segment field cannot hold |
//! | [`name_too_long`](Refusal::code) | a value is longer than its field's bound |
//! | [`invalid_grammar`](Refusal::code) | a value does not match its field's pattern |
//! | [`self_peering`](Refusal::code) | the tenant's own network is among its peers |
//! | [`cross_tenant`](Refusal::code) | two contexts disagree on the identity or storage scope |
//!
//! A refusal names the field it is about ([`Refusal::field`]) and quotes the refused text with escape
//! sequences, so a value that carries a newline cannot split the log line it is reported on.
//!
//! # Determinism, and how it is proved
//!
//! Every output of this crate is a function of the *set* of declared values and never of the order
//! they were declared in. Three places would otherwise leak order, and each has a stated rule:
//!
//! - **The peer list.** Deduplicated on the normalised identifier and ordered by it, so arrival order
//!   is not an input. `mesh-10` sorts before `mesh-2`: byte order, stated, not accidental.
//! - **The refusal, when several things are wrong.** Selection is by a fixed rule, not by what the
//!   loop met first: the earliest field in the rule order above, and within peers the faulty peer
//!   whose declared text sorts lowest. Two faulty peers, two faults, either order, one refusal.
//! - **Every rendering.** [`Peers`] renders sorted, [`TenantContext`] renders its sorted peer set, and
//!   [`Refusal::CrossTenant`] lists its differing boundaries in `realm`-then-`scope` order.
//!
//! `tests/determinism.rs` proves it rather than asserting it in prose: it enumerates every
//! permutation of a peer list (all twenty-four of four items), and every permutation of a list with
//! several faults, and asserts that the built context, its rendering, and the refusal are identical
//! across all of them - by value, by code, and by rendered text.
//!
//! # Stricter than the reference
//!
//! A port that quietly repairs its source is not a port, so each change is named here, and each has a
//! row in `tests/vectors/reference.json` that records **both** answers on one line - the reference's,
//! driven by running it, and this crate's. `// ported:` comments name the source tests the approved
//! paths come from.
//!
//! 1. **A control character is refused wherever it appears.** The reference's patterns are
//!    end-anchored, and an end anchor matches just before a final newline, so a realm of
//!    `"alpha-corp\n"` was accepted and stored with the newline in it. Its trim then removed a
//!    trailing tab or newline from a subdomain, a scope and a peer, so `"alpha-fleet\t"` was accepted
//!    as `alpha-fleet`. Both are [`control_character`](Refusal::code) here: a value whose bytes are not
//!    printable is not a name, and a validator that trims a control character out of one is guessing
//!    which name was meant.
//! 2. **Peers are ordered by identifier, not by arrival.** The reference kept the caller's order and
//!    deduplicated against what it had already kept, so one peer set rendered two ways depending on
//!    the list it came from. Sorted and deduplicated here, because a peer set is a set.
//! 3. **The fault reported for a bad peer list is chosen, not encountered.** The reference raised on
//!    the first faulty peer it iterated, so the same list in another order reported another fault.
//!    Here the faulty peer whose declared text sorts lowest is the one reported.
//! 4. **A peer identifier is bounded.** The reference declared no bound on a peer at all; here a peer
//!    is bounded at the identifier bound, like every other identifier. Unbounded text is not a
//!    boundary type.
//! 5. **A blank value and a control character are different faults.** Both were one exception class
//!    in the reference. A blank name and a name with a NUL in it are different mistakes and lead to
//!    different fixes, so they carry different codes.
//!
//! # Behaviour kept, quirks included
//!
//! These are the reference's, and are pinned by ported tests so a future change has to argue with
//! them:
//!
//! - **The cross-tenant assertion compares the identity scope and the storage scope only.** Two
//!   contexts with different routing subdomains - so, different
//!   [`tenant_id`](TenantContext::tenant_id) renderings - pass it, and so do two whose networks or
//!   peers differ. A caller that needs more than that compares the values it cares about; the
//!   assertion does not widen itself.
//! - **The storage scope is normalised slashes-first, spaces-second.** `"/tenants/alpha/"` becomes
//!   `tenants/alpha`, but `" /tenants/alpha "` keeps its leading slash, because the space strip runs
//!   after the slash strip and the slash is not at the edge of the declared text. It is refused
//!   rather than repaired.
//! - **The routing subdomain is lowercased; the scope and the realm are not.** DNS is
//!   case-insensitive and a path is not.
//! - **Peer text is trimmed of surrounding spaces; the four single values are not.**
//! - **A scope that is nothing but slashes fails the grammar rather than being called blank.** The
//!   fault is chosen from the declared text, and the declared text was not blank.
//! - **Length is measured on the declared text**, before normalisation, so a value padded past its
//!   bound cannot become legal by being trimmed.
//!
//! # Not ported, and why
//!
//! - **The free-form metadata bag.** It was an untyped, unbounded map that no rule in the boundary
//!   read. Carrying it would give ambient configuration a way back into a type whose whole point is
//!   that its values are declared and checked. A caller with tags or policy labels composes them
//!   beside the context.
//! - **The vendor path and URL builders.** The reference built request strings for the products it
//!   was written against. Those are a client's business, they name products, and a public crate
//!   carries neither. The scope this crate validates is the value a caller hands to their own client.
//! - **The exception classes.** Replaced by [`Refusal`], which carries a stable code and a field, so
//!   a consumer routes on a code instead of on an exception class name.
//!
//! # Purity
//!
//! This crate is pure logic. It reads no environment variable, opens no file, no socket and no
//! process, holds no clock, and contains no `unsafe`. Every input is an argument and every output is
//! a return value, which is what lets the same tests run under emulated `aarch64` with no network and
//! no fixtures. There are no panicking assertions in `src/`: a value that cannot be produced is a
//! [`Refusal`], never a default.

#![deny(missing_docs)]

pub mod context;
pub mod grammar;
pub mod identifier;
pub mod peers;
pub mod refusal;

pub use context::{Declaration, TenantContext};
pub use grammar::{
    Field, IDENTIFIER_MAX, IDENTIFIER_PATTERN, SCOPE_MAX, SCOPE_PATTERN, SUBDOMAIN_MAX,
    SUBDOMAIN_PATTERN,
};
pub use identifier::{Network, PeerNetwork, Realm, Scope, Subdomain, TenantId};
pub use peers::Peers;
pub use refusal::{Boundary, Refusal};
