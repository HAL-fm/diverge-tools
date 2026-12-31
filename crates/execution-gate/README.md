# execution-gate

Whether a planned action may run, and what became of it. A gate holds a validated configuration and
zero or more extra conditions; an action is executed only when the gate is armed **and** the action's
tool is allowlisted, and every extra condition can only withhold. Anything else produces
`Outcome::Echo` (renderable, no side effect) or `Outcome::Refused` with a coded `Refusal`.

## Inputs and outputs

`Config::new(Mode, allowlist)`, `Config::execute(allowlist)` and `Config::parse(mode_text,
allowlist)` return a `Config` that is valid by construction. `Gate::new(config)` plus
`Gate::with_condition(impl Condition)` builds the gate; `Gate::run(&dyn Runner, &Action)` returns an
`Outcome` - `Echo { action }`, `Refused(Refusal)` or `Executed { rc, ok, output }`, where `output` is
a `BoundedOutput` already capped and marked truncated. `Gate::would_execute(&Action)` answers the
same question without running anything.

## Refusal codes

| code | meaning |
|---|---|
| `empty_tool` | the action names no tool |
| `tool_not_allowlisted` | the tool is not on the allowlist, matched exactly |
| `condition_failed` | an extra condition withheld the action; the refusal names the condition |
| `runner_failed` | the runner could not perform or report; the result is unknown, not an execution |
| `malformed_mode` | the mode text names neither mode, or is empty (a construction error) |
| `empty_allowlist_entry` | an allowlist entry is empty or whitespace only (a construction error) |
| `unnormalized_allowlist_entry` | an allowlist entry carries whitespace around it (a construction error) |
| `execute_without_allowlist` | execute mode was asked for with nothing allowlisted (a construction error) |

A mode that is not `execute` is not a refusal: it is an echo, because nothing was asked and nothing
was declined.

## Seams the caller supplies

`Runner` is the one seam that could perform a side effect, and it is injected: `RecordingRunner` is
the implementation that performs nothing and replays queued `Report`s. `Condition` is a second,
narrower seam - one `permits` question whose `false` withholds, with no third answer and no way to
grant. The action's `input` is opaque to this crate and meaningful only to the runner. Nothing here
reads the environment, opens a socket, touches a file, spawns a process or reads a clock.

## Example

```rust
use execution_gate::{Action, Config, Gate, Mode, Outcome, RecordingRunner, Report};

fn main() -> Result<(), execution_gate::ConfigError> {
    let gate = Gate::new(Config::execute(["deploy"])?);
    let runner = RecordingRunner::new().with_report(Report::success("deployed"));
    let action = Action::new("deploy", "service=web");

    match gate.run(&runner, &action) {
        Outcome::Executed { rc, ok, output } => {
            assert_eq!(rc, 0);
            assert!(ok);
            assert_eq!(output.text, "deployed");
            assert!(!output.truncated);
        }
        other => panic!("expected an execution, got {}", other.label()),
    }

    // The same allowlist in echo mode withholds, and the runner is never reached.
    let echo = Gate::new(Config::new(Mode::Echo, ["deploy"])?);
    assert!(matches!(echo.run(&runner, &action), Outcome::Echo { .. }));
    assert_eq!(runner.calls(), 1);
    Ok(())
}
```
