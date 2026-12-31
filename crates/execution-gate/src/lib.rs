//! `execution-gate` -- may this planned action run, and what became of it?
//!
//! A planned [`Action`] becomes an [`Outcome`], and there are exactly three shapes:
//!
//! * [`Outcome::Echo`] -- withheld, renderable, and no side effect: the gate is not armed, and the
//!   outcome carries the action so a caller can show exactly what was withheld.
//! * [`Outcome::Refused`] -- withheld with a typed, coded [`Refusal`].
//! * [`Outcome::Executed`] -- performed by the injected [`Runner`], reporting `rc`, `ok` and a
//!   [`BoundedOutput`] that the crate has already **capped** and marked truncated.
//!
//! # The two conditions, and only two
//!
//! An action is executed when **both** of these hold:
//!
//! 1. the gate is in [`Mode::Execute`], and
//! 2. the action's tool is on the gate's allowlist.
//!
//! Anything else withholds. The gate is not armed by default: [`Mode::default`] is [`Mode::Echo`], so a
//! gate nobody configured renders what it would have done and asks no runner to do it.
//!
//! The order the checks run in is fixed and observable, because "which condition withheld this" is the
//! question an operator asks:
//!
//! 1. mode -- not [`Mode::Execute`] produces an echo, whatever else is true;
//! 2. the action names a tool ([`Refusal::EmptyTool`]);
//! 3. the tool is on the allowlist ([`Refusal::NotAllowlisted`]);
//! 4. every extra [`Condition`] permits ([`Refusal::ConditionFailed`]).
//!
//! # Extra conditions can only withhold, never grant
//!
//! A deployment adds a second allowlist, a time window, a kill switch. Each arrives through
//! [`Gate::with_condition`], which appends. A condition answers one question -- [`Condition::permits`],
//! `false` withholds -- and the gate folds them with a short-circuiting conjunction. There is no `any`,
//! no `not`, no "abstain" third answer and no way to supply a replacement for the base conditions, so a
//! composition that could turn a withheld action into an executed one cannot be expressed through this
//! API at all. The one line in this crate that builds [`Outcome::Executed`] runs after all four checks,
//! and there is no other.
//!
//! # Invalid configuration is a construction error, not a per-call refusal
//!
//! A malformed mode, an empty or whitespace-only allowlist entry, an entry with padding around it, or
//! `execute` with nothing allowlisted is a [`ConfigError`] from [`Config::new`] (or [`Config::parse`]).
//! [`Config`] has no public fields and no other constructor, so a [`Gate`] cannot exist in a state it
//! cannot describe. A gate that cannot be trusted to know what it is must not exist to be asked.
//!
//! # No ambient authority
//!
//! Nothing here reads the environment, opens a socket, touches a file, spawns a process or reads a
//! clock. [`Runner`] is the only seam that could perform a side effect, and it is passed in by the
//! caller. A time-window condition takes its instant as data and is evaluated by the deployment that
//! owns a clock; this crate never asks one.
//!
//! # Refusals are results, not panics
//!
//! No function here panics on caller input. Every way an action can fail to run is a [`Refusal`] with a
//! stable [`code`](Refusal::code), and a runner that cannot report is [`Refusal::RunnerFailed`] rather
//! than a claim that something was executed.
//!
//! # Example
//!
//! ```
//! use execution_gate::{Action, Config, Gate, Mode, Outcome, RecordingRunner, Report};
//!
//! fn main() -> Result<(), execution_gate::ConfigError> {
//!     let gate = Gate::new(Config::execute(["deploy"])?);
//!     let runner = RecordingRunner::new().with_report(Report::success("deployed"));
//!     let action = Action::new("deploy", "service=web");
//!
//!     match gate.run(&runner, &action) {
//!         Outcome::Executed { rc, ok, output } => {
//!             assert_eq!(rc, 0);
//!             assert!(ok);
//!             assert_eq!(output.text, "deployed");
//!             assert!(!output.truncated);
//!         }
//!         other => panic!("expected an execution, got {}", other.label()),
//!     }
//!
//!     // The same allowlist in echo mode withholds, and the runner is never reached.
//!     let echo = Gate::new(Config::new(Mode::Echo, ["deploy"])?);
//!     assert!(matches!(echo.run(&runner, &action), Outcome::Echo { .. }));
//!     assert_eq!(runner.calls(), 1);
//!     Ok(())
//! }
//! ```

#![deny(missing_docs)]

pub mod action;
pub mod condition;
pub mod config;
pub mod gate;
pub mod mode;
pub mod outcome;
pub mod runner;

pub use action::Action;
pub use condition::Condition;
pub use config::{Config, ConfigError, DEFAULT_MAX_OUTPUT_BYTES};
pub use gate::Gate;
pub use mode::Mode;
pub use outcome::{BoundedOutput, Outcome, Refusal};
pub use runner::{RecordingRunner, Report, Runner, RunnerError};
