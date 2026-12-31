//! Tier enforcement on the hot path: a reading, an age, and a cap.
//!
//! A [`Context`] carries a tenant's tier and the readings that describe its current use. A [`Metric`] is one
//! reading: a value, the unit it is counted in, and the instant it was sampled. An [`Enforcer`] holds a
//! staleness bound and a tier table, and answers one question at a time — may this tenant hold this many
//! channels, this much storage, this many streams — by comparing a number against a cap.
//!
//! # What fails closed
//!
//! A reading that has no unit, no timestamp, an unreadable timestamp, a value that is negative or not a
//! number, or a unit that is not the one its metric is counted in is refused, not defaulted. A context
//! marked unknown (a telemetry outage) is refused: an outage must not read as zero usage. A reading older
//! than the staleness bound is refused. A tier the table does not know is refused. A limit decision that
//! needs a reading which is not there is refused — see below.
//!
//! # Where this is stricter than the reference
//!
//! The reference let four things through. Each is a `refusal` here, and each has a test that also records
//! what the reference did, so the divergence is a decision on the record rather than an accident:
//!
//! 1. **A unit that is not the metric's own.** The reference checked only that the unit was non-empty, so
//!    `{value: 1, unit: "tokens"}` counted as one channel.
//! 2. **A negative, NaN or infinite reading.** The reference compared it as a number: a negative reading
//!    passed every cap, and `int64(NaN)` is zero on the platform it ran on.
//! 3. **A missing reading.** The reference read a missing storage metric as zero bytes, so any upload
//!    passed for a tenant whose telemetry was merely absent.
//! 4. **A negative request.** A negative channel count is below every cap and therefore allowed.
//!
//! # What it keeps, quirks included
//!
//! A refusal should be reproducible, so every ported behaviour stays: the staleness comparison is strictly
//! greater (a reading exactly at the bound is fresh), a future timestamp is fresh (skew is assumed small),
//! an empty tier is `free`, `next_active <= 0` means "check the stored reading instead", storage is
//! `reading + added`, the cap comparison truncates toward zero (`1.9` channels against a cap of `1` passes),
//! and a total exactly equal to the cap passes. [`tests/vectors.rs`] pins each against the reference's own
//! output.
//!
//! Two behaviours worth naming rather than leaving to be discovered:
//!
//! - [`Enforcer::evaluate`] does nothing for a metric name it does not know. That silence is the
//!   reference's, kept because the dispatcher is a convenience whose callers choose the name —
//!   [`Kind::from_name`] is the check a caller should make first. It is a fail-open, and it is named as
//!   one rather than dressed up.
//! - `streams` **is** enforced here ([`Enforcer::evaluate_streams`]). The reference's tier table carried a
//!   stream cap that its dispatcher had no case for, so a tenant could hold any number of streams on any
//!   tier. Closing that gap is a deliberate divergence, recorded in the vectors.
//!
//! # No clock in this crate
//!
//! `now` is a parameter, exactly as it is in the reference. There is no call to the system clock anywhere
//! in this crate, so a test cannot flake on a second boundary and a replay can be evaluated at the instant
//! it was recorded.
//!
//! # Example
//!
//! ```
//! use std::time::Duration;
//!
//! use quota_enforcer::{Context, Enforcer, Metric, Refusal, TierLimits, TierTable, Timestamp};
//!
//! fn main() -> Result<(), Refusal> {
//!     let tiers = TierTable::new([(
//!         "starter",
//!         TierLimits {
//!             max_channels: 3,
//!             max_storage: 5_000,
//!             max_streams: 2,
//!         },
//!     )]);
//!     let enforcer = Enforcer::new(Duration::from_secs(300), Some(tiers));
//!
//!     // The reading and the instant it is judged at both come from the caller.
//!     let now = Timestamp::from_secs(1_800_000_000);
//!     let context = Context::new("alpha", "starter")
//!         .with("channels", Metric::new(2.0, "channels", "2027-01-15T08:00:00Z"));
//!
//!     assert!(enforcer.evaluate_channels(Some(&context), 3, now).is_ok());
//!
//!     // A total exactly at the cap passes; one more is a coded refusal.
//!     let over = enforcer.evaluate_channels(Some(&context), 4, now).expect_err("over the cap");
//!     assert_eq!(over.code(), "tier_limit_exceeded");
//!     assert!(over.is_limit_refusal());
//!
//!     // A unit that is not the metric's own is refused before any comparison happens.
//!     let wrong_unit = Context::new("alpha", "starter")
//!         .with("channels", Metric::new(1.0, "tokens", "2027-01-15T08:00:00Z"));
//!     let refused = enforcer
//!         .evaluate_channels(Some(&wrong_unit), 1, now)
//!         .expect_err("tokens are not channels");
//!     assert_eq!(refused.code(), "unit_mismatch");
//!     Ok(())
//! }
//! ```

#![deny(missing_docs)]

use std::collections::BTreeMap;
use std::fmt;
use std::time::Duration;

pub mod enforcer;
pub mod time;

pub use enforcer::{Enforcer, MetricCheck};
pub use time::{TimeError, Timestamp};

/// The default staleness bound, used when a caller passes zero. A negative bound is not expressible:
/// [`Duration`] cannot be negative, and a zero bound is the one value that means "use the default".
pub const DEFAULT_MAX_STALENESS: Duration = Duration::from_secs(300);

/// The tier an empty tier name falls back to.
pub const DEFAULT_TIER: &str = "free";

/// A metric this crate knows how to enforce.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    /// Active channels, counted in `channels`.
    Channels,
    /// Stored bytes, counted in `bytes`.
    Storage,
    /// Active streams, counted in `streams`.
    Streams,
}

impl Kind {
    /// The metric's name, as it appears as a key in a context.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Channels => "channels",
            Self::Storage => "storage",
            Self::Streams => "streams",
        }
    }

    /// The unit this metric is counted in.
    ///
    /// A reading whose unit is anything else is refused: `{value: 1, unit: "tokens"}` is not one channel,
    /// and a cap compared against it is a cap compared against nothing.
    #[must_use]
    pub const fn unit(self) -> &'static str {
        match self {
            Self::Channels => "channels",
            Self::Storage => "bytes",
            Self::Streams => "streams",
        }
    }

    /// The kind a context key names, if this crate enforces it.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "channels" => Some(Self::Channels),
            "storage" => Some(Self::Storage),
            "streams" => Some(Self::Streams),
            _ => None,
        }
    }
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// One unit-bound measurement, sampled at a known instant.
///
/// `unit` and `as_of` are kept as the text the producer sent, because "absent", "unreadable" and "readable
/// but wrong" are three different refusals and collapsing them into one loses the one that tells an
/// operator what to fix.
#[derive(Debug, Clone, PartialEq)]
pub struct Metric {
    /// The measured value.
    pub value: f64,
    /// The unit it is counted in.
    pub unit: String,
    /// When it was sampled, as RFC 3339.
    pub as_of: String,
}

impl Metric {
    /// A reading.
    #[must_use]
    pub fn new(value: f64, unit: impl Into<String>, as_of: impl Into<String>) -> Self {
        Self {
            value,
            unit: unit.into(),
            as_of: as_of.into(),
        }
    }
}

/// A tenant's tier and the readings that describe its use.
#[derive(Debug, Clone, PartialEq)]
pub struct Context {
    /// Whose context this is.
    pub tenant: String,
    /// The tier name; empty means [`DEFAULT_TIER`].
    pub tier: String,
    /// When the context was assembled, as RFC 3339. Informational: staleness is read from each metric.
    pub as_of: String,
    /// Set by the producer when its telemetry source is down. An outage is never zero usage.
    pub unknown: bool,
    /// The readings, keyed by metric name.
    pub metrics: BTreeMap<String, Metric>,
}

impl Context {
    /// A context with no readings.
    #[must_use]
    pub fn new(tenant: impl Into<String>, tier: impl Into<String>) -> Self {
        Self {
            tenant: tenant.into(),
            tier: tier.into(),
            as_of: String::new(),
            unknown: false,
            metrics: BTreeMap::new(),
        }
    }

    /// A context with one reading.
    #[must_use]
    pub fn with(mut self, name: impl Into<String>, metric: Metric) -> Self {
        self.metrics.insert(name.into(), metric);
        self
    }

    /// The tier this context is enforced against, with the empty name resolved.
    #[must_use]
    pub fn resolved_tier(&self) -> &str {
        if self.tier.is_empty() {
            DEFAULT_TIER
        } else {
            &self.tier
        }
    }
}

/// The caps one tier carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TierLimits {
    /// Active channels.
    pub max_channels: i64,
    /// Stored bytes.
    pub max_storage: i64,
    /// Active streams.
    pub max_streams: i64,
}

impl TierLimits {
    /// The cap for one metric.
    #[must_use]
    pub const fn cap(self, kind: Kind) -> i64 {
        match kind {
            Kind::Channels => self.max_channels,
            Kind::Storage => self.max_storage,
            Kind::Streams => self.max_streams,
        }
    }
}

/// The tiers an enforcer knows, supplied as data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TierTable {
    tiers: BTreeMap<String, TierLimits>,
}

impl TierTable {
    /// Build a table from a set of named tiers.
    #[must_use]
    pub fn new<I, N>(tiers: I) -> Self
    where
        I: IntoIterator<Item = (N, TierLimits)>,
        N: Into<String>,
    {
        Self {
            tiers: tiers
                .into_iter()
                .map(|(name, limits)| (name.into(), limits))
                .collect(),
        }
    }

    /// The four baseline tiers the reference shipped, so a deployment without a database behaves as it did.
    #[must_use]
    pub fn baseline() -> Self {
        Self::new([
            (
                "free",
                TierLimits {
                    max_channels: 1,
                    max_storage: 500 * 1024 * 1024,
                    max_streams: 1,
                },
            ),
            (
                "starter",
                TierLimits {
                    max_channels: 3,
                    max_storage: 5 * 1024 * 1024 * 1024,
                    max_streams: 3,
                },
            ),
            (
                "pro",
                TierLimits {
                    max_channels: 10,
                    max_storage: 50 * 1024 * 1024 * 1024,
                    max_streams: 10,
                },
            ),
            (
                "enterprise",
                TierLimits {
                    max_channels: 100,
                    max_storage: 1024 * 1024 * 1024 * 1024,
                    max_streams: 100,
                },
            ),
        ])
    }

    /// The caps for a tier, if the table has them.
    #[must_use]
    pub fn get(&self, tier: &str) -> Option<TierLimits> {
        self.tiers.get(tier).copied()
    }

    /// The tier names the table knows.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.tiers.keys().map(String::as_str)
    }
}

/// Why a request was refused.
///
/// Every variant carries a stable [`code`](Self::code), because a refusal is consumed by a caller that has
/// to route it: the reference's webhook answered a cap breach with one status and every other refusal with
/// another. [`is_limit_refusal`](Self::is_limit_refusal) is that distinction, stated once.
#[derive(Debug, Clone, PartialEq)]
pub enum Refusal {
    /// A reading has no unit.
    MissingUnit {
        /// The metric's key.
        metric: String,
    },
    /// A reading has no sampling instant.
    MissingAsOf {
        /// The metric's key.
        metric: String,
    },
    /// A reading's sampling instant is not RFC 3339.
    InvalidAsOf {
        /// The metric's key.
        metric: String,
        /// The text that was refused.
        as_of: String,
        /// What was wrong with it.
        problem: &'static str,
    },
    /// A reading is older than the staleness bound.
    Stale {
        /// The metric's key.
        metric: String,
        /// When it was sampled.
        as_of: String,
        /// The bound it crossed.
        max_staleness: Duration,
    },
    /// The producer's telemetry source is down.
    UnknownContext {
        /// The tenant whose context it is.
        tenant: String,
    },
    /// A limit decision needed a reading that was not there.
    MissingTelemetry {
        /// The tenant whose context it is.
        tenant: String,
        /// The metric that was needed.
        metric: String,
    },
    /// A value was negative, not a number, or infinite.
    InvalidValue {
        /// The metric's key, or the quantity that was requested.
        metric: String,
        /// What was refused, rendered so a not-a-number can be read.
        value: String,
    },
    /// A reading's unit is not the one its metric is counted in.
    UnitMismatch {
        /// The metric's key.
        metric: String,
        /// The unit it must carry.
        expected: &'static str,
        /// The unit it carried.
        found: String,
    },
    /// The tier table has no caps for the tenant's tier.
    NoLimitsForTier {
        /// The tier that was asked for.
        tier: String,
    },
    /// The request would take the tenant past its cap.
    LimitExceeded {
        /// The tenant.
        tenant: String,
        /// The tier enforced.
        tier: String,
        /// The metric.
        metric: &'static str,
        /// The total the request would reach.
        current: f64,
        /// The cap.
        limit: i64,
        /// The unit the cap counts.
        unit: &'static str,
    },
}

impl Refusal {
    /// A stable code for this refusal.
    ///
    /// These are the strings a consumer routes on and a log line carries. They do not change between
    /// versions of a minor release; a new refusal gets a new code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::MissingUnit { .. } => "missing_unit",
            Self::MissingAsOf { .. } => "missing_as_of",
            Self::InvalidAsOf { .. } => "invalid_as_of",
            Self::Stale { .. } => "stale_context",
            Self::UnknownContext { .. } => "unknown_context",
            Self::MissingTelemetry { .. } => "missing_telemetry",
            Self::InvalidValue { .. } => "invalid_value",
            Self::UnitMismatch { .. } => "unit_mismatch",
            Self::NoLimitsForTier { .. } => "no_limits_for_tier",
            Self::LimitExceeded { .. } => "tier_limit_exceeded",
        }
    }

    /// Whether this refusal is a cap breach rather than a refusal to decide.
    ///
    /// The reference's webhook sent a cap breach as "too many requests" with a details block naming the
    /// metric, the current total and the cap, and every other refusal as "unprocessable" with the message.
    /// This is that split, without the HTTP status.
    #[must_use]
    pub const fn is_limit_refusal(&self) -> bool {
        matches!(self, Self::LimitExceeded { .. })
    }

    /// The tenant this refusal is about, when it names one.
    #[must_use]
    pub fn tenant(&self) -> Option<&str> {
        match self {
            Self::UnknownContext { tenant }
            | Self::MissingTelemetry { tenant, .. }
            | Self::LimitExceeded { tenant, .. } => Some(tenant),
            _ => None,
        }
    }

    /// The metric this refusal is about, when it names one.
    #[must_use]
    pub fn metric(&self) -> Option<&str> {
        match self {
            Self::MissingUnit { metric }
            | Self::MissingAsOf { metric }
            | Self::InvalidAsOf { metric, .. }
            | Self::Stale { metric, .. }
            | Self::InvalidValue { metric, .. }
            | Self::UnitMismatch { metric, .. }
            | Self::MissingTelemetry { metric, .. } => Some(metric),
            Self::LimitExceeded { metric, .. } => Some(metric),
            Self::UnknownContext { .. } | Self::NoLimitsForTier { .. } => None,
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingUnit { metric } => {
                write!(f, "metric {metric:?}: unit is required and cannot be empty")
            }
            Self::MissingAsOf { metric } => {
                write!(f, "metric {metric:?}: asOf timestamp is required")
            }
            Self::InvalidAsOf {
                metric,
                as_of,
                problem,
            } => write!(
                f,
                "metric {metric:?}: asOf timestamp must be valid RFC 3339 ({as_of:?}: {problem})"
            ),
            Self::Stale {
                metric,
                as_of,
                max_staleness,
            } => write!(
                f,
                "quota context is stale: metric {metric:?} asOf {as_of} is older than \
                 {max_staleness:?}"
            ),
            Self::UnknownContext { tenant } => write!(
                f,
                "quota context is unknown for tenant {tenant:?}: telemetry source outage \
                 (fail-closed)"
            ),
            Self::MissingTelemetry { tenant, metric } => write!(
                f,
                "quota context for tenant {tenant:?} carries no {metric:?} reading, and the decision \
                 needs one (fail-closed)"
            ),
            Self::InvalidValue { metric, value } => write!(
                f,
                "metric {metric:?}: value {value} is not a finite, non-negative number"
            ),
            Self::UnitMismatch {
                metric,
                expected,
                found,
            } => write!(f, "metric {metric:?}: unit {found:?} is not {expected:?}"),
            Self::NoLimitsForTier { tier } => {
                write!(f, "no tier limits configured for requested tier {tier:?}")
            }
            Self::LimitExceeded {
                tenant,
                tier,
                metric,
                current,
                limit,
                unit,
            } => write!(
                f,
                "tier limit exceeded for tenant {tenant:?} on tier {tier:?}: metric {metric:?} \
                 current/requested {current:.0} exceeds limit {limit} {unit}"
            ),
        }
    }
}

impl std::error::Error for Refusal {}
