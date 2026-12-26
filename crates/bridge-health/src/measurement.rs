//! What a measurement is: a status code, a latency, an instant, and where it came from.
//!
//! A [`Measurement`] is data. It arrives from a probe the caller ran, or from a synthetic roundtrip
//! a bridge ran against itself ([`Measurement::loopback`]); nothing in this crate produces one, and
//! nothing here reaches for a socket to check.

use std::fmt;

use crate::{BridgeId, Instant, Refusal};

/// A round trip, in microseconds.
///
/// Integer microseconds rather than a float: a latency is not approximate, and a comparison against a
/// threshold has to be reproducible. Zero is a real latency - a roundtrip on the same host can be
/// under a microsecond - so it is accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Latency {
    micros: u64,
}

impl Latency {
    /// A latency in microseconds.
    #[must_use]
    pub const fn from_micros(micros: u64) -> Self {
        Self { micros }
    }

    /// A latency in whole milliseconds, saturating at the top of the range.
    #[must_use]
    pub const fn from_millis(millis: u64) -> Self {
        Self {
            micros: millis.saturating_mul(1_000),
        }
    }

    /// The latency in microseconds.
    #[must_use]
    pub const fn micros(self) -> u64 {
        self.micros
    }

    /// The latency in whole milliseconds, truncated toward zero.
    #[must_use]
    pub const fn millis(self) -> u64 {
        self.micros / 1_000
    }
}

impl fmt::Display for Latency {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}us", self.micros)
    }
}

/// An HTTP-style status code, as the bridge answered with it.
///
/// Refused below 100 and above 599: a value outside that range is not a status code, and adjudicating
/// it would be adjudicating a number that means nothing. Only `200..=299` is a success.
///
/// The crate does not distinguish a 4xx from a 5xx, and does not treat a redirect as nearly a
/// success. A probe that did not get a success got no answer from the bridge it asked, and guessing
/// which non-success means "the bridge is fine, it just did not like the request" is how a broken
/// bridge keeps a green light.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Status(u16);

impl Status {
    /// `200 OK`, for a caller building a measurement it already knows the shape of.
    pub const OK: Self = Self(200);

    /// Read a status code, refusing a value that cannot be one.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedStatus`] when the code is below 100 or above 599.
    pub fn new(code: u16) -> Result<Self, Refusal> {
        if (100..=599).contains(&code) {
            Ok(Self(code))
        } else {
            Err(Refusal::MalformedStatus { found: code })
        }
    }

    /// The code as it arrived.
    #[must_use]
    pub const fn code(self) -> u16 {
        self.0
    }

    /// Whether this code is a success: `200..=299` and nothing else.
    #[must_use]
    pub const fn is_success(self) -> bool {
        self.0 >= 200 && self.0 <= 299
    }
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Who took the measurement.
///
/// This is recorded and reported; it is never a branch in the adjudication. [`Thresholds::adjudicate`]
/// judges a loopback and a probe by the same rule, and an origin that could change a verdict would be
/// a second, hidden threshold. See the crate docs for what a loopback measurement can and cannot
/// establish.
///
/// [`Thresholds::adjudicate`]: crate::Thresholds::adjudicate
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Origin {
    /// A probe the caller ran against a bridge's endpoint, from where the caller stands.
    Probe,
    /// A synthetic roundtrip a bridge made against itself.
    Loopback,
}

impl Origin {
    /// The origin's stable name: `"probe"` or `"loopback"`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Probe => "probe",
            Self::Loopback => "loopback",
        }
    }
}

impl fmt::Display for Origin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One measurement of one bridge: what it answered, how fast, when, and by whom.
///
/// The instant is carried verbatim. This crate does not read a clock, so `observed_at` is the
/// caller's statement of when the measurement was taken, and freshness is that instant compared
/// against the instant the report is judged at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Measurement {
    bridge: BridgeId,
    status: Status,
    latency: Latency,
    observed_at: Instant,
    origin: Origin,
}

impl Measurement {
    /// A measurement of an origin, of a bridge, at an instant.
    #[must_use]
    pub fn new(
        origin: Origin,
        bridge: BridgeId,
        status: Status,
        latency: Latency,
        observed_at: Instant,
    ) -> Self {
        Self {
            bridge,
            status,
            latency,
            observed_at,
            origin,
        }
    }

    /// A measurement a probe took against a bridge's declared endpoint.
    #[must_use]
    pub fn probe(bridge: BridgeId, status: Status, latency: Latency, observed_at: Instant) -> Self {
        Self::new(Origin::Probe, bridge, status, latency, observed_at)
    }

    /// A synthetic roundtrip a bridge made against itself.
    ///
    /// This is the record of a loopback: the bridge opened a path to its own front door, sent a
    /// request it would send a caller, and timed the round trip. It is a [`Measurement`] like any
    /// other and is adjudicated by the same rule; [`Origin::Loopback`] is what it says about itself,
    /// so a report can tell a process that answers itself from a bridge that serves its callers.
    #[must_use]
    pub fn loopback(
        bridge: BridgeId,
        status: Status,
        latency: Latency,
        observed_at: Instant,
    ) -> Self {
        Self::new(Origin::Loopback, bridge, status, latency, observed_at)
    }

    /// The bridge measured.
    #[must_use]
    pub fn bridge(&self) -> &BridgeId {
        &self.bridge
    }

    /// The status code the bridge answered with.
    #[must_use]
    pub const fn status(&self) -> Status {
        self.status
    }

    /// The round trip that was measured.
    #[must_use]
    pub const fn latency(&self) -> Latency {
        self.latency
    }

    /// The instant the measurement was taken, as the caller recorded it.
    #[must_use]
    pub const fn observed_at(&self) -> Instant {
        self.observed_at
    }

    /// Who took the measurement.
    #[must_use]
    pub const fn origin(&self) -> Origin {
        self.origin
    }
}

impl fmt::Display for Measurement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} from {} at {}: status {}, latency {}",
            self.bridge, self.origin, self.observed_at, self.status, self.latency
        )
    }
}
