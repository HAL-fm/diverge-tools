# artifact-review-gate

A change reaches review only after a body landed something: a commit, a push, a pull request, a
receipt. This crate answers the questions about that artifact that can be settled without asking
anybody - does it exist, is it still open, does the branch carry commits ahead of base, is the diff
reviewable at all - and then declines to guess at the one question that needs a reader. The bounded
change set goes to a judge whose answer is parsed against a fixed contract, and a judgement that is
missing, empty, malformed, ambiguous or unreasoned moves nothing forward. Screening runs first so
that no model is paid to look at a change set that could not be reviewed.

## Inputs and outputs

- `Gate::new(&dyn ChangeSetSource)` wires the screen to a source; `with_limits(Limits)` overrides the
  defaults `DEFAULT_MAX_FILES` (40), `DEFAULT_MAX_PACKET_CHARS` (12000) and `DEFAULT_SNIFF_BYTES`
  (8192) and the three patterns that classify runtime artifacts, binary extensions and
  credential-shaped filenames.
- `Gate::screen(&ArtifactRef) -> Result<Outcome, SourceError>` answers with
  `Outcome::AlreadyMerged { reference, reason }`, `Outcome::Refused(Refusal)` or
  `Outcome::Review(Packet)`. `Packet` holds the reference, the head commit, the file count, the
  commit count and the diff text, truncated to the limit.
- `ArtifactRef::parse(&str)` reads `owner/repo#7` or a `/owner/repo/pulls/7` path out of a string and
  `as_string()` writes the first form back.
- `parse_verdict(&str) -> VerdictOutcome` reads free text; `parse_judgement(&str) -> VerdictOutcome`
  reads a JSON object with a `verdict` field first and falls back to the text contract. Both answer
  `VerdictOutcome::Apply(Judgement)` or `VerdictOutcome::Skip(SkipReason)`, where `Judgement` is a
  `Verdict` (`Approve` or `Redirect`) with a non-empty reason capped at `MAX_REASON_CHARS` (2000).
- `review_one(&Gate, &dyn Judge, &dyn VerdictApplier, &SessionView) -> Result<Reviewed, Error>` runs
  screen, judge, validate and apply, and stops at the first reason not to. `Reviewed` names the
  story and what happened to it.

## Refusal codes

`Refusal::code()` - the deterministic screen, which runs before any judgement is sought.

| code | means |
|---|---|
| `no_artifact` | No pull request on the session, or a reference that cannot be parsed. |
| `blob_unreadable` | A changed file whose contents the source could not read; nobody can review text they cannot see. |
| `artifact_not_open` | The pull request is closed without merging, so there is nothing to review. |
| `no_commits_ahead` | The branch has no commits ahead of base: a provisioned branch is not evidence of work. |
| `runtime_artifact` | Runtime state is in the diff. |
| `binary_file` | A binary is in the diff: there is no patch to read. |
| `credential_shaped_file` | A filename that is a credential by convention is in the diff. |
| `scope_too_wide` | More changed files than the gate will review. |

`SkipReason::code()` - the verdict contract. None of these is an approval.

| code | means |
|---|---|
| `no_verdict` | The text held neither keyword. |
| `negated_verdict` | The clause in front of the keyword negates it: "cannot approve" is not an approval. |
| `ambiguous_verdict` | Both keywords appear in one text. |
| `unrecognised_verdict` | A JSON verdict field named something the contract does not know. |
| `no_reason` | A verdict with nothing behind it. |
| `reviewer_unavailable` | The judge could not answer. |
| `not_in_review` | The session was not waiting for review. |

A source failure is `SourceError`, returned as `Error::Source`; it is a failure to answer, not a
verdict, and the session is left alone.

## Seams the caller supplies

- `ChangeSetSource` - four calls: the pull request metadata, the changed files, the commits ahead of
  base, and the first bytes of a blob at head for the binary sniff. A source that cannot answer one
  of them reports it and the gate refuses rather than reviewing half a change.
- `Judge` - returns whatever text the deployment's model produces. The crate parses it; it does not
  care about the format beyond the contract.
- `VerdictApplier` - takes a judgement the crate has already validated and does whatever the
  deployment does with it: merges, reopens a lease, writes a receipt.
- `Limits` - the review bound, the packet bound, the sniff bound and the three patterns, supplied as
  data so an operator can widen or narrow what the screen refuses.

No clock, socket, file or environment variable is read here, and the crate holds no state between
calls.

## Example

```rust
use artifact_review_gate::{
    ArtifactRef, ChangeSetSource, ChangedFile, Gate, Outcome, Pull, PullState, Refusal,
    SkipReason, SourceError, VerdictOutcome, parse_verdict,
};

/// A change set the gate can read without a network.
struct Fixture {
    commits: Vec<String>,
}

impl ChangeSetSource for Fixture {
    fn pull(&self, _: &ArtifactRef) -> Result<Option<Pull>, SourceError> {
        Ok(Some(Pull {
            state: PullState::Open,
            head_sha: "0f1e2d".to_owned(),
        }))
    }

    fn files(&self, _: &ArtifactRef) -> Result<Vec<ChangedFile>, SourceError> {
        Ok(vec![ChangedFile::with_patch(
            "records/px-1.json",
            "+ a line of the change",
        )])
    }

    fn commits(&self, _: &ArtifactRef) -> Result<Vec<String>, SourceError> {
        Ok(self.commits.clone())
    }

    fn blob_head(&self, _: &ArtifactRef, _: &str) -> Result<Option<Vec<u8>>, SourceError> {
        Ok(None)
    }
}

let reference = ArtifactRef::parse("owner/repo#7").expect("a reference");

// A provisioned branch is a place to put work, not evidence of it.
let empty = Fixture { commits: Vec::new() };
match Gate::new(&empty).screen(&reference).expect("a source that answers") {
    Outcome::Refused(refusal) => assert_eq!(refusal.code(), "no_commits_ahead"),
    other => panic!("expected a refusal: {other:?}"),
}

// With a commit and a readable diff, the change set is reviewable.
let landed = Fixture {
    commits: vec!["c1".to_owned()],
};
match Gate::new(&landed)
    .screen(&reference)
    .expect("a source that answers")
{
    Outcome::Review(packet) => {
        assert_eq!(packet.files, 1);
        assert_eq!(packet.commits, 1);
    }
    other => panic!("expected a packet: {other:?}"),
}

// The verdict contract: a negated keyword is not an approval, and two keywords decline.
assert!(matches!(
    parse_verdict("cannot approve: the diff is empty"),
    VerdictOutcome::Skip(SkipReason::Negated)
));
assert!(matches!(
    parse_verdict("approve"),
    VerdictOutcome::Skip(SkipReason::NoReason)
));
let _ = Refusal::NoArtifact.code();
```
