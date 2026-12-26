// Package server is the reference event-map package, copied byte-for-byte.
//
// This file adds nothing to the reference's behaviour: `translate` is unexported there, and the harness
// lives in another package, so it needs a name to call. Keeping the shim here rather than in `main.go`
// means the reference file itself is never edited to suit the port.
package server

// Translate exposes the unexported `translate` to the harness in the parent package. It is the reference
// function, called with the reference's arguments, with nothing added.
func Translate(m EventMap, eventType string, data map[string]interface{}) (string, bool) {
	return m.translate(eventType, data)
}

// Defaults exposes the reference's built-in routes to the harness.
func Defaults() EventMap {
	return defaultRoutes()
}
