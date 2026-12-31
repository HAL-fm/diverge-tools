## Story

Closes #<n>

<!-- Replace <n> with the story issue number. For a cross-repository story, use Closes HAL-fm/<repo>#<n>. -->

- Story link: <!-- URL of the story issue -->
- Base branch: <!-- The branch recorded in the story's Target Repo / Branch -->

## Summary

<!-- What changed and why. -->

## Gates

Verified head SHA: <!-- Full output of git rev-parse HEAD -->

Run every gate on the current head. A new commit requires rerunning the gates and a new review.

- [ ] Repository formatting, lint, and tests pass
- [ ] Repository-specific checks pass (for diverge-tools: `bash scripts/ci.sh`, which runs cargo fmt, clippy with -D warnings, tests on x86_64 and aarch64, gitleaks, and the naming check)
- [ ] Story verification command passes
- [ ] No secrets, credentials, personal information, or private details are included
- [ ] Changes stay within Allowed Paths and do not change the story's acceptance criteria
- [ ] No merge conflicts with the base branch

## Verification output

<!-- Paste the commands, their output or a concise summary, and exit codes for the head SHA above. -->

```text
```

## Merge rules

- [ ] Branch is named `story/<issue-number>-<slug>`
- [ ] Base branch updates were brought in with normal merge commits; no rebase and no force-push
- [ ] Merge with a **merge commit only**: no squash merge and no rebase merge
- [ ] Ready for independent review. Only the repository owner merges after approval of the current head
