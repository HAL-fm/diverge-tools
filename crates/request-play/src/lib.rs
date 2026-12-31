//! `request-play` -- bounded agent-to-agent requests, and reusable plays for a story loop.
//!
//! Two shapes live here, and both fail closed.
//!
//! # A request is bounded by construction
//!
//! A [`Request`] carries four things that make it a finite piece of work rather than an open one:
//!
//! * an [`AnswerRequirement`] -- the shape, the least text and whether evidence is mandatory, so an
//!   empty or shapeless reply cannot satisfy it;
//! * an expiry -- an [`Instant`] after which the request is spent;
//! * a [`ScoringRule`] -- a bounded range and the direction that wins inside it;
//! * evidence -- at least one content-addressed citation a respondent can read.
//!
//! [`Request::build`] refuses a draft that omits any of them ([`RequestError::Missing`], one code per
//! part). A request that cannot end, cannot be judged or carries nothing to read therefore cannot
//! exist, and there is no other constructor.
//!
//! # Expiry is judged from a supplied instant, never read from a clock
//!
//! Nothing in this crate reads the system clock, and there is no clock seam to read one through. The
//! instant a request is built at and the instant it is judged at are parameters, so a decision can be
//! replayed at the instant it was recorded, and a test never sleeps:
//!
//! ```text
//! let request = Request::build(draft, built_at)?;      // refused when expiry is not after built_at
//! request.admits(judged_at)?;                          // refused when judged_at is at/after expiry
//! request.judge_answer(&answer, judged_at)?;
//! ```
//!
//! The expiry is the first instant at which the request is no longer admitted, so a judgement exactly
//! at the expiry is [`Refusal::Expired`] rather than a last-moment success.
//!
//! # A score is refused, not clamped
//!
//! A score that is not a finite number ([`Refusal::ScoreNotFinite`]), or that falls outside the range
//! the request declared ([`Refusal::ScoreOutOfRange`]), comes back as a refusal carrying the range it
//! missed. No function here moves a number into the range, so a bidder whose arithmetic is wrong
//! learns it instead of receiving a quietly adjusted score.
//!
//! # A play composes steps, and is checked before it exists
//!
//! A [`Play`] declares steps, what each needs to have happened first, and whether a step delegates to
//! another play. [`Play::build`] refuses a blank title, no steps, a duplicated step, a dependency on a
//! step it does not declare, a step that needs itself, a step that delegates to its own play, and any
//! cycle among the dependencies. A [`Playbook`] adds the checks that need more than one play: unique
//! identifiers, no delegation outside the book, and no delegation cycle. [`Play::steps_in_order`]
//! returns a stable order that depends on the declared dependencies and the identifiers, not on the
//! order the steps were supplied in.
//!
//! # Identifiers carry no vocabulary
//!
//! A [`Role`] is a namespace and a role name; a [`RoleId`] adds a local name
//! (`namespace:role:local`). No role, product, vendor or platform name is hardcoded here: the roles
//! arrive as data, and [`DEFAULT_NAMESPACE`] is the one spelling this crate supplies.
//!
//! # Refusals are results
//!
//! No function here panics on caller input: every step that can fail returns a typed error instead.
//! Every way a value can be refused is a typed error with a stable code: [`IdentError`],
//! [`DeclarationError`], [`RequestError`], [`Refusal`] and [`PlayError`]. The single acceptance type is
//! [`Accepted`], built in exactly one place, after everything it reports on has been checked.
//!
//! # No ambient authority
//!
//! No environment, no filesystem, no network, no process, no clock, and no runtime dependency of any
//! kind.
//!
//! # Example
//!
//! ```
//! use request_play::{
//!     Answer, AnswerRequirement, Direction, Evidence, Instant, Request, RequestDraft, Role, RoleId,
//!     ScoringRule,
//! };
//!
//! fn main() -> Result<(), Box<dyn std::error::Error>> {
//!     let asker = RoleId::new(Role::in_default_namespace("requester")?, "alpha")?;
//!     let respondent = RoleId::new(Role::in_default_namespace("respondent")?, "beta")?;
//!     let subject = RoleId::new(Role::in_default_namespace("subject")?, "gamma")?;
//!
//!     // Both instants are the caller's: the crate has no clock to read.
//!     let built_at = Instant::from_secs(1_800_000_000);
//!     let request = Request::build(
//!         RequestDraft::new()
//!             .with_id(RoleId::new(Role::in_default_namespace("request")?, "one")?)
//!             .with_requester(asker)
//!             .with_respondent(respondent)
//!             .with_body("what does the run cost")
//!             .with_answer(AnswerRequirement::score(false)?)
//!             .with_expiry(built_at.plus_secs(600))
//!             .with_scoring(ScoringRule::new(0.0, 10.0, Direction::Higher)?)
//!             .with_evidence(vec![Evidence::new(subject, "0123456789abcdef")]),
//!         built_at,
//!     )?;
//!
//!     let judged_at = built_at.plus_secs(60);
//!     let accepted = request.judge_answer(&Answer::scored(&request, 7.5, "about an hour"), judged_at)?;
//!     assert_eq!(accepted.score(), Some(7.5));
//!
//!     // A score above the declared range is refused, not clamped into it.
//!     let high = request.judge_answer(&Answer::scored(&request, 11.0, "more"), judged_at);
//!     assert_eq!(high.expect_err("outside 0..=10").code(), "score_out_of_range");
//!
//!     // The expiry is the first instant the request is no longer admitted.
//!     let late = request.judge_answer(&Answer::scored(&request, 1.0, "late"), request.expiry());
//!     assert_eq!(late.expect_err("spent").code(), "expired");
//!     Ok(())
//! }
//! ```

#![deny(missing_docs)]

pub mod answer;
pub mod declaration;
pub mod evidence;
pub mod instant;
pub mod play;
pub mod refusal;
pub mod request;
pub mod role;
pub mod scoring;

pub use answer::{Answer, AnswerRequirement, AnswerShape};
pub use declaration::DeclarationError;
pub use evidence::Evidence;
pub use instant::Instant;
pub use play::{Play, PlayError, Playbook, Step};
pub use refusal::{Accepted, AcceptedPart, Refusal};
pub use request::{MissingField, Request, RequestDraft, RequestError};
pub use role::{DEFAULT_NAMESPACE, IdentError, MAX_SEGMENT_BYTES, Role, RoleId};
pub use scoring::{Bid, Direction, ScoringRule};
