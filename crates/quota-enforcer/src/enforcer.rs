//! The enforcer: a staleness bound, a tier table, and one comparison at a time.

use std::collections::BTreeMap;
use std::fmt;
use std::time::Duration;

use crate::time::Timestamp;
use crate::{Context, DEFAULT_MAX_STALENESS, Kind, Metric, Refusal, TierLimits, TierTable};

/// What a single reading's check produced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MetricCheck {
    /// Whether the reading is older than the bound. A stale reading is a refusal at the context level, but
    /// this layer reports the fact without raising it — the reference did the same, flagging the metric and
    /// letting the context decide.
    pub stale: bool,
}

impl Metric {
    /// Check one reading: shape, value, unit, then age.
    ///
    /// `kind` is the metric this reading claims to be. `None` means the key is one this crate does not
    /// enforce, so its unit cannot be checked against an expectation — but everything else still is.
    ///
    /// # Errors
    ///
    /// [`Refusal::MissingUnit`], [`Refusal::MissingAsOf`], [`Refusal::InvalidAsOf`],
    /// [`Refusal::InvalidValue`], or [`Refusal::UnitMismatch`]. Staleness is reported through
    /// [`MetricCheck::stale`], not as an error: the reference flagged it here and refused it one layer up.
    pub fn check(
        &self,
        name: &str,
        kind: Option<Kind>,
        max_staleness: Duration,
        now: Timestamp,
    ) -> Result<MetricCheck, Refusal> {
        if self.unit.is_empty() {
            return Err(Refusal::MissingUnit {
                metric: name.to_owned(),
            });
        }
        if self.as_of.is_empty() {
            return Err(Refusal::MissingAsOf {
                metric: name.to_owned(),
            });
        }
        let as_of =
            Timestamp::parse_rfc3339(&self.as_of).map_err(|error| Refusal::InvalidAsOf {
                metric: name.to_owned(),
                as_of: self.as_of.clone(),
                problem: error.problem(),
            })?;
        if !self.value.is_finite() || self.value < 0.0 {
            return Err(Refusal::InvalidValue {
                metric: name.to_owned(),
                value: render(self.value),
            });
        }
        if let Some(kind) = kind
            && self.unit != kind.unit()
        {
            return Err(Refusal::UnitMismatch {
                metric: name.to_owned(),
                expected: kind.unit(),
                found: self.unit.clone(),
            });
        }

        // Strictly greater: a reading exactly at the bound is fresh. A timestamp in the future has a
        // negative age and is therefore fresh too — clock skew is assumed small, and refusing it would
        // refuse every producer whose clock runs a little fast.
        let age = now.age_nanos(as_of);
        let bound = i128::try_from(max_staleness.as_nanos()).unwrap_or(i128::MAX);
        Ok(MetricCheck { stale: age > bound })
    }
}

/// Render a float the way a refusal wants to read it, including the non-finite values.
pub(crate) fn render(value: f64) -> String {
    if value.is_nan() {
        "NaN".to_owned()
    } else if value.is_infinite() {
        if value.is_sign_negative() {
            "-Inf".to_owned()
        } else {
            "Inf".to_owned()
        }
    } else {
        format!("{value}")
    }
}

/// Enforces tier caps on the hot path: a staleness bound and a tier table, both supplied.
pub struct Enforcer {
    max_staleness: Duration,
    tiers: TierTable,
}

impl Enforcer {
    /// Build an enforcer.
    ///
    /// A zero staleness bound becomes [`DEFAULT_MAX_STALENESS`], as it did in the reference; a negative
    /// bound is unrepresentable in [`Duration`], which is the type doing that work now.
    #[must_use]
    pub fn new(max_staleness: Duration, tiers: Option<TierTable>) -> Self {
        Self {
            max_staleness: if max_staleness.is_zero() {
                DEFAULT_MAX_STALENESS
            } else {
                max_staleness
            },
            tiers: tiers.unwrap_or_else(TierTable::baseline),
        }
    }

    /// The staleness bound this enforcer applies.
    #[must_use]
    pub fn max_staleness(&self) -> Duration {
        self.max_staleness
    }

    /// The tier table this enforcer reads.
    #[must_use]
    pub fn tiers(&self) -> &TierTable {
        &self.tiers
    }

    /// Validate a context: outage, then every reading's shape, value, unit and age.
    ///
    /// A `None` context is not an error — the reference treated "no quota context on this event" as "no
    /// quota decision to make", and that is a caller's choice to make rather than a typo to catch. An
    /// *unknown* context, which is how a producer reports an outage, is refused.
    ///
    /// # Errors
    ///
    /// [`Refusal::UnknownContext`] for an outage; otherwise the first reading that fails, in metric-name
    /// order. The reference iterated a hash map, so which of several bad readings surfaced was not
    /// reproducible; here it is.
    pub fn validate(&self, ctx: Option<&Context>, now: Timestamp) -> Result<(), Refusal> {
        let Some(ctx) = ctx else {
            return Ok(());
        };
        if ctx.unknown {
            return Err(Refusal::UnknownContext {
                tenant: ctx.tenant.clone(),
            });
        }
        for (name, metric) in &ctx.metrics {
            let kind = Kind::from_name(name);
            let check = metric.check(name, kind, self.max_staleness, now)?;
            if check.stale {
                return Err(Refusal::Stale {
                    metric: name.clone(),
                    as_of: metric.as_of.clone(),
                    max_staleness: self.max_staleness,
                });
            }
        }
        Ok(())
    }

    /// May this tenant hold `next_active` channels?
    ///
    /// A non-positive `next_active` means "no new channels; check what is already used", and the reading is
    /// then the total — as it was in the reference. A positive one is the total the caller is asking for,
    /// so no reading is needed.
    ///
    /// # Errors
    ///
    /// Any refusal from [`Enforcer::validate`], [`Refusal::MissingTelemetry`] when the total must come from
    /// a reading that is absent, [`Refusal::InvalidValue`] for a negative count, or
    /// [`Refusal::LimitExceeded`].
    pub fn evaluate_channels(
        &self,
        ctx: Option<&Context>,
        next_active: i64,
        now: Timestamp,
    ) -> Result<(), Refusal> {
        self.evaluate_count(ctx, Kind::Channels, next_active, now)
    }

    /// May this tenant hold `next_active` streams?
    ///
    /// The reference's tier table carried a stream cap that nothing enforced. This is that enforcement.
    ///
    /// # Errors
    ///
    /// As [`Enforcer::evaluate_channels`].
    pub fn evaluate_streams(
        &self,
        ctx: Option<&Context>,
        next_active: i64,
        now: Timestamp,
    ) -> Result<(), Refusal> {
        self.evaluate_count(ctx, Kind::Streams, next_active, now)
    }

    /// May this tenant store `added_bytes` more?
    ///
    /// # Errors
    ///
    /// Any refusal from [`Enforcer::validate`], [`Refusal::MissingTelemetry`] when the context carries no
    /// storage reading (a missing reading is not zero used bytes), [`Refusal::InvalidValue`] for a negative
    /// addition, or [`Refusal::LimitExceeded`].
    pub fn evaluate_storage(
        &self,
        ctx: Option<&Context>,
        added_bytes: i64,
        now: Timestamp,
    ) -> Result<(), Refusal> {
        let Some(ctx) = ctx else {
            return Ok(());
        };
        self.validate(Some(ctx), now)?;
        if added_bytes < 0 {
            return Err(Refusal::InvalidValue {
                metric: Kind::Storage.name().to_owned(),
                value: added_bytes.to_string(),
            });
        }
        let limits = self.limits_for(ctx)?;
        let kind = Kind::Storage;

        let Some(reading) = ctx.metrics.get(kind.name()) else {
            return Err(Refusal::MissingTelemetry {
                tenant: ctx.tenant.clone(),
                metric: kind.name().to_owned(),
            });
        };
        let total = reading.value + added_bytes as f64;
        if past_cap(total, limits.cap(kind)) {
            return Err(Refusal::LimitExceeded {
                tenant: ctx.tenant.clone(),
                tier: ctx.resolved_tier().to_owned(),
                metric: kind.name(),
                current: total,
                limit: limits.cap(kind),
                unit: kind.unit(),
            });
        }
        Ok(())
    }

    /// Evaluate an arbitrary metric against the tenant's cap.
    ///
    /// A metric name this crate does not enforce is not evaluated, and that silence is the reference's:
    /// its dispatcher returned successfully for any name it did not recognise, so a caller sending `tokens`
    /// got no decision. It is preserved rather than refused because the dispatcher is a convenience and its
    /// callers choose the name; [`Kind::from_name`] is the check a caller should make first. `streams` *is*
    /// enforced here, closing the one case where the reference's table carried a cap the dispatcher skipped.
    ///
    /// # Errors
    ///
    /// As the evaluator for the named metric.
    pub fn evaluate(
        &self,
        ctx: Option<&Context>,
        metric: &str,
        requested: f64,
        now: Timestamp,
    ) -> Result<(), Refusal> {
        match Kind::from_name(metric) {
            Some(Kind::Channels) => self.evaluate_channels(ctx, truncated(metric, requested)?, now),
            Some(Kind::Storage) => self.evaluate_storage(ctx, truncated(metric, requested)?, now),
            Some(Kind::Streams) => self.evaluate_streams(ctx, truncated(metric, requested)?, now),
            None => Ok(()),
        }
    }

    fn evaluate_count(
        &self,
        ctx: Option<&Context>,
        kind: Kind,
        next_active: i64,
        now: Timestamp,
    ) -> Result<(), Refusal> {
        let Some(ctx) = ctx else {
            return Ok(());
        };
        self.validate(Some(ctx), now)?;
        if next_active < 0 {
            return Err(Refusal::InvalidValue {
                metric: kind.name().to_owned(),
                value: next_active.to_string(),
            });
        }
        let limits = self.limits_for(ctx)?;

        let total = if next_active > 0 {
            next_active as f64
        } else {
            // "No new channels" means "look at what is held". Without a reading there is nothing to look
            // at, and the reference's answer — zero, which is under every cap — is how an absent reading
            // becomes an allowed request.
            let Some(reading) = ctx.metrics.get(kind.name()) else {
                return Err(Refusal::MissingTelemetry {
                    tenant: ctx.tenant.clone(),
                    metric: kind.name().to_owned(),
                });
            };
            reading.value
        };

        if past_cap(total, limits.cap(kind)) {
            return Err(Refusal::LimitExceeded {
                tenant: ctx.tenant.clone(),
                tier: ctx.resolved_tier().to_owned(),
                metric: kind.name(),
                current: total,
                limit: limits.cap(kind),
                unit: kind.unit(),
            });
        }
        Ok(())
    }

    fn limits_for(&self, ctx: &Context) -> Result<TierLimits, Refusal> {
        self.tiers
            .get(ctx.resolved_tier())
            .ok_or_else(|| Refusal::NoLimitsForTier {
                tier: ctx.resolved_tier().to_owned(),
            })
    }
}

impl fmt::Debug for Enforcer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Enforcer")
            .field("max_staleness", &self.max_staleness)
            .field("tiers", &self.tiers.names().collect::<Vec<_>>())
            .finish()
    }
}

/// The comparison the reference wrote as `int64(value) > limit`.
///
/// Truncation toward zero is kept, quirks and all: `1.9` channels against a cap of `1` truncates to `1` and
/// passes, and a total exactly equal to the cap passes. A port that compared the float would refuse the
/// first and be a different program; the quirk is pinned in the vectors.
fn past_cap(value: f64, limit: i64) -> bool {
    (value as i64) > limit
}

/// The reference cast a `float64` request with `int64(requested)`, so this does too — after refusing the
/// values where the cast means nothing.
fn truncated(metric: &str, requested: f64) -> Result<i64, Refusal> {
    if !requested.is_finite() || requested < 0.0 {
        return Err(Refusal::InvalidValue {
            metric: metric.to_owned(),
            value: render(requested),
        });
    }
    Ok(requested as i64)
}

/// A context's tier table entry, for callers that want to read caps without evaluating.
impl Context {
    /// The metric names this context carries, in order.
    pub fn metric_names(&self) -> impl Iterator<Item = &str> {
        self.metrics.keys().map(String::as_str)
    }

    /// Move every reading into a map keyed by the metric this crate enforces, dropping the ones it does
    /// not know. Useful for a caller that wants to see what was enforced.
    #[must_use]
    pub fn enforced(&self) -> BTreeMap<Kind, &Metric> {
        self.metrics
            .iter()
            .filter_map(|(name, metric)| Kind::from_name(name).map(|kind| (kind, metric)))
            .collect()
    }
}
