//! The CloudEvents 1.0 envelope, and the two ambient values it needs named.
//!
//! [`envelope`] reads a [`crate::Event`] and produces an [`Envelope`]: the attribute set the
//! specification requires, the attributes this crate always sets, a `data` object with the lifecycle
//! fields in it, and any extension attributes a caller adds. The wall clock arrives as a [`Clock`] and
//! the event id as an [`IdSource`], so the same event and the same two stubs produce the same bytes —
//! which is the only way a signature over those bytes can be tested at all.
//!
//! # `data` cannot overwrite what the signature is checked against
//!
//! The reference builds `data` by spreading the caller's payload first and the envelope's own fields
//! second, and this keeps that order: a producer that sends `{"tenant": "someone-else"}` in its
//! payload does not get to change the tenant the verifier reads. A port that merged the other way
//! round would look identical on every fixture that does not try.

use std::collections::BTreeMap;

use canonical_json::Value;

use crate::{Error, Event};

/// The only `specversion` this crate writes or accepts.
pub const SPEC_VERSION: &str = "1.0";

/// Attributes this crate owns; an extension may not use one of these names.
const RESERVED: &[&str] = &[
    "specversion",
    "id",
    "source",
    "type",
    "time",
    "subject",
    "datacontenttype",
    "data",
];

/// Where the current time comes from.
///
/// Epoch seconds, not a formatted string: a clock that hands back text has already decided the format,
/// and then the format is untested. Negative values are refused by [`format_utc`].
pub trait Clock {
    /// Seconds since the Unix epoch, UTC.
    fn epoch_seconds(&self) -> i64;
}

/// A clock that always answers the same instant — for tests and for replaying a recorded event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FixedClock(pub i64);

impl Clock for FixedClock {
    fn epoch_seconds(&self) -> i64 {
        self.0
    }
}

/// Where event ids come from.
///
/// The reference mints `uuid4().hex`. Randomness is an ambient authority, so it lives here as a seam:
/// a deployment supplies a UUID generator, a test supplies a counter, and neither is baked in.
pub trait IdSource {
    /// A fresh id. An empty id is refused by [`envelope`].
    fn next_id(&self) -> String;
}

/// A deterministic [`IdSource`]: `prefix-1`, `prefix-2`, …
#[derive(Debug)]
pub struct Counter {
    prefix: String,
    next: std::sync::atomic::AtomicU64,
}

impl Counter {
    /// Start a counter at one.
    #[must_use]
    pub fn new(prefix: impl Into<String>) -> Self {
        Self {
            prefix: prefix.into(),
            next: std::sync::atomic::AtomicU64::new(1),
        }
    }
}

impl IdSource for Counter {
    fn next_id(&self) -> String {
        let n = self.next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        format!("{}-{n}", self.prefix)
    }
}

/// How an envelope's attributes are spelled.
///
/// The `source` URI is estate vocabulary — the reference used a tenant-scoped path with its own
/// prefix — so it arrives as data, not as a constant. The prefix must be absolute and end in `/`, and
/// `source` is then `prefix/tenant/system`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spec {
    prefix: String,
    datacontenttype: Option<String>,
}

impl Spec {
    /// A spec whose envelopes declare `application/json`.
    ///
    /// # Errors
    ///
    /// [`Error::Attribute`] when the prefix is not absolute or does not end in `/`: a prefix that is
    /// missing its separator silently produces `…/tenant-1system-a` as a source, and a source with no
    /// scheme-relative form is not a URI reference.
    pub fn new(prefix: impl Into<String>) -> Result<Self, Error> {
        let prefix = prefix.into();
        if !prefix.starts_with('/') || !prefix.ends_with('/') {
            return Err(Error::Attribute {
                name: "source",
                problem: "the source prefix must start and end with '/'",
            });
        }
        if prefix.contains("..") {
            return Err(Error::Attribute {
                name: "source",
                problem: "the source prefix must not contain '..'",
            });
        }
        Ok(Self {
            prefix,
            datacontenttype: Some("application/json".to_owned()),
        })
    }

    /// Emit no `datacontenttype` attribute at all.
    #[must_use]
    pub fn without_datacontenttype(mut self) -> Self {
        self.datacontenttype = None;
        self
    }

    /// The source URI for one tenant and system.
    #[must_use]
    pub fn source_of(&self, tenant: &str, system: &str) -> String {
        format!("{}{tenant}/{system}", self.prefix)
    }
}

/// A CloudEvents 1.0 envelope.
#[derive(Debug, Clone, PartialEq)]
pub struct Envelope {
    /// The event id, unique per emission.
    pub id: String,
    /// The source URI: where the event came from.
    pub source: String,
    /// The event type. The reference calls this the event's name.
    pub kind: String,
    /// `YYYY-MM-DDTHH:MM:SSZ`.
    pub time: String,
    /// What the event is about — the procedure that produced it.
    pub subject: Option<String>,
    /// The media type of `data`.
    pub datacontenttype: Option<String>,
    /// The structured payload.
    pub data: Option<Value>,
    /// Any additional attributes, kept so a signature covers them too.
    pub extensions: BTreeMap<String, Value>,
}

/// Wrap an event in the CloudEvents 1.0 attribute set.
///
/// # Errors
///
/// [`Error::Empty`] when the event's name, tenant, system or procedure is empty;
/// [`Error::Attribute`] when the tenant or system carries a `/` (it would move the event to another
/// source) or the id source returns nothing; [`Error::Time`] when the clock is before the epoch.
pub fn envelope(
    event: &Event,
    spec: &Spec,
    clock: &dyn Clock,
    ids: &dyn IdSource,
) -> Result<Envelope, Error> {
    for (name, value) in [
        ("type", &event.name),
        ("tenant", &event.tenant),
        ("system", &event.system),
        ("subject", &event.procedure),
    ] {
        if value.trim().is_empty() {
            return Err(Error::Empty(name));
        }
    }
    for value in [&event.tenant, &event.system] {
        if value.contains('/') {
            return Err(Error::Attribute {
                name: "source",
                problem: "a tenant or system name must not contain '/': it would move the event to \
                          another source",
            });
        }
    }

    let id = ids.next_id();
    if id.is_empty() {
        return Err(Error::Attribute {
            name: "id",
            problem: "the id source returned an empty id",
        });
    }

    // Structured fields first, then the envelope's own: a payload cannot overwrite the tenant,
    // system or outcome the verifier acts on.
    let mut data: BTreeMap<String, Value> = event.data.clone();
    data.insert(
        "outcome".to_owned(),
        Value::Text(event.outcome.as_str().to_owned()),
    );
    data.insert("tenant".to_owned(), Value::Text(event.tenant.clone()));
    data.insert("system".to_owned(), Value::Text(event.system.clone()));
    data.insert("procedure".to_owned(), Value::Text(event.procedure.clone()));
    data.insert(
        "detail".to_owned(),
        event
            .detail
            .as_ref()
            .map_or(Value::Null, |detail| Value::Text(detail.clone())),
    );

    Ok(Envelope {
        id,
        source: spec.source_of(&event.tenant, &event.system),
        kind: event.name.clone(),
        time: format_utc(clock.epoch_seconds())?,
        subject: Some(event.procedure.clone()),
        datacontenttype: spec.datacontenttype.clone(),
        data: Some(Value::Object(data)),
        extensions: BTreeMap::new(),
    })
}

impl Envelope {
    /// The envelope as a canonical value: the attribute set a signature covers.
    #[must_use]
    pub fn to_value(&self) -> Value {
        let mut map: BTreeMap<String, Value> = self.extensions.clone();
        map.insert(
            "specversion".to_owned(),
            Value::Text(SPEC_VERSION.to_owned()),
        );
        map.insert("id".to_owned(), Value::Text(self.id.clone()));
        map.insert("source".to_owned(), Value::Text(self.source.clone()));
        map.insert("type".to_owned(), Value::Text(self.kind.clone()));
        map.insert("time".to_owned(), Value::Text(self.time.clone()));
        if let Some(subject) = &self.subject {
            map.insert("subject".to_owned(), Value::Text(subject.clone()));
        }
        if let Some(kind) = &self.datacontenttype {
            map.insert("datacontenttype".to_owned(), Value::Text(kind.clone()));
        }
        if let Some(data) = &self.data {
            map.insert("data".to_owned(), data.clone());
        }
        Value::Object(map)
    }

    /// The canonical bytes a signature covers.
    ///
    /// # Errors
    ///
    /// [`Error::Canonical`] when the envelope holds something the canonical rule refuses — a float, a
    /// non-ASCII key.
    pub fn canonical(&self) -> Result<Vec<u8>, Error> {
        canonical_json::canonical_bytes(&self.to_value()).map_err(Error::Canonical)
    }

    /// Read an envelope back from a JSON value, refusing anything malformed.
    ///
    /// # Errors
    ///
    /// [`Error::Shape`] when the value is not an object; [`Error::SpecVersion`] for any version but
    /// `1.0`; [`Error::Attribute`] for a missing, wrongly typed or empty required attribute, or an
    /// extension whose name collides with a reserved one; [`Error::Time`] for a time this crate would
    /// not have written.
    pub fn parse(value: &Value) -> Result<Self, Error> {
        let Value::Object(map) = value else {
            return Err(Error::Shape("the envelope is not a JSON object"));
        };

        let text = |name: &'static str| -> Result<String, Error> {
            match map.get(name) {
                Some(Value::Text(text)) => Ok(text.clone()),
                Some(Value::Float(_)) => Err(Error::Attribute {
                    name,
                    problem: "a float cannot be canonicalised",
                }),
                Some(_) => Err(Error::Attribute {
                    name,
                    problem: "expected a string",
                }),
                None => Err(Error::Attribute {
                    name,
                    problem: "required attribute is missing",
                }),
            }
        };
        let required = |name: &'static str| -> Result<String, Error> {
            let value = text(name)?;
            if value.is_empty() {
                return Err(Error::Attribute {
                    name,
                    problem: "required attribute is empty",
                });
            }
            Ok(value)
        };

        let specversion = required("specversion")?;
        if specversion != SPEC_VERSION {
            return Err(Error::SpecVersion(specversion));
        }

        let optional = |name: &'static str| -> Result<Option<String>, Error> {
            match map.get(name) {
                None => Ok(None),
                Some(Value::Text(text)) if text.is_empty() => Err(Error::Attribute {
                    name,
                    problem: "attribute is present but empty",
                }),
                Some(Value::Text(text)) => Ok(Some(text.clone())),
                Some(_) => Err(Error::Attribute {
                    name,
                    problem: "expected a string",
                }),
            }
        };

        let time = required("time")?;
        parse_utc(&time)?;

        let data = match map.get("data") {
            None => None,
            Some(value @ Value::Object(_)) => Some(value.clone()),
            Some(_) => {
                return Err(Error::Attribute {
                    name: "data",
                    problem: "structured content must be a JSON object",
                });
            }
        };

        let mut extensions = BTreeMap::new();
        for (name, value) in map {
            if RESERVED.contains(&name.as_str()) {
                continue;
            }
            if name.is_empty()
                || !name
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
            {
                return Err(Error::Attribute {
                    name: "extension",
                    problem: "an extension attribute name is lowercase ASCII letters and digits",
                });
            }
            extensions.insert(name.clone(), value.clone());
        }

        Ok(Self {
            id: required("id")?,
            source: required("source")?,
            kind: required("type")?,
            time,
            subject: optional("subject")?,
            datacontenttype: optional("datacontenttype")?,
            data,
            extensions,
        })
    }
}

/// Format epoch seconds as the timestamp this crate writes: `YYYY-MM-DDTHH:MM:SSZ`.
///
/// # Errors
///
/// [`Error::Time`] for a negative epoch (a clock before 1970 is a clock fault, not a time) or a year
/// past 9999.
pub fn format_utc(epoch: i64) -> Result<String, Error> {
    if epoch < 0 {
        return Err(Error::Time(format!(
            "{epoch}: a clock reading before the epoch is a faulty clock, not a timestamp"
        )));
    }
    let days = epoch.div_euclid(86_400);
    let seconds = epoch.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    if year > 9999 {
        return Err(Error::Time(format!("{epoch}: year {year} is past 9999")));
    }
    Ok(format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        seconds / 3600,
        (seconds % 3600) / 60,
        seconds % 60
    ))
}

/// Read the timestamp this crate writes, refusing anything else.
///
/// # Errors
///
/// [`Error::Time`] for a shape other than `YYYY-MM-DDTHH:MM:SSZ`, a day that does not exist in that
/// month, or a time out of range.
pub fn parse_utc(text: &str) -> Result<i64, Error> {
    let bad = || Error::Time(text.to_owned());
    let bytes = text.as_bytes();
    if bytes.len() != 20
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || bytes[10] != b'T'
        || bytes[13] != b':'
        || bytes[16] != b':'
        || bytes[19] != b'Z'
    {
        return Err(bad());
    }
    let digits = |from: usize, to: usize| -> Result<i64, Error> {
        let mut value = 0_i64;
        for byte in &bytes[from..to] {
            if !byte.is_ascii_digit() {
                return Err(bad());
            }
            value = value * 10 + i64::from(byte - b'0');
        }
        Ok(value)
    };
    let year = digits(0, 4)?;
    let month = digits(5, 7)?;
    let day = digits(8, 10)?;
    let hour = digits(11, 13)?;
    let minute = digits(14, 16)?;
    let second = digits(17, 19)?;

    if !(1970..=9999).contains(&year) {
        return Err(bad());
    }
    if !(1..=12).contains(&month) {
        return Err(bad());
    }
    let month = u32::try_from(month).map_err(|_| bad())?;
    let day = u32::try_from(day).map_err(|_| bad())?;
    if day == 0 || day > days_in_month(year, month) {
        return Err(bad());
    }
    if hour > 23 || minute > 59 || second > 59 {
        return Err(bad());
    }

    Ok(days_from_civil(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second)
}

/// Whether a year is a leap year, in the Gregorian calendar the rule assumes.
#[must_use]
pub fn is_leap_year(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

/// Days in a month, accounting for leap years.
#[must_use]
pub fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 0,
    }
}

/// Days since 1970-01-01 to a proleptic Gregorian date (Howard Hinnant's algorithm).
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let yoe = year - era * 400;
    let month = i64::from(month);
    let doy = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The date a day number falls on (Howard Hinnant's algorithm).
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (if month <= 2 { year + 1 } else { year }, month, day)
}
