// The reference reconciler, copied from the reference implementation.
//
// Two edits, both in the package comment and named here: it cited the internal design note by repository
// and filename, which names the product the note lives in, and it carried that note's identifier. This
// repository is public, so both are neutral. Comments only — no code changed — and the port does not
// depend on either.

// Package reconcile drains a Matrix backflow overlay against git truth.
//
// The state shape and the rules are ratified in the design note that accompanies
// this reference. This package is the mechanism; it does not know which surface it
// is draining.
//
//	declared_state  — the git projection, the base, written only by projection
//	backflow_state  — a sparse overlay of in-flight changes
//
// A read resolves each key from backflow when present, else declared. A
// tombstone in backflow hides the key. The projection pass removes backflow
// keys git has confirmed. The TTL sweep removes whatever the projection never
// resolved. A removal that is a rejection emits an event; a confirmation does
// not.
package reconcile

import "time"

// State is the overlay: declared base plus sparse backflow.
type State struct {
	Declared map[string]string
	Backflow map[string]Entry
}

// Entry is one in-flight change. Delete marks a tombstone: the key is hidden
// from the resolved view until git confirms the removal. A tombstone must be
// explicit because absence means fall through to declared, not deletion.
type Entry struct {
	Value   string
	Delete  bool
	AddedAt time.Time
}

// Rejection is a backflow entry removed because it did not stick.
type Rejection struct {
	Key    string
	Value  string
	Delete bool
	Reason string // "unconfirmed" (TTL sweep) or "overwritten" (projection disagreed)
}

// Resolve returns the view a client reads: declared, overlaid by backflow,
// with tombstones removed.
func Resolve(s State) map[string]string {
	out := map[string]string{}
	for k, v := range s.Declared {
		out[k] = v
	}
	for k, e := range s.Backflow {
		if e.Delete {
			delete(out, k)
			continue
		}
		out[k] = e.Value
	}
	return out
}

// Project applies a fresh git projection. It replaces declared state, then
// removes every backflow entry git has confirmed:
//
//   - a value entry whose value now equals declared is confirmed
//   - a tombstone whose key is now absent from declared is confirmed
//
// Anything else stays in backflow for a later projection or the TTL sweep.
// Confirmed removals are not rejections — the resolved view is unchanged.
// A backflow entry whose key git set to a different value is a rejection.
func Project(s *State, declared map[string]string) []Rejection {
	s.Declared = declared
	var rejected []Rejection
	for k, e := range s.Backflow {
		confirmed := (!e.Delete && declared[k] == e.Value && has(declared, k)) ||
			(e.Delete && !has(declared, k))
		if confirmed {
			delete(s.Backflow, k)
			continue
		}
		if has(declared, k) && !e.Delete && declared[k] != e.Value {
			rejected = append(rejected, Rejection{k, e.Value, false, "overwritten"})
			delete(s.Backflow, k)
		}
	}
	return rejected
}

// Sweep drops backflow entries older than maxAge. Each dropped entry is a
// rejection — its confirmation never came. now and maxAge are passed in so the
// caller owns the clock and the threshold (the ratified rule is one hour,
// swept every thirty minutes).
func Sweep(s *State, now time.Time, maxAge time.Duration) []Rejection {
	var rejected []Rejection
	for k, e := range s.Backflow {
		if now.Sub(e.AddedAt) >= maxAge {
			rejected = append(rejected, Rejection{k, e.Value, e.Delete, "unconfirmed"})
			delete(s.Backflow, k)
		}
	}
	return rejected
}

func has(m map[string]string, k string) bool {
	_, ok := m[k]
	return ok
}
