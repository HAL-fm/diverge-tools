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
