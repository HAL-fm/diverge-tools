// The reference oracle for `crates/event-router`.
//
// `reference/eventmap.go` is the reference package, copied byte-for-byte; `reference/export.go` exposes its
// unexported `translate` without changing it. This program runs a fixed table of cases and prints the
// outcome of each as JSON, so the port is graded against the code it was ported from.
//
// Files the loader reads are written to a temporary directory and removed again, so nothing here depends on
// the working tree.
//
//	go run . > ../../crates/event-router/tests/vectors/server.json
package main

import (
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"strings"

	server "refeventmap/reference"
)

type outcome struct {
	Case    string         `json:"case"`
	Outcome string         `json:"outcome"`
	Detail  map[string]any `json:"detail,omitempty"`
	Note    string         `json:"note,omitempty"`
}

// translateCase runs one translation and records the route's effect on a copy of the data.
func translateCase(cases *[]outcome, name, eventType string, data map[string]interface{}, m server.EventMap, note string) {
	translated, ok := server.Translate(m, eventType, data)
	entry := outcome{Case: name, Outcome: "unmapped", Note: note}
	if ok {
		entry.Outcome = "routed"
	}
	detail := map[string]any{"translated": translated, "ok": ok}
	if data != nil {
		// The reference mutates the map in place, so what the consumer would see is the map after the call.
		detail["data"] = data
	}
	entry.Detail = detail
	*cases = append(*cases, entry)
}

func main() {
	dir, err := os.MkdirTemp("", "ref-eventmap")
	if err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
	defer os.RemoveAll(dir)

	write := func(name, body string) string {
		path := filepath.Join(dir, name)
		if err := os.WriteFile(path, []byte(body), 0o600); err != nil {
			fmt.Fprintln(os.Stderr, err)
			os.Exit(1)
		}
		return path
	}

	defaults := server.Defaults()
	cases := []outcome{}

	// --- translation with the reference's built-in routes -------------------
	translateCase(&cases, "created_carries_action_and_fields", "tenant.member.user.created",
		map[string]interface{}{"userId": "user@example.test", "groupId": "group-1"}, defaults,
		"the action is implied by the type, so the emitter never says it")
	translateCase(&cases, "removed_is_leave", "tenant.member.user.removed",
		map[string]interface{}{"userId": "user@example.test", "groupId": "group-1"}, defaults, "")
	translateCase(&cases, "unknown_type_left_alone", "something.else", map[string]interface{}{}, defaults,
		"an unmapped type comes back unchanged with ok=false")
	translateCase(&cases, "empty_type_left_alone", "", map[string]interface{}{}, defaults, "")
	translateCase(&cases, "whitespace_type_left_alone", "   ", map[string]interface{}{}, defaults, "")
	translateCase(&cases, "nil_data_gets_the_handler_only", "tenant.member.user.created", nil, defaults, "")
	translateCase(&cases, "an_empty_source_value_is_not_copied", "tenant.member.user.created",
		map[string]interface{}{"userId": "", "groupId": "group-1"}, defaults, "")
	translateCase(&cases, "a_non_string_source_is_not_copied", "tenant.member.user.created",
		map[string]interface{}{"userId": 42.0, "groupId": "group-1"}, defaults, "")
	translateCase(&cases, "the_route_action_overwrites_the_data", "tenant.member.user.created",
		map[string]interface{}{"action": "LEAVE", "userId": "user@example.test", "groupId": "group-1"},
		defaults, "a payload cannot choose the action")
	translateCase(&cases, "a_field_can_be_renamed", "tenant.custom.thing",
		map[string]interface{}{"object_id": "obj-1", "untouched": "kept"}, mustLoad(write("rename.json", `{
  "tenant.custom.thing": {"handler": "StorageEvent", "fields": {"objectId": "object_id"}}
}`)), "the target name is the consumer's, the source is the emitter's")
	translateCase(&cases, "a_route_without_fields_leaves_data_alone", "tenant.custom.bare",
		map[string]interface{}{"untouched": "kept"}, mustLoad(write("bare.json", `{
  "tenant.custom.bare": {"handler": "TenantLifecycleEvent"}
}`)), "")

	// --- loading -----------------------------------------------------------
	// The error text carries the temp path the file was written to, which is noise in a vector; what the
	// port has to reproduce is the *kind* of refusal.
	kind := func(err error) string {
		message := err.Error()
		switch {
		case strings.Contains(message, "no handler"):
			return "no_handler"
		case strings.Contains(message, "unexpected end of JSON input") || strings.Contains(message, "invalid character"):
			return "unparseable"
		default:
			return "other"
		}
	}
	add := func(name string, m server.EventMap, err error, note string) {
		entry := outcome{Case: name, Note: note}
		if err != nil {
			entry.Outcome = "error"
			entry.Detail = map[string]any{"error_kind": kind(err)}
		} else {
			entry.Outcome = "loaded"
			entry.Detail = map[string]any{"route_count": len(m)}
		}
		cases = append(cases, entry)
	}

	m, err := server.LoadEventMap("")
	add("an_empty_path_keeps_the_defaults", m, err, "")

	m, err = server.LoadEventMap(filepath.Join(dir, "absent.json"))
	add("a_missing_file_keeps_the_defaults", m, err,
		"a deployment that has not customised the map still works")

	m, err = server.LoadEventMap(write("adds.json", `{
  "tenant.custom.thing": {"handler": "StorageEvent", "fields": {"objectId": "objectId"}}
}`))
	add("a_file_adds_routes_without_restating_the_defaults", m, err,
		"the defaults survive the overlay")

	m, err = server.LoadEventMap(write("nohandler.json", `{"tenant.x": {}}`))
	add("a_route_without_a_handler_is_refused", m, err, "")

	m, err = server.LoadEventMap(write("emptyhandler.json", `{"tenant.x": {"handler": ""}}`))
	add("an_empty_handler_is_refused", m, err, "")

	m, err = server.LoadEventMap(write("malformed.json", `{`))
	add("unparseable_json_is_refused", m, err, "")

	m, err = server.LoadEventMap(write("override.json", `{
  "tenant.member.user.created": {"handler": "OtherHandler"}
}`))
	add("a_file_overrides_a_default_handler", m, err,
		"the file wins: the reference overlays by assignment")
	if err == nil {
		// The fact worth recording is that the *default* route for this type no longer answers: the file's
		// handler does. Expressed as a boolean so no key is carried into the vector.
		handler, ok := server.Translate(m, "tenant.member.user.created", map[string]interface{}{})
		cases = append(cases, outcome{
			Case:    "the_overriding_handler_is_the_one_that_answers",
			Outcome: handler,
			Detail:  map[string]any{"ok": ok},
		})
	}

	encoder := json.NewEncoder(os.Stdout)
	encoder.SetIndent("", "  ")
	if err := encoder.Encode(map[string]any{
		"case_count": len(cases),
		"cases":      cases,
	}); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}

func mustLoad(path string) server.EventMap {
	m, err := server.LoadEventMap(path)
	if err != nil {
		fmt.Fprintln(os.Stderr, "load:", err)
		os.Exit(1)
	}
	return m
}
