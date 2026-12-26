// The reference oracle for `crates/state-overlay-reconcile`.
//
// `reference/reconcile.go` is the reference package, copied with one comment neutralised (named in that
// file's header). This program runs a fixed table of cases and prints the outcome of each as JSON, so the
// port is graded against the code it was ported from.
//
// The clock is pinned: every case carries its own `now`. Rejections are sorted by key, because the reference
// iterates a Go map and their order is not a property of the reference.
//
//	go run . > ../../crates/state-overlay-reconcile/tests/vectors/reference.json
package main

import (
	"encoding/json"
	"fmt"
	"os"
	"sort"
	"time"

	server "refreconcile/reference"
)

var now = time.Date(2026, 1, 1, 0, 0, 0, 0, time.UTC)

const hour = time.Hour

type outcome struct {
	Case       string            `json:"case"`
	Resolved   map[string]string `json:"resolved,omitempty"`
	Backflow   []string          `json:"backflow_after,omitempty"`
	Rejections []rejection       `json:"rejections,omitempty"`
	Note       string            `json:"note,omitempty"`
}

type rejection struct {
	Key    string `json:"key"`
	Value  string `json:"value,omitempty"`
	Delete bool   `json:"delete,omitempty"`
	Reason string `json:"reason"`
}

func toRejections(in []server.Rejection) []rejection {
	out := make([]rejection, 0, len(in))
	for _, r := range in {
		out = append(out, rejection{Key: r.Key, Value: r.Value, Delete: r.Delete, Reason: r.Reason})
	}
	sort.Slice(out, func(i, j int) bool { return out[i].Key < out[j].Key })
	return out
}

func backflowKeys(m map[string]server.Entry) []string {
	keys := make([]string, 0, len(m))
	for k := range m {
		keys = append(keys, k)
	}
	sort.Strings(keys)
	return keys
}

func value(v string) server.Entry {
	return server.Entry{Value: v, AddedAt: now}
}

func tombstone() server.Entry {
	return server.Entry{Delete: true, AddedAt: now}
}

func main() {
	cases := []outcome{}

	resolveCase := func(name string, s server.State, note string) {
		cases = append(cases, outcome{Case: name, Resolved: server.Resolve(s), Note: note})
	}

	projectCase := func(name string, s server.State, declared map[string]string, note string) {
		rejected := server.Project(&s, declared)
		cases = append(cases, outcome{
			Case:       name,
			Backflow:   backflowKeys(s.Backflow),
			Rejections: toRejections(rejected),
			Note:       note,
		})
	}

	sweepCase := func(name string, s server.State, at time.Time, maxAge time.Duration, note string) {
		rejected := server.Sweep(&s, at, maxAge)
		cases = append(cases, outcome{
			Case:       name,
			Backflow:   backflowKeys(s.Backflow),
			Rejections: toRejections(rejected),
			Note:       note,
		})
	}

	// --- resolve ----------------------------------------------------------
	resolveCase("resolve_overlays_backflow_on_declared", server.State{
		Declared: map[string]string{"a": "base", "b": "base"},
		Backflow: map[string]server.Entry{"b": value("in-flight")},
	}, "declared is the base, backflow wins where it is present")

	resolveCase("resolve_hides_a_tombstone", server.State{
		Declared: map[string]string{"a": "base", "b": "base"},
		Backflow: map[string]server.Entry{"b": tombstone()},
	}, "a tombstone hides the key rather than falling through to declared")

	resolveCase("resolve_keeps_unrelated_declared_keys", server.State{
		Declared: map[string]string{"a": "base", "b": "base", "c": "base"},
		Backflow: map[string]server.Entry{"b": value("in-flight"), "c": tombstone()},
	}, "a sparse overlay touches only the keys it names")

	resolveCase("resolve_adds_a_key_declared_does_not_have", server.State{
		Declared: map[string]string{"a": "base"},
		Backflow: map[string]server.Entry{"new": value("in-flight")},
	}, "")

	resolveCase("resolve_hides_a_tombstone_for_an_absent_key", server.State{
		Declared: map[string]string{"a": "base"},
		Backflow: map[string]server.Entry{"gone": tombstone()},
	}, "")

	resolveCase("resolve_with_empty_overlay_is_declared", server.State{
		Declared: map[string]string{"a": "base"},
		Backflow: map[string]server.Entry{},
	}, "an empty overlay means nothing is in flight")

	// --- project ----------------------------------------------------------
	projectCase("project_confirms_a_matching_value", server.State{
		Backflow: map[string]server.Entry{"a": value("v")},
	}, map[string]string{"a": "v"},
		"a confirmation is not a rejection: the resolved view is unchanged")

	projectCase("project_confirms_a_tombstone_when_the_key_is_gone", server.State{
		Backflow: map[string]server.Entry{"a": tombstone()},
	}, map[string]string{"b": "kept"}, "")

	projectCase("project_rejects_a_value_overwritten", server.State{
		Backflow: map[string]server.Entry{"a": value("in-flight")},
	}, map[string]string{"a": "different"},
		"the overlay did not stick, and it is reported")

	projectCase("project_leaves_an_unconfirmed_value", server.State{
		Backflow: map[string]server.Entry{"a": value("pending")},
	}, map[string]string{"b": "unrelated"},
		"neither confirmed nor rejected: git has not said anything about it")

	projectCase("project_leaves_a_value_when_declared_is_empty", server.State{
		Backflow: map[string]server.Entry{"a": value("pending")},
	}, map[string]string{},
		"an absent key is not a value of \"\"")

	projectCase("project_leaves_a_tombstone_when_the_key_came_back", server.State{
		Backflow: map[string]server.Entry{"a": tombstone()},
	}, map[string]string{"a": "still-here"},
		"a tombstone git did not honour is neither confirmed nor rejected")

	projectCase("project_replaces_declared_wholesale", server.State{
		Declared: map[string]string{"old": "base"},
		Backflow: map[string]server.Entry{},
	}, map[string]string{"fresh": "base"}, "the projection is the new base, not a merge")

	// --- sweep ------------------------------------------------------------
	sweepCase("sweep_drops_entries_at_or_past_max_age", server.State{
		Backflow: map[string]server.Entry{
			"old": {Value: "v", AddedAt: now.Add(-2 * hour)},
			"new": {Value: "v", AddedAt: now.Add(-10 * time.Minute)},
		},
	}, now, hour, "the age comparison is >=")

	sweepCase("sweep_drops_an_entry_exactly_at_max_age", server.State{
		Backflow: map[string]server.Entry{"edge": {Value: "v", AddedAt: now.Add(-hour)}},
	}, now, hour, "exactly at the bound is swept, which is the opposite of a strictly-greater test")

	sweepCase("sweep_keeps_an_entry_just_under_max_age", server.State{
		Backflow: map[string]server.Entry{"edge": {Value: "v", AddedAt: now.Add(-hour + time.Nanosecond)}},
	}, now, hour, "")

	sweepCase("sweep_keeps_an_entry_whose_clock_is_ahead", server.State{
		Backflow: map[string]server.Entry{"ahead": {Value: "v", AddedAt: now.Add(hour)}},
	}, now, hour, "a negative age is not an expiry")

	sweepCase("sweep_reports_a_tombstone_as_a_deletion", server.State{
		Backflow: map[string]server.Entry{"gone": {Delete: true, AddedAt: now.Add(-2 * hour)}},
	}, now, hour, "")

	sweepCase("sweep_of_a_fresh_overlay_drops_nothing", server.State{
		Backflow: map[string]server.Entry{"a": value("v")},
	}, now, hour, "")

	encoder := json.NewEncoder(os.Stdout)
	encoder.SetIndent("", "  ")
	if err := encoder.Encode(map[string]any{
		"now":        now.Format(time.RFC3339),
		"case_count": len(cases),
		"cases":      cases,
	}); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}
