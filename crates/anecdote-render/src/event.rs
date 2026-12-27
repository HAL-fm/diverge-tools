//! The event, as the renderer reads it.
//!
//! The reference read its payload as a mapping and interpolated whatever it found with Python's
//! `str()`, so a numeric bridge field became `5`, a boolean status `True` and a null container
//! `None`. A crate that renders a customer-facing sentence cannot print a number where a name
//! belongs, so every field arrives as a [`Field`] and only the shape the reference's output was
//! text for is accepted.

/// One value a telemetry field carries.
///
/// The five shapes are the ones a JSON payload can put in a field. Text is the only shape a
/// narrative accepts; the others are refused with
/// [`RenderError::FieldNotText`](crate::RenderError::FieldNotText) or
/// [`RenderError::StatusNotNumeric`](crate::RenderError::StatusNotNumeric) rather than rendered,
/// which is the decision recorded in the crate docs (gotcha 8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Field<'a> {
    /// The key is not present. The field's default applies.
    Absent,
    /// The key is present and its value is null.
    Null,
    /// The key is present and its value is text.
    Text(&'a str),
    /// The key is present and its value is an integer.
    Integer(i64),
    /// The key is present and its value is a boolean.
    Boolean(bool),
}

impl<'a> Field<'a> {
    /// A text field.
    pub fn text(value: &'a str) -> Field<'a> {
        Field::Text(value)
    }

    /// The text this field carries, if it carries text.
    pub fn as_text(self) -> Option<&'a str> {
        match self {
            Field::Text(value) => Some(value),
            Field::Absent | Field::Null | Field::Integer(_) | Field::Boolean(_) => None,
        }
    }
}

impl<'a> From<&'a str> for Field<'a> {
    fn from(value: &'a str) -> Field<'a> {
        Field::Text(value)
    }
}

impl From<i64> for Field<'_> {
    fn from(value: i64) -> Field<'static> {
        Field::Integer(value)
    }
}

impl From<bool> for Field<'_> {
    fn from(value: bool) -> Field<'static> {
        Field::Boolean(value)
    }
}

/// One telemetry event.
///
/// The fields are the reference's `tenant_id`, `event_meta.raw_message`,
/// `host_meta.container`, `host_meta.hostname`, `event_meta.timestamp`,
/// `event_meta.status_code` and the top-level `bridge_protocol`, in the order the reference
/// read them. Every one of them is optional: the defaults are `global`, `""`, `workload`,
/// `host`, no timestamp, 500 and no bridge.
///
/// ```
/// use anecdote_render::Event;
///
/// let event = Event::new("pq: too many connections")
///     .with_tenant("tenant-a")
///     .with_container("checkout")
///     .with_timestamp("2026-10-31T01:02:03Z")
///     .with_status(503);
/// assert_eq!(event.tenant().as_text(), Some("tenant-a"));
/// assert_eq!(event.status().as_text(), None);
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event<'a> {
    raw_message: Field<'a>,
    tenant: Field<'a>,
    container: Field<'a>,
    hostname: Field<'a>,
    timestamp: Field<'a>,
    status: Field<'a>,
    bridge_protocol: Field<'a>,
}

impl<'a> Event<'a> {
    /// An event whose only field is the raw message.
    ///
    /// Text is the only shape a message accepts; a message that is not text is refused at render
    /// with `field_not_text`, which is why this takes `impl Into<Field>` rather than `&str`.
    pub fn new(raw_message: impl Into<Field<'a>>) -> Event<'a> {
        Event {
            raw_message: raw_message.into(),
            tenant: Field::Absent,
            container: Field::Absent,
            hostname: Field::Absent,
            timestamp: Field::Absent,
            status: Field::Absent,
            bridge_protocol: Field::Absent,
        }
    }

    /// The raw message the markers are matched against.
    #[must_use]
    pub fn raw_message(&self) -> Field<'a> {
        self.raw_message
    }

    /// The tenant the headline names. Default `global`.
    #[must_use]
    pub fn tenant(&self) -> Field<'a> {
        self.tenant
    }

    /// The container the narrative names. Default `workload`.
    #[must_use]
    pub fn container(&self) -> Field<'a> {
        self.container
    }

    /// The host the location bulletin names. Default `host`.
    #[must_use]
    pub fn hostname(&self) -> Field<'a> {
        self.hostname
    }

    /// The event's instant, in the ISO-8601 subset [`synthesize`](crate::synthesize) accepts.
    #[must_use]
    pub fn timestamp(&self) -> Field<'a> {
        self.timestamp
    }

    /// The status code. Default 500.
    #[must_use]
    pub fn status(&self) -> Field<'a> {
        self.status
    }

    /// The bridge protocol a bulletin names, when the event carries one.
    #[must_use]
    pub fn bridge_protocol(&self) -> Field<'a> {
        self.bridge_protocol
    }

    /// Set the raw message.
    #[must_use]
    pub fn with_raw_message(mut self, value: impl Into<Field<'a>>) -> Event<'a> {
        self.raw_message = value.into();
        self
    }

    /// Set the tenant.
    #[must_use]
    pub fn with_tenant(mut self, value: impl Into<Field<'a>>) -> Event<'a> {
        self.tenant = value.into();
        self
    }

    /// Set the container.
    #[must_use]
    pub fn with_container(mut self, value: impl Into<Field<'a>>) -> Event<'a> {
        self.container = value.into();
        self
    }

    /// Set the host.
    #[must_use]
    pub fn with_hostname(mut self, value: impl Into<Field<'a>>) -> Event<'a> {
        self.hostname = value.into();
        self
    }

    /// Set the timestamp.
    #[must_use]
    pub fn with_timestamp(mut self, value: impl Into<Field<'a>>) -> Event<'a> {
        self.timestamp = value.into();
        self
    }

    /// Set the status code.
    #[must_use]
    pub fn with_status(mut self, value: impl Into<Field<'a>>) -> Event<'a> {
        self.status = value.into();
        self
    }

    /// Set the bridge protocol.
    #[must_use]
    pub fn with_bridge_protocol(mut self, value: impl Into<Field<'a>>) -> Event<'a> {
        self.bridge_protocol = value.into();
        self
    }
}
