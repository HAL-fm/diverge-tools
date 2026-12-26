package quota

import (
	"errors"
	"fmt"
	"time"
)

var (
	ErrMissingUnit     = errors.New("metric validation failed: unit is required and cannot be empty")
	ErrMissingAsOf     = errors.New("metric validation failed: asOf timestamp is required")
	ErrInvalidAsOf     = errors.New("metric validation failed: asOf timestamp must be valid RFC3339")
	ErrUnknownContext  = errors.New("quota context is unknown: telemetry source outage (fail-closed)")
	ErrStaleContext    = errors.New("quota context is stale: measurement age exceeds staleness bound")
	ErrNoLimitsForTier = errors.New("no tier limits configured for requested tier")
)

// Standard Tier Names
const (
	TierFree       = "free"
	TierStarter    = "starter"
	TierPro        = "pro"
	TierEnterprise = "enterprise"
)

// Standard Metric Names
const (
	MetricChannels = "channels"
	MetricStorage  = "storage"
	MetricStreams  = "streams"
)

// ResourceMetric represents a unit-bound measurement sampled at a specific time (US-5.1).
type ResourceMetric struct {
	Value float64 `json:"value"`
	Unit  string  `json:"unit"` // e.g. "channels", "bytes", "streams", "tokens"
	AsOf  string  `json:"asOf"` // RFC3339 timestamp
	Stale bool    `json:"stale,omitempty"`
}

// Validate checks that the metric has an explicit unit and asOf timestamp,
// and flags staleness if older than maxStaleness (US-5.1, US-5.2).
func (m *ResourceMetric) Validate(maxStaleness time.Duration, now time.Time) error {
	if m.Unit == "" {
		return ErrMissingUnit
	}
	if m.AsOf == "" {
		return ErrMissingAsOf
	}
	t, err := time.Parse(time.RFC3339, m.AsOf)
	if err != nil {
		return fmt.Errorf("%w: %v", ErrInvalidAsOf, err)
	}
	if maxStaleness > 0 && now.Sub(t) > maxStaleness {
		m.Stale = true
	}
	return nil
}

// QuotaContext contains tenant resource utilization context on the hot path (US-5).
type QuotaContext struct {
	TenantID string                    `json:"tenantId"`
	Tier     string                    `json:"tier"`              // free, starter, pro, enterprise
	AsOf     string                    `json:"asOf"`              // Sampling timestamp
	Unknown  bool                      `json:"unknown,omitempty"` // True on telemetry outage (US-5.2)
	Stale    bool                      `json:"stale,omitempty"`   // True if any metric exceeds staleness bound
	Metrics  map[string]ResourceMetric `json:"metrics"`
}

// TierLimits defines threshold caps for a given service tier (US-5.3).
type TierLimits struct {
	MaxChannels int64 `json:"maxChannels"`
	MaxStorage  int64 `json:"maxStorageBytes"` // bytes
	MaxStreams  int64 `json:"maxStreams"`
}

// TierLimitError represents a typed refusal when an event exceeds tenant tier caps (US-5.3).
type TierLimitError struct {
	TenantID string  `json:"tenantId"`
	Tier     string  `json:"tier"`
	Metric   string  `json:"metric"`
	Current  float64 `json:"current"`
	Limit    float64 `json:"limit"`
	Unit     string  `json:"unit"`
}

func (e *TierLimitError) Error() string {
	return fmt.Sprintf("tier limit exceeded for tenant '%s' on tier '%s': metric '%s' current/requested %.0f exceeds limit %.0f %s",
		e.TenantID, e.Tier, e.Metric, e.Current, e.Limit, e.Unit)
}

// DefaultTiers provides standard baseline limits without database lookups.
var DefaultTiers = map[string]TierLimits{
	TierFree: {
		MaxChannels: 1,
		MaxStorage:  500 * 1024 * 1024, // 500 MB
		MaxStreams:  1,
	},
	TierStarter: {
		MaxChannels: 3,
		MaxStorage:  5 * 1024 * 1024 * 1024, // 5 GB
		MaxStreams:  3,
	},
	TierPro: {
		MaxChannels: 10,
		MaxStorage:  50 * 1024 * 1024 * 1024, // 50 GB
		MaxStreams:  10,
	},
	TierEnterprise: {
		MaxChannels: 100,
		MaxStorage:  1024 * 1024 * 1024 * 1024, // 1 TB
		MaxStreams:  100,
	},
}

// Enforcer evaluates tier limits directly from event context on the hot path (US-5.3).
type Enforcer interface {
	ValidateContext(ctx *QuotaContext, now time.Time) error
	EvaluateChannels(ctx *QuotaContext, nextActiveChannels int64, now time.Time) error
	EvaluateStorage(ctx *QuotaContext, addedSizeBytes int64, now time.Time) error
	Evaluate(ctx *QuotaContext, metricName string, requested float64, now time.Time) error
}

type enforcer struct {
	maxStaleness time.Duration
	tiers        map[string]TierLimits
}

// NewEnforcer creates a hot-path zero-lookup tier enforcer.
func NewEnforcer(maxStaleness time.Duration, tiers map[string]TierLimits) Enforcer {
	if maxStaleness <= 0 {
		maxStaleness = 5 * time.Minute
	}
	if tiers == nil {
		tiers = DefaultTiers
	}
	return &enforcer{
		maxStaleness: maxStaleness,
		tiers:        tiers,
	}
}

// ValidateContext validates the schema, units, and staleness of the QuotaContext.
// Fails closed if the context is marked Unknown or if any metric violates unit requirements.
func (e *enforcer) ValidateContext(ctx *QuotaContext, now time.Time) error {
	if ctx == nil {
		return nil
	}

	// US-5.2: A source outage yields unknown, never zero -> Fail-closed
	if ctx.Unknown {
		return fmt.Errorf("%w for tenant '%s'", ErrUnknownContext, ctx.TenantID)
	}

	if ctx.Metrics == nil {
		return nil
	}

	for name, metric := range ctx.Metrics {
		if err := metric.Validate(e.maxStaleness, now); err != nil {
			return fmt.Errorf("metric '%s': %w", name, err)
		}
		if metric.Stale {
			ctx.Stale = true
			// US-5.2: Values carry their asOf; a stale value is flagged, not silently used -> Fail-closed
			return fmt.Errorf("%w: metric '%s' asOf %s is stale (> %v)", ErrStaleContext, name, metric.AsOf, e.maxStaleness)
		}
		ctx.Metrics[name] = metric
	}

	return nil
}

// EvaluateChannels enforces maximum active channel limits for the tenant tier.
func (e *enforcer) EvaluateChannels(ctx *QuotaContext, nextActiveChannels int64, now time.Time) error {
	if ctx == nil {
		return nil
	}
	if err := e.ValidateContext(ctx, now); err != nil {
		return err
	}

	tier := ctx.Tier
	if tier == "" {
		tier = TierFree
	}
	limits, ok := e.tiers[tier]
	if !ok {
		return fmt.Errorf("%w: '%s'", ErrNoLimitsForTier, tier)
	}

	current := float64(nextActiveChannels)
	if chMetric, ok := ctx.Metrics[MetricChannels]; ok && nextActiveChannels <= 0 {
		current = chMetric.Value
	}

	if int64(current) > limits.MaxChannels {
		return &TierLimitError{
			TenantID: ctx.TenantID,
			Tier:     tier,
			Metric:   MetricChannels,
			Current:  current,
			Limit:    float64(limits.MaxChannels),
			Unit:     "channels",
		}
	}
	return nil
}

// EvaluateStorage enforces maximum storage limits for the tenant tier.
func (e *enforcer) EvaluateStorage(ctx *QuotaContext, addedSizeBytes int64, now time.Time) error {
	if ctx == nil {
		return nil
	}
	if err := e.ValidateContext(ctx, now); err != nil {
		return err
	}

	tier := ctx.Tier
	if tier == "" {
		tier = TierFree
	}
	limits, ok := e.tiers[tier]
	if !ok {
		return fmt.Errorf("%w: '%s'", ErrNoLimitsForTier, tier)
	}

	var currentStorage float64
	if stMetric, ok := ctx.Metrics[MetricStorage]; ok {
		currentStorage = stMetric.Value
	}
	total := currentStorage + float64(addedSizeBytes)

	if int64(total) > limits.MaxStorage {
		return &TierLimitError{
			TenantID: ctx.TenantID,
			Tier:     tier,
			Metric:   MetricStorage,
			Current:  total,
			Limit:    float64(limits.MaxStorage),
			Unit:     "bytes",
		}
	}
	return nil
}

// Evaluate handles arbitrary metric evaluation against tier thresholds.
func (e *enforcer) Evaluate(ctx *QuotaContext, metricName string, requested float64, now time.Time) error {
	switch metricName {
	case MetricChannels:
		return e.EvaluateChannels(ctx, int64(requested), now)
	case MetricStorage:
		return e.EvaluateStorage(ctx, int64(requested), now)
	default:
		return nil
	}
}
