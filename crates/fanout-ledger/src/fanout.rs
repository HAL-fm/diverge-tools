//! The loop: every requested target, every permitted attempt, one row.
//!
//! The reference runs this loop as a coroutine per target and joins them; this port runs it
//! synchronously, target by target in sorted order. The behaviour per target is the same, and it is
//! the per-target behaviour that decides the rows: a failure classified permanent stops after one
//! attempt, a failure classified transient earns another one until the budget runs out, and a
//! target that accepts or is abandoned stops the loop for that target alone.

use std::collections::BTreeMap;

use crate::{
    Backoff, Failure, Ledger, Refusal, RetryPolicy, Sleeper, Stage, Target, TargetResult,
    WriterSource,
};

/// What a row says when a writer reports a failure with no message.
const BLANK_DETAIL: &str = "the writer reported a failure with no detail";

/// A failure detail that is never blank.
///
/// [`TargetResult::refused`] and [`TargetResult::abandoned`] refuse a blank detail, because a row
/// carrying no reason is not evidence. But a writer that reports an empty message has still failed a
/// write, and letting that refusal escape the loop would discard every acceptance already recorded
/// and skip every target after it: one bad message from one backend would erase the record of work
/// that did happen. So the row is kept, with a stated placeholder, and the blank message is recorded
/// as what it is rather than taking the whole submission down with it.
fn detail_or_placeholder(detail: &str) -> &str {
    if detail.trim().is_empty() {
        BLANK_DETAIL
    } else {
        detail
    }
}

/// Write one submission to every requested target, and answer the ledger of what happened.
///
/// `payloads` maps a target to its already-normalised payload. A requested target with no payload is
/// [`Outcome::Skipped`](crate::Outcome::Skipped): no writer is asked for, no attempt is made, and the
/// row says so, which is what the reference does.
///
/// Every attempt asks [`WriterSource::writer_for`] for a writer, then writes through it. A failure -
/// from either half - is classified by the policy's [`Markers`](crate::Markers) and, when it is
/// transient and another attempt is permitted, the loop asks [`Backoff::delay`] for the wait and
/// hands it to [`Sleeper::sleep`] before trying again. The crate itself never waits: [`Sleeper`] is
/// the caller's implementation, so a policy with an hour-long delay costs a test nothing.
///
/// Targets are attempted in sorted order, and the ledger is sorted the same way, so neither the rows
/// nor the waits depend on the order the caller listed the targets in.
///
/// # Errors
///
/// [`Refusal::DuplicateTarget`] when the request lists one target twice - checked before the first
/// attempt, so a refused fan-out has written nothing. A failure of one target is never an error of
/// the whole fan-out: it is a row.
pub fn fan_out<P, S, B, Z>(
    targets: &[Target],
    payloads: &BTreeMap<Target, P>,
    writers: &mut S,
    policy: &RetryPolicy<B>,
    sleeper: &mut Z,
) -> Result<Ledger, Refusal>
where
    S: WriterSource<P>,
    B: Backoff,
    Z: Sleeper,
{
    let mut wanted = targets.to_vec();
    wanted.sort();
    if let Some(pair) = wanted.windows(2).find(|pair| pair[0] == pair[1]) {
        return Err(Refusal::DuplicateTarget(pair[0].clone()));
    }

    let mut results: Vec<TargetResult> = Vec::with_capacity(wanted.len());
    for target in &wanted {
        let Some(payload) = payloads.get(target) else {
            results.push(TargetResult::skipped(
                target.clone(),
                "no payload was supplied for this target",
            )?);
            continue;
        };

        let mut attempt: u32 = 0;
        let row = loop {
            attempt += 1;
            let attempted = match writers.writer_for(target) {
                Ok(writer) => writer
                    .write(target, payload)
                    .map_err(|failure| (Stage::Write, failure)),
                Err(failure) => Err((Stage::Writer, failure)),
            };

            match attempted {
                // An acceptance with no address is a claim with nothing behind it, so it is not
                // recorded as one and it is not retried: a blank receipt is a writer bug, and the
                // same bug will produce the same blank receipt next time.
                Ok(url) if url.trim().is_empty() => {
                    let failure = Failure::permanent("the writer reported success with no address");
                    break TargetResult::refused(
                        target.clone(),
                        Stage::Write,
                        failure.detail(),
                        attempt,
                    )?;
                }
                Ok(url) => break TargetResult::accepted(target.clone(), url, attempt)?,
                Err((stage, failure)) => {
                    let classification = policy.markers().classify(&failure);
                    if classification.is_transient() && attempt < policy.max_attempts() {
                        sleeper.sleep(policy.backoff().delay(attempt));
                        continue;
                    }
                    if classification.is_transient() {
                        break TargetResult::abandoned(
                            target.clone(),
                            stage,
                            detail_or_placeholder(failure.detail()),
                            attempt,
                        )?;
                    }
                    break TargetResult::refused(
                        target.clone(),
                        stage,
                        detail_or_placeholder(failure.detail()),
                        attempt,
                    )?;
                }
            }
        };
        results.push(row);
    }

    Ledger::from_results(&wanted, results)
}
