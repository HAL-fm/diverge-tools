//! Configuration rendering for three dialects, their drift gates, and one fallback resolver.
//!
//! Three surfaces describe one installation, and each is a projection of records rather than a file
//! somebody edited:
//!
//! - a **resolver configuration** ([`dns`]): per-view name-to-address records built from host records
//!   and alias intent;
//! - an **identity plane** ([`identity`]): a well-known JSON document and a zone fragment (one SRV
//!   record, one TXT record per identity) built from agent records joined to purpose records;
//! - a **proxy configuration** ([`proxy`]): static, routes and TLS documents built from a purpose
//!   record's ingress block and a deployment.
//!
//! Each surface has a gate ([`drift`], [`identity_drift`], [`proxy_drift`]) that renders from the
//! records - never from the live file - and compares the rendered surface with the live one: by
//! directive for the resolver, by document value for the proxy, by document value *and* DNS value
//! for the identity plane. The fourth thing here is the resolver ([`resolve`]) that answers an
//! identity name from DNS, then from the well-known document, then from the last-known-good cache,
//! naming the source of every answer.
//!
//! # The seam
//!
//! The crate takes parsed records, a parsed deployment, a [`Profile`], and whatever the caller read
//! or measured - live text, live documents, a DNS answer, a cache snapshot, the current instant. It
//! returns rendered text, rendered documents, a [`DriftReport`] with a typed [`Verdict`], and a
//! resolution result plus an optional cache entry. It has **no clock, no filesystem, no socket and
//! no subprocess**: nothing in this crate can load a file, query a resolver, fetch a document, store
//! a cache, validate syntax, install anything, reload a service, probe an endpoint or notify
//! anybody. Those stay with the caller, which is what lets the same tests run under qemu on arm64
//! with no network.
//!
//! Records arrive as typed structs ([`dns::HostRecord`], [`dns::AliasGroup`],
//! [`identity::AgentRecord`], [`identity::PurposeRecord`], [`proxy::Purpose`]) or, for a proxy's
//! static document, as a [`Value`]. Nothing here parses YAML: the reference did, and a renderer that
//! parses is a renderer that has to guess what a document meant.
//!
//! # Determinism
//!
//! Two renders of the same records, deployment and profile are byte-identical, whatever order the
//! records arrive in:
//!
//! - hosts are ordered by numeric address and then by id; identities by case-folded name;
//! - record directives are compared as a sorted multiset, structural directives in order;
//! - a name that would resolve to two addresses is refused rather than emitted twice;
//! - no field is joined with a delimiter it may contain: a key is 64 hexadecimal characters or a
//!   refused value, and a TXT value's fields are validated before they are joined with `; `;
//! - nothing reads a clock, so there is no timestamp to differ.
//!
//! # Zero dependencies
//!
//! No YAML crate, no DNS crate, no HTTP client, no base64 crate, no date-time crate, no async
//! runtime, and no other crate in this workspace. [`base64`] is about forty lines because publishing
//! one key does not justify a dependency tree; [`json`] is the reader and writer the well-known
//! document needs; [`yaml`] emits a fixed subset so a rendered proxy file is stable and re-parsable.
//!
//! # Refusals are typed
//!
//! Every refusal is an [`Error`] with a stable [`Error::code`]. The reference raised `SystemExit`,
//! `ValueError`, `KeyError`, `IndexError`, `AttributeError` or `TypeError` for these, and a caller
//! could only report the string. Every fact that does not stop a render is a [`Finding`] with its own
//! stable code.
//!
//! # The gotchas this crate decided, and why
//!
//! **1. Injection through a record field.** Every field that reaches an emitted line is validated:
//! no quote, whitespace, carriage return, line feed or `#` ([`Error::UnsafeField`]), and a name that
//! has to be a DNS name must parse as one ([`Error::InvalidName`]). The reference wrote fields
//! verbatim, so a host name could end its directive and begin another.
//!
//! **2. Silent collisions.** A duplicate host id, a second alias group for one host, and a name that
//! would resolve to two addresses in one view are refusals ([`Error::DuplicateHostId`],
//! [`Error::DuplicateAliasGroup`], [`Error::NameCollision`]); a repeated router, middleware, service
//! or certificate name is [`Error::DuplicateResource`]. Two things are findings instead, because
//! neither can change what a name resolves to: an alias group naming no host record
//! (`alias-unknown-host`) and one name emitted twice for the same address (`duplicate-name`).
//!
//! **3. Zone suffixes were compared as string endings.** [`text::under_zone`] compares labels, so a
//! declared zone of `fm.` no longer claims a name under `acme`.
//!
//! **4. A LAN name with no dot crashed the renderer.** It is now [`Error::LanNameWithoutZone`]: the
//! alias zone comes from the LAN name's own suffix, and a name without one has no zone to lend.
//!
//! **5. Address families were not checked.** An address is parsed strictly
//! ([`Error::InvalidAddress`]), a zone scope is refused ([`Error::ScopedAddress`]), IPv6 renders
//! `AAAA`, and the order is IPv4 first and then numerically, not by integer value across families.
//!
//! **6. Loose types were rendered.** A TTL, a port, a rate limit and a priority are typed; a negative
//! one is [`Error::NegativeNumber`] and an impossible one [`Error::OutOfRange`], so a string TTL or a
//! boolean "false" cannot reach a directive.
//!
//! **7. The LAN rule was a literal view name.** Which views are LAN-style is profile data
//! ([`profile::DnsProfile::lan_views`]). A view called `LAN` is an overlay view unless the profile
//! says otherwise, and a view called anything else is LAN-style if it does.
//!
//! **8. Trailing comments.** Only whole-line comments are ignored, and a trailing `#` on a directive
//! is drift. The crate's renderer never emits one, so it reached the file from somewhere else;
//! stripping it would need a quoting lexer for a format this crate does not otherwise parse, and a
//! lexer that disagreed with the resolver about quoting would report drift nobody can fix.
//!
//! **9. Key case was not normalised.** A key is lowercase hex at render and at resolution
//! ([`identity::IdentityEntry::key_hex`]), so one key has one text. The reference published the
//! record's spelling and answered in lowercase, so the two could disagree about one key.
//!
//! **10. A dotted identity name broke the DNS parse.** Identity names are single labels
//! ([`Error::InvalidIdentityName`]), and the gate recovers a name by removing the known suffix rather
//! than by taking the text before the first dot.
//!
//! **11. Joining TXT chunks kept a space inside the value.** The live side arrives as one logical
//! value per owner; [`identity_drift::join_chunks`] unquotes each chunk properly and concatenates
//! with nothing between them.
//!
//! **12. A repeated TXT field silently won.** [`Error::RepeatedTxtField`].
//!
//! **13. A DNS answer erased a richer cache entry.** The cache entry this crate plans keeps the
//! cached purpose and subject when a DNS answer does not carry them; the answer itself reports them
//! as absent, because DNS does not carry them.
//!
//! **14. A failed cache write discarded a good answer.** The answer is returned with an optional
//! cache entry ([`Resolution::cache_update`]); storing it, and reporting a store that refused, is the
//! caller's.
//!
//! **15. Documents were compared with Python equality.** Numbers compare by value across integer and
//! float forms; a string never equals a number ([`Value`]).
//!
//! **16. Byte output depended on the YAML emitter.** No YAML dependency, a fixed subset
//! ([`yaml::dump`]), and gates compare parsed documents. Byte equality with the reference's dump is
//! not claimed anywhere.
//!
//! **17. Malformed input raised untyped exceptions.** Every one is a coded [`Error`].
//!
//! **18. Apply, notify and probe are side effects.** The crate returns rendered files and a report;
//! the caller maps a verdict to an exit code, validates syntax, backs up, installs, reloads, probes,
//! updates DNS, mails and posts.
//!
//! **19. Vocabulary is deployment data.** Zones, view names, the LAN-style view names, header
//! comments, the version tag, service and suffix labels, planes, roles, fixed server lines, default
//! TTL, port and verbosity, and output paths all arrive in a [`Profile`] with neutral defaults that
//! name no product and no estate.
//!
//! # Example
//!
//! ```
//! use std::collections::BTreeMap;
//!
//! use config_render::{
//!     dns, dns_drift, DnsDeployment, HostRecord, Profile, Scope, ServerWiring, Verdict,
//! };
//!
//! fn main() -> Result<(), config_render::Error> {
//!     let mut addresses = BTreeMap::new();
//!     addresses.insert("lan".to_owned(), "192.0.2.10".to_owned());
//!     let mut scopes = BTreeMap::new();
//!     scopes.insert(
//!         "lan".to_owned(),
//!         Scope {
//!             publish: true,
//!             ptr: None,
//!         },
//!     );
//!     let host = HostRecord {
//!         id: "host-a".to_owned(),
//!         fqdn: "host-a.example.com".to_owned(),
//!         lan_name: Some("host-a.example.com".to_owned()),
//!         zone: "example.com".to_owned(),
//!         addresses,
//!         scopes,
//!     };
//!     let deployment = DnsDeployment {
//!         server: ServerWiring {
//!             interfaces: vec!["192.0.2.53".to_owned()],
//!             ..ServerWiring::default()
//!         },
//!         views: vec!["lan".to_owned()],
//!         local_zones: vec!["example.com".to_owned()],
//!         ..DnsDeployment::default()
//!     };
//!
//!     let render = dns::render(&deployment, &Profile::default(), &[host], &[])?;
//!     assert!(render.text.contains("local-data: \"host-a.example.com 300 IN A 192.0.2.10\""));
//!     assert!(render.findings.is_empty());
//!
//!     // The gate compares the surface it renders with the surface the caller read.
//!     let report = dns_drift(&render.text, &render.text);
//!     assert_eq!(report.verdict(), Verdict::InSync);
//!     let drift = dns_drift(&render.text.replace("192.0.2.10", "192.0.2.11"), &render.text);
//!     assert!(drift.is_drift());
//!     Ok(())
//! }
//! ```

#![deny(missing_docs)]

pub mod base64;
pub mod dns;
pub mod drift;
pub mod error;
pub mod identity;
pub mod identity_drift;
pub mod json;
pub mod profile;
pub mod proxy;
pub mod proxy_drift;
pub mod resolve;
pub mod text;
pub mod units;
pub mod value;
pub mod yaml;

pub use crate::dns::{
    AccessAction, AccessRule, Alias, AliasGroup, DnsDeployment, DnsRender, HostRecord, Scope,
    ServerWiring,
};
pub use crate::drift::{diff_text, directives, dns_drift, interfaces, split, unified_diff};
pub use crate::error::{DriftReport, Error, Finding, Surface, Verdict};
pub use crate::identity::{
    AgentRecord, IdentityDeployment, IdentityEntry, IdentityRender, PlaneEntry, PurposeRecord,
    TransportKey,
};
pub use crate::identity_drift::{
    Attempt, IdentityLive, diff_dns, diff_well_known, identity_drift, join_chunks,
    rendered_dns_snapshot,
};
pub use crate::profile::{DnsProfile, IdentityProfile, Profile, ProxyProfile};
pub use crate::proxy::{
    Certificate, HeaderRules, Ingress, MiddlewareKind, NamedMiddleware, ProxyDeployment,
    ProxyPaths, ProxyRender, Purpose, RenderedFile, Router, ServiceSpec, TlsSpec,
};
pub use crate::proxy_drift::{document_diff, proxy_drift, proxy_drift_of};
pub use crate::resolve::{
    Cache, CacheEntry, Provenance, Resolution, ResolveError, ResolveRequest, Source, key_to_hex,
    normalise_relay, parse_txt, resolve,
};
pub use crate::units::{Port, Ttl};
pub use crate::value::{Map, Number, Value};
