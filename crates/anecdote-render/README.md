# anecdote-render

Turns one telemetry event into a short human narrative with a fixed shape. It selects one template
from a table the caller supplies, fills it once, and reports which of the five selection steps chose
it. The crate opens no socket, reads no file, reads no environment variable and never reads a clock,
so two runs over the same request produce the same bytes.

## Inputs and outputs

`synthesize(&Request<'_>) -> Result<Anecdote, RenderError>` is the whole surface.

`Request::new(&Event, &Templates, preview: &str)` takes the event, the template table and the raw
message already sanitized by the caller. `with_fault_class(&str)`, `with_decision(&Decision)`,
`with_verbosity(Verbosity)` and `with_now(&str)` add the optional parts.

`Event::new(raw_message)` carries `with_tenant`, `with_container`, `with_hostname`,
`with_timestamp`, `with_status` and `with_bridge_protocol`. Each of those is a `Field` - `Absent`,
`Null`, `Text(&str)`, `Integer(i64)` or `Boolean(bool)` - because the render has to tell text from a
number before it prints either.

`Anecdote` comes back with `anecdote_id: &'static str`, `selector: Selector`, `severity: Severity`,
`headline`, `narrative`, `sanitized_preview` (capped at `MAX_PREVIEW_CHARS`, 250 characters),
`customer_impact`, `resolution_guidance`, `bulletins: Vec<String>` (six at most), `log_url` and
`action_required: bool`. `selector` is `ExplicitClass`, `DecisionClass`, `Unclassified`, `Pattern`
or `Generic`, so a misspelt fault class shows up as a fall through to the marker scan rather than as
a silent substitution.

## Refusal codes

| code | what it means |
|---|---|
| `field_not_text` | a field that has to be text carried null, an integer or a boolean |
| `status_not_numeric` | the status code was text, null or a boolean |
| `score_not_numeric` | a decision score was not a number |
| `answer_not_object` | a decision answer was not an object carrying a `noul` score |
| `score_not_finite` | a decision score was infinite or `NaN` |
| `score_out_of_range` | a decision score was outside `0.0..=1.0` |
| `unknown_placeholder` | a template used a placeholder this crate does not fill |
| `unclosed_placeholder` | a template opened a placeholder that never closed |

When several fields are malformed the first one in this order is refused, so the same payload always
answers the same code: tenant, raw message, container, hostname, status code, bridge protocol,
templates, then the decision's scores.

## Seams the caller supplies

- The template table. `Templates::neutral()` names no deployment; `with_template`,
  `with_unclassified`, `with_generic`, `with_marker(class, word)` and `with_log_url` add the text,
  the marker lists and the link a deployment actually uses.
- The sanitizer. The preview arrives already sanitized and is only capped here; redaction stays one
  implementation, in the crate that owns it.
- The clock. `Request::now` is the instant that stands in for a missing timestamp, in the same
  ISO-8601 subset the event carries; with none supplied the fixed marker `just now` is rendered.
- The fault class as text and the decision as data. Neither is a trait; both are arguments, which is
  why a misspelt class name can fall through instead of failing to compile.

## Example

```rust
use anecdote_render::{synthesize, Event, FaultClass, Request, Selector, Severity, Templates};

fn main() -> Result<(), anecdote_render::RenderError> {
    // Every field is a `Field`, so the render can tell text from a number.
    let event = Event::new("could not connect to server: connection refused")
        .with_tenant("tenant:acme")
        .with_container("checkout-api")
        .with_hostname("node-1")
        .with_timestamp("2026-05-04T12:00:00Z")
        .with_status(503);

    // The neutral table names no deployment. A caller adds its own words here.
    let templates = Templates::neutral();
    let request = Request::new(&event, &templates, "connection refused by the pool");
    let anecdote = synthesize(&request)?;

    // The marker scan matched the database class first, and says so.
    assert_eq!(
        anecdote.selector,
        Selector::Pattern(FaultClass::DbConnectionExhaustion)
    );
    assert_eq!(anecdote.anecdote_id, "DB_CONNECTION_EXHAUSTION");
    assert_eq!(anecdote.severity, Severity::High);
    assert!(anecdote.headline.contains("Database Connection Congestion"));
    assert_eq!(anecdote.sanitized_preview, "connection refused by the pool");
    Ok(())
}
```
