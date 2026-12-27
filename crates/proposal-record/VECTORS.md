# Vectors

Every row below was measured against the reference implementation before it was written into a test.
Nothing here was produced by this crate: the reference was cloned read-only outside the repository,
its functions were imported directly from a throwaway script run in `/tmp`, and the values were
copied into the tables in `tests/`. The reference is not vendored.

Cited by function and line: `parse_rfc822` (lines 56-69), `emit` (lines 51-53), `process` (lines
105-147), and `Executor.run` (executor.py, lines 76-106). Lines are those of the reference at the
commit this crate was ported from.

## `parse_rfc822` -- 16 rows, all pinned in `tests/message.rs`

| # | what the row pins | input | measured result | test |
|---|---|---|---|---|
| 1 | CRLF and LF parse alike | `From: a@example.com` CRLF `Subject: s` CRLF CRLF `body` | `a@example.com` / `s` / `body` | `crlf_and_lf_parse_alike` |
| 2 | same, the LF spelling | as above with LF | identical to row 1 | `crlf_and_lf_parse_alike` |
| 3 | CRLF headers, LF separator | `From: a\r\nSubject: s\n\nbody` | `a` / `s` / `body` | `a_crlf_header_block_with_an_lf_separator_parses` |
| 4 | LF headers, CRLF separator | `From: a\nSubject: s\r\n\r\nbody` | `a` / `s` / `body` | `an_lf_header_block_with_a_crlf_separator_parses` |
| 5 | no separator: all headers, empty body | `From: a@example.com\nSubject: s` | `a@example.com` / `s` / `""` | `no_separator_means_all_headers_and_an_empty_body` |
| 6 | empty input | `""` | `unknown` / `""` / `""` | `an_empty_message_has_no_sender_no_subject_and_no_body` |
| 7 | body only, two leading newlines | `\n\nhello` | `unknown` / `""` / `hello` | `a_body_only_message_has_an_unknown_sender_and_that_body` |
| 8 | duplicate `From` keeps the first | `From: first@` then `From: second@` | `first@example.com` | `a_duplicate_from_keeps_the_first` |
| 9 | duplicate `Subject` keeps the first | `Subject: one` then `Subject: two` | `one` | `a_duplicate_subject_keeps_the_first` |
| 10 | header names are case-insensitive | `FROM:` / `SuBjEcT:` | `A@example.com` / `S` | `header_names_are_case_insensitive` |
| 11 | a folded continuation is dropped | `Subject: hello\n continued\n\nbody` | `hello` | `a_folded_continuation_line_is_dropped_and_the_header_keeps_its_first_part` |
| 12 | a continuation containing a colon | `Subject: hello\n b: c\n\nbody` | subject stays `hello` | `a_continuation_with_a_colon_is_read_as_its_own_header` |
| 13 | a value keeps inner colons | `Subject: re: hello: there` | `re: hello: there` | `a_value_keeps_its_inner_colons` |
| 14 | a line with no colon is skipped | `garbage line` then `Subject: s` | subject `s` | `a_line_without_a_colon_is_skipped` |
| 15 | a leading space before the name is stripped | `  From: a@example.com\n\nb` | `a@example.com` | `a_leading_space_before_a_header_name_is_stripped` |
| 16 | the body keeps interior blank lines, stripped at both ends | `Subject: s\n\na\n\n\n b \n` | `a\n\n\n b` | `the_body_keeps_interior_blank_lines_and_is_stripped_at_both_ends` |

Non-ASCII pass-through was measured separately and is pinned in
`non_ascii_headers_and_bodies_pass_through`: sender `caf\u{e9}@example.com`, subject
`b\u{f6}dy`, body `\u{e9}t\u{e9} ` + U+FFFD. Both the test and this file write those as escapes, so
the crate stays ASCII.

## `query` -- 4 rows, pinned in `tests/message.rs`

The expression is `body or subject or "(empty)"` (line 112), applied after the body is stripped.

| what the row pins | input | measured | test |
|---|---|---|---|
| a non-empty body wins | body `please check the authority` | the body | `a_non_empty_body_wins_the_query` |
| an empty body falls back | `Subject: s\n\n` | `s` | `an_empty_body_falls_back_to_the_subject` |
| a whitespace-only body falls back | `Subject: s\n\n  \t \n` | `s` | `a_whitespace_only_body_falls_back_to_the_subject` |
| both empty | `""` | `(empty)` | `an_empty_body_and_an_empty_subject_give_the_placeholder` |

## `emit` -- 2 rows, pinned in `tests/gotchas.rs`

| what the row pins | input | measured output |
|---|---|---|
| keys sorted, source added | `{b: 1, a: 2}` | `{"a": 2, "b": 1, "source": <the reference's own product name>}` |
| source is `setdefault`, never overwritten | `{"source": "caller-set"}` | `{"source": "caller-set"}` |

And the file/log split that gotcha 1 fixes: the file is written at lines 134-136 **before** `emit` is
called at line 137, so the file on disk has no `source`. Measured by running the reference's
`process` with a stub agent and reading the file it wrote back: `source` absent from the file,
present in the log line. Pinned by `one_record_serves_both_the_file_and_the_log`.

## Call shapes -- 5 rows, pinned in `tests/record.rs`

| shape | fields | measured outcome of the reference's own log rule |
|---|---|---|
| echo | `tool, command, mode, executed: false, echo` | would run |
| gate refusal | `tool, command, mode, executed: false, refused` | refused |
| execution | `tool, command, mode, executed: true, rc, ok, stdout, stderr` | ran, `rc` reported |
| plan refusal | `tool, executed: false, refused` (no command) | refused |
| not found / timeout | `tool, command, mode, executed: false, refused` | refused |

`rc = 3` is reported as `ok: false`, not raised; this crate reads it as `failed`.

## Rounding -- 4 rows, pinned in `tests/elapsed.rs`

`round(x, 2)` at line 131, which is half-to-even on the binary value:

| seconds | measured | this crate |
|---|---|---|
| 0.125 | 0.12 | 12 hundredths |
| 0.135 | 0.14 | 14 hundredths |
| 2.675 | 2.67 | 267 hundredths |
| 1.005 | 1.0 | 100 hundredths |

Further rows in the same table (`0.005`, `0.015`, `0.375`, `0.625`, `0.0`, `2.0`, `123.456`) were
measured the same way.

## Where this crate deliberately differs

Each row is a gotcha, not a drift.

| reference behaviour | this crate | gotcha |
|---|---|---|
| any string is recorded as `run_mode` (`whatever` was measured) | only `echo-only` and `execute`; anything else is refused with `unknown_run_mode` | 6 |
| `results: null` raises `TypeError`; `results: "nope"` silently becomes no calls | `null` and absent are no results; any other non-array is refused with `results_not_array` | 3 |
| non-object `results` entries are filtered out (line 119) | dropped from `calls`, counted in `malformed_results` | 4 |
| `source` defaults to the reference's own product name | no default; the key is absent unless the caller supplies one | 9 |
| `at` and the result file name come from the clock (lines 121, 134) | `at` is caller-supplied and shape-checked; no file name is produced | 8 |
| the record carries no outcome | each call carries a derived `outcome`; the record carries `no_proposal` or the outcomes | 2 |
| `emit` mutates the record it is given (line 52) | the record is built once and never mutated; `Record::new` takes the proposal by reference | 1 |
