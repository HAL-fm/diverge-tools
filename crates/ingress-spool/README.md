# ingress-spool

The atomic hand-off of one inbound message to a watcher. A receiving server hands a message to a hook
as three parts: the headers it stamped on it, the headers it was sent with, and its contents. This
crate turns those three parts into RFC 822 bytes, names the file from values the caller supplies, and
returns the write-and-rename plan. The caller writes the bytes and does the rename; nothing here
touches a directory.

## Inputs and outputs

- `Header::new("Subject", "Hello") -> Result<Header, Refusal>` validates one header line: the name must
  be an RFC 822 field name and the value must carry no control character other than a folded
  continuation. `line()` renders it.
- `Payload::new(server_headers, headers, contents)` holds the three parts. Server headers are written
  first, each line ends with CRLF, every header value has its surrounding whitespace removed, and the
  contents are appended exactly as they arrived, so a body with bare LF keeps them. `bytes()` and
  `byte_len()` are the serialised form.
- `Instant::at(secs, micros)?` or `Instant::from_epoch_micros(n)?` is the clock reading.
  `NameParts::new(instant, pid, host, suffix: Option<&str>) -> Result<NameParts, Refusal>` renders
  `<seconds>.M<pid>P<microseconds>[S<suffix>].<host>`; `render()` is the destination name and
  `staging()` appends `.partial`.
- `plan(&Payload, NameParts, max_bytes, existing: &[String]) -> Result<Plan, Refusal>`. `Plan` carries
  `bytes()`, `destination_name()`, `staging_name()` and `byte_len()`.
- `Plan::staged() -> Staged` is what the caller has after writing the bytes under the staging name, and
  `Staged::renamed() -> Outcome` is what it has after the rename returned success. `Outcome::is_accepted()`
  and `Outcome::code()` are the report to the sender; `write_failed` and `rename_failed` are the other
  two ends. `Outcome::Accepted` is reachable no other way.

`existing` is every name the caller found in both directories, so a leftover staging file is refused
as well as a destination name.

## Refusal codes

| code | what it means |
|---|---|
| `message_not_object` | the message field was present but was not an object, so it has no headers and no contents |
| `header_not_pair` | a header entry was a list whose length is not two |
| `header_not_text` | a header entry was a bare string, which cannot be a name and a value |
| `headers_not_list` | one of the two header lists was present but was not an array |
| `header_name_not_text` | a header entry's name was not a string |
| `header_value_not_text` | a header entry's value was neither a string nor null |
| `header_name_missing` | a header name was empty, so the line would read `: value` |
| `header_name_char` | a header name carried a character an RFC 822 field name cannot |
| `header_value_control` | a header value carried a line break that is not a folded continuation, or another control character |
| `contents_not_text` | the contents were neither a string nor null |
| `payload_too_large` | the serialised message is larger than the caller's limit, and is refused rather than truncated |
| `micros_out_of_range` | a caller-supplied microsecond count does not fit in one second |
| `instant_out_of_range` | an epoch microsecond count does not fit the seconds field of a name |
| `empty_name_part` | a caller-supplied text part of a name was empty |
| `delimiter_in_name` | a text part carried the delimiter the name is joined with |
| `separator_in_name` | a text part carried a path separator, so the name would escape its directory |
| `control_in_name` | a text part carried a control character or whitespace |
| `name_collision` | a name the plan would use is already present |

An outcome adds two codes of its own, `write_failed` and `rename_failed`, plus `accepted` for the one
that succeeded. A refusal means no bytes were produced and no plan exists.

## Seams the caller supplies

Nothing is injected through a trait, because every effect here is a caller step rather than a service
to substitute:

- the clock, as an `Instant` value rather than a reading;
- the process id and the host name, as arguments to `NameParts::new`;
- the two directories (`spool/tmp` and `spool/new` in a typical deployment), which the caller creates;
- the write and the rename, carried out from a `Plan`;
- the size limit, as `max_bytes`;
- the protocol status code, which is the caller's to answer with.

That is safe because the plan is a value, not evidence that anything happened: only
`Plan::staged().renamed()` produces `Outcome::Accepted`, so a failed write or a failed rename cannot
be reported as a delivery.

## Example

This is the crate's own doctest, with the hidden `main` wrapper written out.

```rust
use ingress_spool::{Header, Instant, NameParts, Payload, plan};

fn main() -> Result<(), ingress_spool::Refusal> {
    let payload = Payload::new(
        vec![Header::new("Received", "by mx1.mail.example")?],
        vec![Header::new("Subject", "Hello")?],
        "Body line\n",
    );
    let parts = NameParts::new(
        Instant::at(1_800_000_000, 123_456)?,
        4242,
        "mail.example",
        Some("0001"),
    )?;
    let plan = plan(&payload, parts, 1 << 20, &[])?;

    assert_eq!(
        plan.destination_name(),
        "1800000000.M4242P123456S0001.mail.example"
    );
    assert_eq!(
        plan.staging_name(),
        "1800000000.M4242P123456S0001.mail.example.partial"
    );
    assert_eq!(
        plan.bytes(),
        b"Received: by mx1.mail.example\r\nSubject: Hello\r\n\r\nBody line\n"
    );

    // The caller writes the bytes under the staging name, then renames. Only then is it accepted.
    let outcome = plan.staged().renamed();
    assert!(outcome.is_accepted());
    Ok(())
}
```
