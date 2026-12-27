//! The two seams a fan-out needs: one writer per target, and something that produces it.
//!
//! Both are traits, both are the caller's to implement, and neither is a socket. This crate has no
//! transport of its own and no opinion about one: an HTTP client, a queue publisher, a test double
//! that returns a canned answer are all the same to the loop in
//! [`fan_out`](crate::fan_out).

use crate::{Failure, Target};

/// Writes one already-normalised payload to one target.
///
/// The writer is the only thing in this crate that can have a side effect, and it arrives as a
/// parameter. A write returns the address the target reported - this crate never interprets it - or
/// a [`Failure`] saying what went wrong. Returning `Ok` with an empty address is not an acceptance:
/// the fan-out treats it as a permanent failure, because an acceptance with no receipt is a claim
/// with nothing behind it.
///
/// A writer that knows whether its own failure is worth another attempt returns
/// [`Failure::transient`] or [`Failure::permanent`]; a writer that does not returns
/// [`Failure::unclassified`] and lets the caller's marker table decide.
pub trait BackendWriter<P> {
    /// Write `payload` to `target`, and report where it landed.
    ///
    /// # Errors
    ///
    /// A [`Failure`], whose class decides whether another attempt is made.
    fn write(&mut self, target: &Target, payload: &P) -> Result<String, Failure>;
}

/// Produces the writer for one target.
///
/// Called once per attempt, not once per target, which is what the reference does: a writer that
/// could not be built on the first attempt gets another chance on the second, and the failure to
/// build one is classified by exactly the same rule as a failed write. [`Failure`] from this method
/// is a failure at [`Stage::Writer`](crate::Stage::Writer), so an operator can tell a target that
/// refused from wiring that was not there.
///
/// The borrow is a mutable borrow of the source for the length of one write, so a source may hand
/// out a different writer per attempt - a reconnected client, a fresh token - without the crate
/// holding one across attempts.
pub trait WriterSource<P> {
    /// The writer for `target`.
    ///
    /// # Errors
    ///
    /// A [`Failure`] when no writer can be obtained for this target.
    fn writer_for(&mut self, target: &Target) -> Result<&mut dyn BackendWriter<P>, Failure>;
}
