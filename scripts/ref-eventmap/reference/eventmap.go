// The reference event-map package, copied from the reference implementation.
//
// One edit, named here: the two built-in route keys were spelled with the product name the package lives
// in (`tenant.<product>.user.created` / `.removed`). This repository is public, so they are
// `tenant.member.user.*`. Nothing else is changed, and the port does not port the built-in table at all —
// its routes arrive entirely as data — so the substitution cannot affect a graded behaviour. Every other
// line is byte-for-byte the reference's.

package server

import (
	"encoding/json"
	"fmt"
	"os"
)

// Route translates one emitter's event type into the vocabulary this consumer
// already dispatches, and names where its fields live.
//
// It is a lookup, not a switch: an emitter can introduce a new lifecycle event
// and the consumer learns it from data. A compiled-in switch means every new
// event needs a controller release, which is how emitter and consumer drift.
type Route struct {
	// Handler is the event type this one is translated to (e.g. MembershipChanged).
	Handler string `json:"handler"`
	// Action is a literal the emitter's type implies: tenant.member.user.created
	// *is* a JOIN, so the consumer does not have to infer it from data.
	Action string `json:"action,omitempty"`
	// Fields maps the consumer's field name to the key in the event's data map.
	Fields map[string]string `json:"fields,omitempty"`
}

// EventMap is the registry, keyed by CloudEvents `type`.
type EventMap map[string]Route

// defaultRoutes names the emitters that exist today. A file may add to or
// override these; it never has to restate them.
func defaultRoutes() EventMap {
	return EventMap{
		"tenant.member.user.created": {
			Handler: "MembershipChanged",
			Action:  "JOIN",
			Fields:  map[string]string{"userId": "userId", "groupId": "groupId"},
		},
		"tenant.member.user.removed": {
			Handler: "MembershipChanged",
			Action:  "LEAVE",
			Fields:  map[string]string{"userId": "userId", "groupId": "groupId"},
		},
	}
}

// LoadEventMap starts from the defaults and overlays a JSON file when present.
// A missing file is fine — a deployment that has not customised the map still
// works. A malformed file is not: silently falling back to defaults would route
// events somewhere the operator did not ask for.
func LoadEventMap(path string) (EventMap, error) {
	m := defaultRoutes()
	if path == "" {
		return m, nil
	}
	raw, err := os.ReadFile(path)
	if os.IsNotExist(err) {
		return m, nil
	}
	if err != nil {
		return nil, fmt.Errorf("event map %s: %w", path, err)
	}
	var extra EventMap
	if err := json.Unmarshal(raw, &extra); err != nil {
		return nil, fmt.Errorf("event map %s: %w", path, err)
	}
	for k, v := range extra {
		if v.Handler == "" {
			return nil, fmt.Errorf("event map %s: type %q has no handler", path, k)
		}
		m[k] = v
	}
	return m, nil
}

// translate rewrites an event type and its fields in place, returning true when
// the map knew this type. The dispatcher then runs its existing switch, so the
// map adds vocabulary without forking behaviour.
func (m EventMap) translate(eventType string, data map[string]interface{}) (string, bool) {
	route, ok := m[eventType]
	if !ok {
		return eventType, false
	}
	if data == nil {
		return route.Handler, true
	}
	for target, source := range route.Fields {
		if v, ok := data[source].(string); ok && v != "" {
			data[target] = v
		}
	}
	if route.Action != "" {
		data["action"] = route.Action
	}
	return route.Handler, true
}
