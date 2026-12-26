// The reference oracle for `crates/quota-enforcer`.
//
// `quota/quota.go` in this directory is the reference package, copied byte-for-byte. This program runs a
// fixed table of cases through it and prints the outcome of each as JSON, so the port can be graded
// against the code it was ported from rather than against expectations typed by hand.
//
// The clock is pinned: every case carries its own `now`, so nothing here depends on the wall clock.
//
//	go run . > ../../crates/quota-enforcer/tests/vectors/reference.json
package main

import (
	"encoding/json"
	"errors"
	"fmt"
	"math"
	"os"
	"time"

	"refquota/quota"
)

// now is the instant every case is evaluated at: 2026-01-01T00:00:00Z.
var now = time.Date(2026, 1, 1, 0, 0, 0, 0, time.UTC)

const (
	fiveMinutes = 5 * time.Minute
	fiveGB      = int64(5 * 1024 * 1024 * 1024)
)

func at(offset time.Duration) string {
	return now.Add(offset).Format(time.RFC3339)
}

// atNanos keeps the sub-second part: the reference formats with second precision, so a case that needs a
// fractional age has to say so itself.
func atNanos(offset time.Duration) string {
	return now.Add(offset).Format("2006-01-02T15:04:05.000000000Z07:00")
}

type outcome struct {
	Case    string         `json:"case"`
	Outcome string         `json:"outcome"` // "ok" or the refusal code
	Detail  map[string]any `json:"detail,omitempty"`
	Note    string         `json:"note,omitempty"`
}

func context(tenant, tier, asOf string, metrics map[string]quota.ResourceMetric) *quota.QuotaContext {
	return &quota.QuotaContext{TenantID: tenant, Tier: tier, AsOf: asOf, Metrics: metrics}
}

func metric(value float64, unit, asOf string) quota.ResourceMetric {
	return quota.ResourceMetric{Value: value, Unit: unit, AsOf: asOf}
}

// code maps a reference error to the stable name the port must produce. A nil error is "ok".
func code(err error) string {
	// The reference wraps its sentinels with fmt.Errorf("%w: ..."), so identity comparison is not enough.
	switch {
	case err == nil:
		return "ok"
	case errors.Is(err, quota.ErrMissingUnit):
		return "missing_unit"
	case errors.Is(err, quota.ErrMissingAsOf):
		return "missing_as_of"
	case errors.Is(err, quota.ErrInvalidAsOf):
		return "invalid_as_of"
	case errors.Is(err, quota.ErrUnknownContext):
		return "unknown_context"
	case errors.Is(err, quota.ErrStaleContext):
		return "stale_context"
	case errors.Is(err, quota.ErrNoLimitsForTier):
		return "no_limits_for_tier"
	}
	var limitErr *quota.TierLimitError
	if ok := asLimit(err, &limitErr); ok {
		return "tier_limit_exceeded"
	}
	return "other:" + err.Error()
}

func asLimit(err error, target **quota.TierLimitError) bool {
	if limitErr, ok := err.(*quota.TierLimitError); ok {
		*target = limitErr
		return true
	}
	return false
}

func detailOf(err error) map[string]any {
	var limitErr *quota.TierLimitError
	if !asLimit(err, &limitErr) {
		return nil
	}
	return map[string]any{
		"tenant": limitErr.TenantID,
		"tier":   limitErr.Tier,
		"metric": limitErr.Metric,
		"limit":  limitErr.Limit,
	}
}

func main() {
	enforcer := quota.NewEnforcer(fiveMinutes, nil)
	out := []outcome{}

	add := func(name string, err error, note string) {
		out = append(out, outcome{Case: name, Outcome: code(err), Detail: detailOf(err), Note: note})
	}

	// --- metric validation -------------------------------------------------
	fresh := context("tenant-1", quota.TierFree, at(0), map[string]quota.ResourceMetric{
		quota.MetricChannels: metric(1, "channels", at(0)),
	})
	add("valid_metric", enforcer.ValidateContext(fresh, now), "")

	add("missing_unit", enforcer.ValidateContext(context("tenant-1", quota.TierFree, at(0), map[string]quota.ResourceMetric{
		quota.MetricChannels: metric(1, "", at(0)),
	}), now), "")

	add("missing_as_of", enforcer.ValidateContext(context("tenant-1", quota.TierFree, at(0), map[string]quota.ResourceMetric{
		quota.MetricChannels: metric(1, "channels", ""),
	}), now), "")

	add("invalid_as_of", enforcer.ValidateContext(context("tenant-1", quota.TierFree, at(0), map[string]quota.ResourceMetric{
		quota.MetricChannels: metric(1, "channels", "not-a-timestamp"),
	}), now), "")

	// A unit that is not the metric's own: the reference checks only that it is non-empty.
	add("unit_mismatch", enforcer.ValidateContext(context("tenant-1", quota.TierFree, at(0), map[string]quota.ResourceMetric{
		quota.MetricChannels: metric(1, "tokens", at(0)),
	}), now), "the reference accepts any non-empty unit")

	// --- staleness boundaries ---------------------------------------------
	add("stale_metric", enforcer.ValidateContext(context("tenant-1", quota.TierFree, at(0), map[string]quota.ResourceMetric{
		quota.MetricChannels: metric(1, "channels", at(-10*time.Minute)),
	}), now), "")

	add("stale_at_exact_bound", enforcer.ValidateContext(context("tenant-1", quota.TierFree, at(0), map[string]quota.ResourceMetric{
		quota.MetricChannels: metric(1, "channels", at(-fiveMinutes)),
	}), now), "age == max_staleness is not stale: the comparison is strictly greater")

	add("stale_one_nanosecond_past", enforcer.ValidateContext(context("tenant-1", quota.TierFree, at(0), map[string]quota.ResourceMetric{
		quota.MetricChannels: metric(1, "channels", atNanos(-fiveMinutes-time.Nanosecond)),
	}), now), "one nanosecond past the bound is stale")

	add("future_timestamp", enforcer.ValidateContext(context("tenant-1", quota.TierFree, at(0), map[string]quota.ResourceMetric{
		quota.MetricChannels: metric(1, "channels", at(time.Hour)),
	}), now), "a timestamp in the future is never stale")

	// --- outage and missing telemetry -------------------------------------
	outage := context("tenant-1", quota.TierFree, at(0), map[string]quota.ResourceMetric{
		quota.MetricChannels: metric(0, "channels", at(0)),
	})
	outage.Unknown = true
	add("outage_unknown", enforcer.EvaluateChannels(outage, 1, now), "")

	add("nil_context", enforcer.ValidateContext(nil, now), "")
	add("nil_metrics", enforcer.ValidateContext(context("tenant-1", quota.TierFree, at(0), nil), now), "")

	// The reading is missing and the request is for "no new channels": the reference falls back to the
	// request (0) and passes.
	add("missing_reading_channels", enforcer.EvaluateChannels(context("tenant-1", quota.TierFree, at(0), nil), 0, now),
		"a missing reading reads as zero")
	add("missing_reading_storage", enforcer.EvaluateStorage(context("tenant-1", quota.TierStarter, at(0), nil), 1_000_000, now),
		"the reference reads a missing storage metric as zero, so any upload passes")

	// --- tier boundaries ---------------------------------------------------
	atBoundary := context("tenant-1", quota.TierFree, at(0), map[string]quota.ResourceMetric{
		quota.MetricChannels: metric(1, "channels", at(0)),
	})
	add("channels_at_cap", enforcer.EvaluateChannels(atBoundary, 1, now), "1 channel against a cap of 1 passes")
	add("channels_above_cap", enforcer.EvaluateChannels(atBoundary, 2, now), "")
	add("reading_truncated", enforcer.EvaluateChannels(context("tenant-1", quota.TierFree, at(0), map[string]quota.ResourceMetric{
		quota.MetricChannels: metric(1.9, "channels", at(0)),
	}), 0, now), "a reading of 1.9 truncates to 1 and passes a cap of 1")

	fractional := 1.9
	add("channels_fractional_1_9", enforcer.EvaluateChannels(atBoundary, int64(fractional), now),
		"the caller hands an int64, so 1.9 arrives as 1 and passes")
	add("channels_from_reading", enforcer.EvaluateChannels(context("tenant-1", quota.TierFree, at(0), map[string]quota.ResourceMetric{
		quota.MetricChannels: metric(5, "channels", at(0)),
	}), 0, now), "next <= 0 falls back to the stored reading, which is over the cap")

	storageNearCap := context("tenant-1", quota.TierStarter, at(0), map[string]quota.ResourceMetric{
		quota.MetricStorage: metric(float64(fiveGB-1000), "bytes", at(0)),
	})
	add("storage_under_cap", enforcer.EvaluateStorage(storageNearCap, 500, now), "")
	add("storage_over_cap", enforcer.EvaluateStorage(storageNearCap, 2000, now), "")

	storageAtCap := context("tenant-1", quota.TierStarter, at(0), map[string]quota.ResourceMetric{
		quota.MetricStorage: metric(float64(fiveGB), "bytes", at(0)),
	})
	add("storage_exactly_at_cap", enforcer.EvaluateStorage(storageAtCap, 0, now), "a total equal to the cap passes")

	add("unknown_tier", enforcer.EvaluateChannels(context("tenant-1", "platinum", at(0), map[string]quota.ResourceMetric{
		quota.MetricChannels: metric(1, "channels", at(0)),
	}), 1, now), "")

	add("empty_tier_is_free", enforcer.EvaluateChannels(context("tenant-1", "", at(0), map[string]quota.ResourceMetric{
		quota.MetricChannels: metric(1, "channels", at(0)),
	}), 2, now), "an empty tier falls back to free")

	// --- values the reference does not guard ------------------------------
	add("negative_reading", enforcer.EvaluateChannels(context("tenant-1", quota.TierFree, at(0), map[string]quota.ResourceMetric{
		quota.MetricChannels: metric(-5, "channels", at(0)),
	}), 0, now), "a negative reading is compared as a number and passes")
	add("negative_request", enforcer.EvaluateChannels(atBoundary, -3, now),
		"a negative request passes: it is below the cap")

	nanContext := context("tenant-1", quota.TierFree, at(0), map[string]quota.ResourceMetric{
		quota.MetricChannels: metric(math.NaN(), "channels", at(0)),
	})
	add("nan_reading", enforcer.EvaluateChannels(nanContext, 0, now),
		"int64(NaN) is 0 on this platform, so the comparison passes")

	infContext := context("tenant-1", quota.TierFree, at(0), map[string]quota.ResourceMetric{
		quota.MetricChannels: metric(math.Inf(1), "channels", at(0)),
	})
	add("infinite_reading", enforcer.EvaluateChannels(infContext, 0, now),
		"int64(+Inf) is undefined in Go; the reference does not check it")

	// --- the generic dispatcher -------------------------------------------
	add("evaluate_channels", enforcer.Evaluate(atBoundary, quota.MetricChannels, 2, now), "")
	add("evaluate_streams", enforcer.Evaluate(context("tenant-1", quota.TierFree, at(0), map[string]quota.ResourceMetric{
		quota.MetricStreams: metric(99, "streams", at(0)),
	}), quota.MetricStreams, 99, now), "the tier table has a stream cap but the dispatcher has no case for it")
	add("evaluate_unknown_metric", enforcer.Evaluate(atBoundary, "tokens", 1e9, now),
		"an unknown metric name is not evaluated at all")

	encoder := json.NewEncoder(os.Stdout)
	encoder.SetIndent("", "  ")
	if err := encoder.Encode(map[string]any{
		"now":  now.Format(time.RFC3339),
		"case_count": len(out),
		"cases": out,
	}); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}
