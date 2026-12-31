# canonical-json

The bytes a signature covers. Two tools that sign the same document have to agree on its bytes
without asking each other, so this crate is the single implementation of that rule in the workspace:
signature fields are removed, timestamps are normalised, and the document is written as JSON with
sorted keys, compact separators, UTF-8 and no trailing newline. It is a strict rule on purpose. Two
cases that a general-purpose canonicaliser would approximate are refused outright, because a
verifier must never silently canonicalise something the signer canonicalised differently.

## Inputs and outputs

- `Value` is the input type: `Null`, `Bool`, `Integer`, `UInteger`, `Float`, `Text`, `Timestamp`,
  `Date`, `Array` and `Object(BTreeMap<String, Value>)`. `Value::object(pairs)` builds an object.
- `from_json(&str) -> Result<Value, Error>` parses JSON. Floats are kept at load time so the refusal
  can name their path; they fail at canonicalisation.
- `canonical(&Value) -> Result<Value, Error>` returns the stripped, normalised form.
- `canonical_bytes(&Value) -> Result<Vec<u8>, Error>` and `canonical_string(&Value) -> Result<String,
  Error>` return the bytes themselves.
- `canonical_sha256(&Value) -> Result<String, Error>` returns `hex(sha256(canonical_bytes))`, 64
  lowercase characters, which is the form a manifest cites.
- `CANONICAL_RULE` names the rule and `SIGNATURE_FIELDS` is the list of root-relative paths removed
  before writing.

## Refusal codes

The refusals are variants of `Kind`, carried on `Error` together with the dotted `path()` to the
offending value. They are typed rather than string-coded, so a caller matches on the variant.

| variant | means |
|---|---|
| `Kind::FloatRefused(f64)` | A float was present. Number formatting differs between implementations, so the type is excluded rather than approximated. |
| `Kind::NonAsciiKey(String)` | An object key was not ASCII, so key order could depend on the implementation's collation. |
| `Kind::NotATimestamp(String)` | A scalar the loader typed as a timestamp is not one. |
| `Kind::NotADate(String)` | A scalar the loader typed as a date is not one. |
| `Kind::Unparseable(String)` | The input was not JSON. |

## Seams the caller supplies

None, and that is the point: no clock, no file, no socket, no environment, no configuration. The one
thing a caller must get right is typing. A loader that keeps every unquoted scalar as a `String`
loses the distinction between a timestamp and text, and two documents that the reference
canonicalises differently would then collapse into one form. `Value::Timestamp` and `Value::Date` are
the variants an adapter sets for unquoted scalars; `Value::Text` is a string and is never touched.

## Example

```rust
use canonical_json::{Kind, Value, canonical_string, from_json};

// Keys are sorted and the separators are compact, whatever order they arrived in.
let document = from_json(r#"{"b": "second", "a": "first"}"#).expect("valid JSON");
assert_eq!(
    canonical_string(&document).expect("canonical"),
    r#"{"a":"first","b":"second"}"#
);

// A signature cannot be inside what it signs: the field is removed first.
let mut signed = document.clone();
if let Value::Object(map) = &mut signed {
    map.insert(
        "storage".to_owned(),
        Value::object([("signed_manifest", Value::Text("a tag".to_owned()))]),
    );
}
assert_eq!(
    canonical_string(&signed).expect("canonical"),
    r#"{"a":"first","b":"second","storage":{}}"#
);

// A timestamp the loader typed is normalised to UTC with a trailing Z.
let stamp = Value::Timestamp("2026-09-22T12:00:00+02:00".to_owned());
assert_eq!(
    canonical_string(&stamp).expect("canonical"),
    "\"2026-09-22T10:00:00Z\""
);

// A float is refused rather than formatted, and the refusal names where it was.
let float = from_json(r#"{"n": 1.5}"#).expect("valid JSON");
let refused = canonical_string(&float).expect_err("a float is refused");
assert_eq!(refused.path(), "root.n");
assert!(matches!(refused.kind(), Kind::FloatRefused(_)));
```
