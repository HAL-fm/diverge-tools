//! `ingress-spool` -- the atomic hand-off of one inbound message to a watcher.
//!
//! A mail server hands a received message to a hook as a parsed body: the headers the server
//! stamped on it, the headers it was sent with, and its contents. The hook's job is to write that
//! message where a watcher will find it, without the watcher ever seeing half a message. The
//! reference does it in four lines (`shim.py`, lines 56-64): make two directories, take a name from
//! the clock, write the text under it, rename it into place.
//!
//! This crate owns the decision and not the doing:
//!
//! - [`Header`] and [`Payload`] turn the three parts of a body into RFC 822 text.
//! - [`RawValue`] is the shape of a parsed body, so a malformed one is a typed [`Refusal`] rather
//!   than an exception.
//! - [`Instant`] and [`NameParts`] build the file name from values the caller supplies.
//! - [`plan`] checks the size and the names and returns a [`Plan`]: the bytes, a staging name and a
//!   destination name.
//! - [`Outcome`], [`Staged`] and [`Failure`] are what the caller reports afterwards, and
//!   [`Outcome::Accepted`] is reachable only after the rename returned success.
//!
//! Nothing else is here. No clock, no process id, no hostname, no directory, no socket, no file,
//! no environment, no randomness: the caller reads all of those and carries the plan out. See
//! [Seams](#seams).
//!
//! # The shape of a message
//!
//! ```text
//! server headers, in order
//! headers, in order
//! a blank line
//! the contents, exactly as they arrived
//! ```
//!
//! Every line between headers is CRLF, each header value has its surrounding whitespace removed,
//! and the contents are appended as they came, so a body with bare LF line endings keeps them.
//! This is [gotcha 7](#gotchas).
//!
//! # The shape of a name
//!
//! ```text
//! <seconds>.M<pid>P<microseconds>[S<suffix>].<host>
//! ```
//!
//! No part is padded. The suffix is the caller's own uniqueness and is optional; when it is
//! present it sits behind an `S`, which is what keeps the rendering injective. The host may contain
//! dots because it is the last part, and the suffix may not because it is not.
//!
//! # Seams
//!
//! | The reference reads | The caller supplies |
//! |---|---|
//! | `time.time()` | [`Instant::at`] or [`Instant::from_epoch_micros`] |
//! | `os.getpid()` | the `pid` argument of [`NameParts::new`] |
//! | `socket.gethostname()` | the `host` argument of [`NameParts::new`] |
//! | the two directories it creates (`shim.py`, lines 57-59) | the two directories, named by the caller: `spool/tmp` and `spool/new` |
//! | `open(...)`, `os.replace(...)` | the write and the rename, carried out from a [`Plan`] |
//! | `Content-Length` | the caller's `max_bytes` limit |
//! | the HTTP status | the caller's protocol, which is not this crate's business |
//!
//! # Example
//!
//! ```
//! use ingress_spool::{Header, Instant, NameParts, Payload, plan};
//!
//! # fn main() -> Result<(), ingress_spool::Refusal> {
//! let payload = Payload::new(
//!     vec![Header::new("Received", "by mx1.mail.example")?],
//!     vec![Header::new("Subject", "Hello")?],
//!     "Body line\n",
//! );
//! let parts = NameParts::new(
//!     Instant::at(1_800_000_000, 123_456)?,
//!     4242,
//!     "mail.example",
//!     Some("0001"),
//! )?;
//! let plan = plan(&payload, parts, 1 << 20, &[])?;
//!
//! assert_eq!(
//!     plan.destination_name(),
//!     "1800000000.M4242P123456S0001.mail.example"
//! );
//! assert_eq!(
//!     plan.staging_name(),
//!     "1800000000.M4242P123456S0001.mail.example.partial"
//! );
//! assert_eq!(
//!     plan.bytes(),
//!     b"Received: by mx1.mail.example\r\nSubject: Hello\r\n\r\nBody line\n"
//! );
//!
//! // The caller writes the bytes under the staging name, then renames. Only then is it accepted.
//! let outcome = plan.staged().renamed();
//! assert!(outcome.is_accepted());
//! # Ok(())
//! # }
//! ```
//!
//! # Gotchas
//!
//! Each of these is a place the reference's behaviour was read off its source and, where possible,
//! measured against a running copy. Each one says what this crate does instead and why. The
//! measurements are recorded in `tests/vectors/reference.json`, which the reference produced.
//!
//! 1. **Two messages in one microsecond collide.** The name has a one-microsecond resolution and no
//!    other uniqueness (`shim.py`, lines 33-37), and the rename overwrites (`line 64`), so a second
//!    message delivered under the same name replaces the first. Measured: with the clock frozen,
//!    two deliveries leave one file, and it holds the second message. This crate takes a
//!    caller-supplied suffix and refuses a name that is already present
//!    ([`Refusal::NameCollision`]). The reference's overwrite is pinned in
//!    `tests/gotchas.rs::gotcha_1_two_messages_in_one_microsecond_share_a_name` beside the refusal,
//!    so the divergence is recorded rather than assumed.
//! 2. **Header injection is written as it arrives.** The value is stripped at its ends and written
//!    (`shim.py`, line 50), so a value carrying `CRLF` followed by `Bcc: x@y` becomes a second
//!    header line. Measured, and so is a name carrying a colon: `Bad:Name: v`. This crate refuses
//!    a control character in a value ([`Refusal::HeaderValueControl`]) and a name that is not an
//!    RFC 822 field name ([`Refusal::HeaderNameChar`]), and allows a folded continuation
//!    (CRLF followed by a space or tab) because that is the one line break a header value is
//!    allowed.
//! 3. **A failure is reported as accepted.** The handler answers `{"action": "accept"}` on the
//!    success path and, with an `error` field, on the failure path (`shim.py`, lines 73-77).
//!    Measured: every failure answers 500 with `{"action": "accept", "error": ...}`, so a hook that
//!    reads the body treats a lost message as delivered. Here an outcome is
//!    [`Outcome::Accepted`] only after the rename returned success, [`Staged`] is the state where
//!    nothing is delivered yet, and a refusal has no plan at all. The status code stays with the
//!    caller, which is the only place it belongs.
//! 4. **The name reads the clock, the process id and the host.** So no test can pin it and no
//!    replay can reproduce it. This crate takes all three as values. It refuses a host or a suffix
//!    carrying a path separator or a control character, and a suffix carrying the delimiter.
//!    Deviation, with its reason: the host may carry the delimiter, because a hostname does
//!    (`mail.example`, measured) and the host is the last part, where a delimiter cannot move
//!    another field's boundary. The suffix may not, because the host follows it.
//! 5. **There is no size limit.** The handler reads `Content-Length` and hands the body over
//!    (`shim.py`, lines 69-72) with no bound, so one sender can fill the disk. This crate takes
//!    `max_bytes` and refuses a serialised message above it
//!    ([`Refusal::PayloadTooLarge`]) rather than truncating it.
//! 6. **A malformed body raises.** A header that is not a pair, a header that is a string and
//!    contents that are not text all raise inside `serialize_message` (`shim.py`, lines 41-47);
//!    all three were measured. Here they are [`Refusal`] variants with stable codes, and
//!    [`RawValue`] is the shape that can express them without a runtime parse.
//! 7. **Line endings are mixed.** Headers are joined with CRLF while the contents keep whatever
//!    they arrived with (`shim.py`, lines 50-53), so a delivered file can hold both. Measured:
//!    contents `"a\nb\r\nc"` produce exactly `b"\r\na\nb\r\nc"`. The contents are kept as given and
//!    documented, because rewriting them would change the bytes a signature over the message was
//!    computed on; a caller that wants one convention normalises the body before it gets here.
//!

#![forbid(unsafe_code)]

mod header;
mod name;
mod payload;
mod raw;
mod refusal;
mod write;

pub use crate::header::Header;
pub use crate::name::{DELIMITER, Instant, NameParts};
pub use crate::payload::Payload;
pub use crate::raw::RawValue;
pub use crate::refusal::{Part, Refusal, Section};
pub use crate::write::{Failure, Outcome, Plan, Staged, plan};
