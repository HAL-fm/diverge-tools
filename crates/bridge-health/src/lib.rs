//! Bridge health, adjudicated from measurements rather than assumed.
//!
//! A bridge is a hop between two things that have to keep talking. Whether it is well is a question
//! about measurements that were taken, never a question about configuration, intent, or the last
//! time anyone looked. This crate holds the adjudication: a [`Measurement`] and the thresholds that
//! judge it both arrive from the caller, and the answer is a verdict that carries the measurement it
//! came from.
//!
//! Three things it does:
//!
//! 1. **Adjudication.** [`Thresholds::adjudicate`] turns a measurement into
//!    [`Adjudication::Healthy`], [`Adjudication::Degraded`] or [`Adjudication::Offline`] from a
//!    declared latency threshold pair and a status code. A non-success status code cannot adjudicate
//!    to healthy, whatever its latency.
//! 2. **A synthetic roundtrip.** [`Measurement::loopback`] records a measurement a bridge made
//!    against itself, and it is judged by exactly the same code as any other measurement. See
//!    [what a loopback can and cannot establish](#what-a-loopback-can-and-cannot-establish).
//! 3. **A fleet report.** [`ProbeTable`] is the declared fleet: a table of bridges, each with its
//!    probe endpoint, its thresholds and its freshness window, supplied as data.
//!    [`ProbeTable::report`] answers over that table and a slice of measurements.
//!
//! # No defaults, and no ambient authority
//!
//! There is no threshold, no window, no endpoint and no hostname in this crate, and there is no
//! fallback for one that is missing. [`Thresholds::new`] and [`ProbeTable::new`] refuse rather than
//! fill in a value, and the whole crate is pure: no file, socket, environment variable, process or
//! clock is touched, and there is nothing in it that could touch one. This crate never probes
//! anything. A probe is a side effect, so it belongs to the caller; what arrives here is the
//! measurement the probe produced.
//!
//! # No clock
//!
//! Freshness is judged against an [`Instant`] the caller supplies, never against the system clock.
//! There is no `std::time` in the crate and no arithmetic against boot time, so a report is a
//! function of its inputs: replaying it at the instant it was recorded gives the same verdict, and
//! the same test runs unchanged under emulated aarch64.
//!
//! # The rule: what makes a bridge, and a fleet, healthy
//!
//! A single measurement is adjudicated like this, in this order:
//!
//! | the measurement | the verdict |
//! |---|---|
//! | status code outside `200..=299` | [`Level::Offline`], whatever the latency |
//! | latency at or above the offline threshold | [`Level::Offline`] |
//! | latency at or above the degrade threshold | [`Level::Degraded`] |
//! | latency below the degrade threshold | [`Level::Healthy`] |
//!
//! A bridge in the report is one of five states, and only the first is healthy:
//!
//! | the bridge's evidence | [`BridgeHealth`] | healthy |
//! |---|---|---|
//! | a fresh measurement adjudicated healthy | [`BridgeHealth::Healthy`] | yes |
//! | a fresh measurement adjudicated degraded | [`BridgeHealth::Degraded`] | no |
//! | a fresh measurement adjudicated offline | [`BridgeHealth::Offline`] | no |
//! | a measurement older than the window, or dated after the instant supplied | [`BridgeHealth::Stale`] | no |
//! | declared, with no measurement at all | [`BridgeHealth::Unmeasured`] | no |
//!
//! "Fresh" is decided first and alone: a stale measurement is not evidence about now, so it is
//! reported as stale no matter what it was adjudicated to, and the adjudication is carried beside it
//! as the last thing known. A measurement dated *after* the instant the caller supplied is also not
//! evidence: this crate does not assume the skew is small and does not round it away.
//!
//! The fleet is healthy only if **every** declared bridge has a fresh healthy measurement. One
//! degraded bridge, one offline bridge, one stale bridge and one unmeasured bridge each make the
//! fleet not healthy, and each is named by [`FleetReport::not_healthy`] instead of being skipped. A
//! report over a table that declares no bridges at all is not healthy either: an empty declaration is
//! not a fleet, and vacuous truth is not evidence.
//!
//! # Known and unknown bridges
//!
//! Two different absences, kept apart on purpose:
//!
//! - **Unmeasured** is a declared bridge with no measurement. It appears in [`FleetReport::entries`]
//!   as [`BridgeHealth::Unmeasured`], naming the bridge, so a caller that only looks at the entries
//!   still sees it.
//! - **Unknown** is a bridge that is not declared at all. A measurement about one cannot be
//!   adjudicated - there are no thresholds for it, and inventing them here is exactly the default
//!   this crate refuses to have - so it is never reported as healthy anywhere. It is also not
//!   dropped: [`FleetReport::undeclared`] carries it as an [`Unknown`], and a caller that treats the
//!   table as the fleet's membership gets to see that the two disagree.
//!
//! An unknown bridge is outside the fleet claim rather than a member found wanting: the claim is
//! "every *declared* bridge is freshly healthy", and a bridge with no declaration in it has no probe
//! endpoint to judge and no windows to apply. It is a configuration error, reported as one.
//!
//! # What a loopback can and cannot establish
//!
//! A loopback measurement is a synthetic roundtrip a bridge made against itself: it opens a path to
//! its own front door and measures how long the round trip took. It is a real measurement, so it is
//! adjudicated by the same thresholds and the same status rule as a probe from outside, and
//! [`Thresholds::adjudicate`] never looks at [`Origin`] at all.
//!
//! What it **can** establish:
//!
//! - the process is alive and accepting connections on the interface it bound;
//! - its own request path works end to end: framing, parsing, serialisation and the response it
//!   gives a caller it trusts;
//! - the latency of the local hop, which is a real floor under any wider measurement.
//!
//! What it **cannot** establish:
//!
//! - that a caller outside the host can reach it: the loop never crosses the network boundary a real
//!   caller crosses, so a firewall, a route, a DNS entry, a load balancer or a TLS terminator can be
//!   broken while the loopback stays green;
//! - that anything behind it is well: it does not touch the dependency the bridge exists to reach, so
//!   a bridge whose upstream is down answers its own loopback perfectly;
//! - that it is serving real traffic within its declared latency budget, because the local hop has no
//!   network in it and will be faster than any path that does;
//! - anything about another bridge, or about the fleet.
//!
//! So a healthy loopback is evidence about a process, not about a bridge as a service. The report
//! keeps the distinction visible rather than deciding it for the caller:
//! [`FleetReport::loopback_only`] names every bridge whose healthy verdict rests on loopback
//! evidence alone, and a caller whose claim is about reachability from outside can refuse those
//! bridges with one line while a caller whose claim is about liveness can accept them.
//!
//! # Refusal codes
//!
//! Every refusal carries a stable [`Refusal::code`]. A code that moves between releases is a routing
//! table that quietly stops working, so a new refusal gets a new code and none is renamed.
//!
//! | code | what happened |
//! |---|---|
//! | `malformed_bridge` | a bridge identifier that is empty, too long, not printable ASCII, or begins or ends with `/` |
//! | `malformed_endpoint` | an endpoint with no scheme, no host after it, whitespace, a control byte, or more than [`MAX_ENDPOINT_LEN`] bytes |
//! | `malformed_status` | a status code outside `100..=599`, so not a status code at all |
//! | `malformed_thresholds` | a zero threshold, or a degrade threshold that is not below the offline threshold |
//! | `duplicate_declaration` | two declarations for one bridge, so the thresholds and the window would be ambiguous |
//!
//! # Example
//!
//! ```
//! use bridge_health::{
//!     BridgeId, Declaration, Endpoint, FleetVerdict, Instant, Latency, Measurement, Origin,
//!     ProbeTable, Refusal, Status, Thresholds, Window,
//! };
//!
//! fn main() -> Result<(), Refusal> {
//!     let bridge = BridgeId::parse("payments-a")?;
//!     let endpoint = Endpoint::parse("tcp://bridge.internal:7001")?;
//!     // The thresholds are the caller's: 20ms is where a bridge starts to be slow, 200ms is where it
//!     // has stopped being usable. Nothing in this crate supplies either number.
//!     let thresholds = Thresholds::new(Latency::from_millis(20), Latency::from_millis(200))?;
//!     let table = ProbeTable::new(vec![Declaration::new(
//!         bridge.clone(),
//!         endpoint,
//!         thresholds,
//!         Window::from_secs(30),
//!     )])?;
//!
//!     let now = Instant::from_secs(1_700_000_000);
//!     let measured = Measurement::probe(
//!         bridge.clone(),
//!         Status::OK,
//!         Latency::from_millis(4),
//!         now.plus_secs(-2),
//!     );
//!
//!     // One measurement, adjudicated on its own.
//!     let verdict = thresholds.adjudicate(measured.clone());
//!     assert!(verdict.is_healthy());
//!     assert_eq!(verdict.measurement().origin(), Origin::Probe);
//!
//!     // The same measurement inside a report over the declared fleet.
//!     let report = table.report(&[measured], now);
//!     assert_eq!(report.verdict(), FleetVerdict::Healthy);
//!     assert!(report.undeclared().is_empty());
//!     Ok(())
//! }
//! ```

#![deny(missing_docs)]

use std::fmt;

pub mod freshness;
pub mod instant;
pub mod measurement;
pub mod report;
pub mod table;
pub mod thresholds;

pub use freshness::{Staleness, Window};
pub use instant::{Instant, NANOS_PER_SECOND};
pub use measurement::{Latency, Measurement, Origin, Status};
pub use report::{BridgeHealth, FleetReport, FleetVerdict, Unknown};
pub use table::{Declaration, Endpoint, MAX_ENDPOINT_LEN, ProbeTable};
pub use thresholds::{Adjudication, Level, Thresholds};

/// The longest bridge identifier this crate accepts.
pub const MAX_BRIDGE_LEN: usize = 128;

/// The identifier of one bridge.
///
/// Validated once, at the boundary, so that a declaration and every measurement about it are keyed by
/// something that can be a key: not empty, not whitespace, no control character, no non-ASCII byte,
/// no unbounded length. Compared byte for byte and never normalised - two identifiers that differ by
/// a case or a space are two bridges, because folding them together is how one bridge's measurement
/// answers for another.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BridgeId(String);

impl BridgeId {
    /// Read a bridge identifier, refusing anything that is not one.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedBridge`] naming the problem: empty, longer than [`MAX_BRIDGE_LEN`] bytes,
    /// a character that is not printable ASCII, or a leading or trailing `/`.
    pub fn parse(text: &str) -> Result<Self, Refusal> {
        let problem = if text.is_empty() {
            Some("the bridge identifier is empty")
        } else if text.len() > MAX_BRIDGE_LEN {
            Some("the bridge identifier is longer than 128 bytes")
        } else if !text.bytes().all(|byte| (0x21..=0x7e).contains(&byte)) {
            Some("the bridge identifier holds whitespace, a control character or a non-ASCII byte")
        } else if text.starts_with('/') || text.ends_with('/') {
            Some("the bridge identifier begins or ends with '/'")
        } else {
            None
        };
        match problem {
            Some(problem) => Err(Refusal::MalformedBridge {
                found: text.to_owned(),
                problem,
            }),
            None => Ok(Self(text.to_owned())),
        }
    }

    /// The identifier as it is spelled.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for BridgeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Why a declaration, a status code or an identifier was refused.
///
/// Every variant carries a stable [`code`](Self::code). A refusal is routed - alerted on, retried,
/// handed to whoever owns the configuration - and a code that moves between releases is a routing
/// table that silently stops working.
///
/// A refusal is not a verdict: it means nothing was adjudicated, so a caller has no health statement
/// either way. That is the honest outcome when a threshold table is unordered, an endpoint is not an
/// endpoint or two declarations claim one bridge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The bridge identifier was not an identifier.
    MalformedBridge {
        /// What arrived.
        found: String,
        /// What was wrong with it.
        problem: &'static str,
    },
    /// The endpoint was not an endpoint.
    MalformedEndpoint {
        /// What arrived.
        found: String,
        /// What was wrong with it.
        problem: &'static str,
    },
    /// The status code was not a status code.
    MalformedStatus {
        /// What arrived.
        found: u16,
    },
    /// The latency thresholds could not judge anything.
    MalformedThresholds {
        /// What was wrong with them.
        problem: &'static str,
    },
    /// Two declarations named one bridge.
    DuplicateDeclaration {
        /// The bridge that was declared twice.
        bridge: BridgeId,
    },
}

impl Refusal {
    /// A stable code for this refusal.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::MalformedBridge { .. } => "malformed_bridge",
            Self::MalformedEndpoint { .. } => "malformed_endpoint",
            Self::MalformedStatus { .. } => "malformed_status",
            Self::MalformedThresholds { .. } => "malformed_thresholds",
            Self::DuplicateDeclaration { .. } => "duplicate_declaration",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MalformedBridge { found, problem } => {
                write!(
                    f,
                    "bridge identifier {found:?} is not an identifier: {problem}"
                )
            }
            Self::MalformedEndpoint { found, problem } => {
                write!(f, "endpoint {found:?} is not an endpoint: {problem}")
            }
            Self::MalformedStatus { found } => write!(
                f,
                "status code {found} is outside 100..=599, so it is not a status code"
            ),
            Self::MalformedThresholds { problem } => {
                write!(f, "the latency thresholds cannot judge anything: {problem}")
            }
            Self::DuplicateDeclaration { bridge } => write!(
                f,
                "bridge {bridge} is declared twice, so its thresholds and window are ambiguous"
            ),
        }
    }
}

impl std::error::Error for Refusal {}
