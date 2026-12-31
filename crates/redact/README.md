# redact

Redacts sensitive data in text and in nested payloads. Three signals decide a redaction, and they are
independent: shape (a value that looks like a known secret format), meaning (a field whose name says
it holds a secret, whatever the value looks like) and identity (a literal the operator registered).
Pattern-only redaction cannot see a field's meaning, which is why the key-name signal exists.

## Inputs and outputs

- `Redactor::defaults() -> Result<Redactor, Error>`, or `Redactor::new(Catalog)`. A `Catalog` is
  `patterns: Vec<(String, String)>`, `mask_style: MaskStyle`, `sensitive_keys: BTreeSet<String>`,
  `containers: ContainerPolicy` and `literals: Vec<String>`. `Catalog::from_json(&str)` reads that
  shape from text and `DEFAULT_CATALOG` is the bundled one.
- `redact_text(&str) -> Redaction`, `redact(&Value) -> Redaction`, and
  `redact_text_in_place(&mut String) -> Redaction`, which zeroizes the caller's buffer before
  writing the result back.
- `Redaction` carries `data: Value` (a string in, a string out; a document in, a document out),
  `redacted: Vec<String>` (the categories, never the values), and answers `was_redacted()`,
  `counts() -> BTreeMap<&str, usize>` and `text() -> Option<&str>`.
- `register_pattern`, `register_literal`, `scrub_literals`, and the free
  `scrub_buffers(&mut [Vec<u8>]) -> usize` for a rotation.

Mask styles are `Full` (`[REDACTED:<name>]`, the only style that leaks nothing), `Partial` (first
and last two characters, above six) and `Hash` (`[HASH:<name>:<12 hex>]`). A hit under a sensitive
key is named `key:<name>`.

## Refusal codes

None with a stable code: every input is accepted by the redaction path, and the conditions that can
fail come back as `redact::Error` carrying a sentence rather than a code, so a caller cannot route
on them. Those conditions are malformed catalog JSON, a document that is not an object, an unknown
top-level catalog key, a pattern entry that is not a string or an object with a `regex` string, an
unknown `mask_style` or `sensitive_key_containers`, and a pattern the engine cannot compile.

What that implies for a caller: redaction never fails on a payload, so a value the catalog does not
recognise passes through unchanged. A secret you expected to be masked and was not is a catalog
question, not an error.

## Seams the caller supplies

- The catalog: patterns, sensitive keys, registered literals, the mask style and the container
  policy. `Catalog::defaults()` is the bundled one; an operator supplies its own.
- The payloads. A `&str` the caller still holds is not wiped - that memory is the caller's - which is
  why `redact_text_in_place` takes a `&mut String` and `scrub_literals` wipes the literals this
  crate owns.
- No file, no socket, no environment, no clock.

## Example

```rust
use redact::{Redactor, Value};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let redactor = Redactor::defaults()?;

    // Shape: a value that looks like a known secret, found in free text.
    let text = redactor.redact_text("request from 198.51.100.7 sent by user@example.com");
    assert!(text.was_redacted());
    let out = text.text().expect("text in, text out");
    assert!(!out.contains("198.51.100.7"));
    assert!(!out.contains("user@example.com"));
    assert!(out.contains("[REDACTED:email]"));

    // Meaning: a field whose name says it holds a secret, whatever the value looks like.
    let payload: Value = r#"{"tenant": "acme", "api_key": "two plain words"}"#.parse()?;
    let document = redactor.redact(&payload);
    assert_eq!(
        document.data["api_key"],
        Value::String("[REDACTED:api_key]".to_owned())
    );
    assert_eq!(document.data["tenant"], Value::String("acme".to_owned()));

    // The hit list names the category, never the value.
    assert_eq!(document.counts().get("key:api_key").copied(), Some(1));
    Ok(())
}
```
