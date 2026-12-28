//! The refusal vocabulary: one [`Error`] with a stable [`Error::code`], typed [`Finding`]s for
//! facts that do not stop a render, and the [`DriftReport`] a gate returns.

use std::fmt;

/// A fact a render observed and did not refuse.
///
/// A finding is not an error: the render completed and the output is usable. It carries a stable
/// `code` so a caller can decide whether it is worth reporting, and a `detail` that names the
/// record it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    /// A stable reason code, for example `alias-unknown-host`.
    pub code: &'static str,
    /// What was observed, naming the record.
    pub detail: String,
}

impl Finding {
    /// Build a finding.
    pub fn new(code: &'static str, detail: impl Into<String>) -> Self {
        Self {
            code,
            detail: detail.into(),
        }
    }
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.detail)
    }
}

/// A typed refusal, each variant with a stable reason code.
///
/// The reference raised `SystemExit`, `ValueError`, `KeyError`, `IndexError` or `TypeError` for
/// every one of these; the crate returns a value a caller can match on and report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// A field carries a character the renderer refuses to interpolate: a quote, whitespace, a
    /// carriage return, a line feed, or a `#`.
    UnsafeField {
        /// The field being validated.
        field: &'static str,
        /// The refused value.
        value: String,
    },
    /// A field that reaches the output is empty.
    EmptyField {
        /// The field being validated.
        field: &'static str,
    },
    /// A value that has to be a DNS name is not one.
    InvalidName {
        /// The field being validated.
        field: &'static str,
        /// The refused value.
        value: String,
    },
    /// A value that has to be an IP address is not one.
    InvalidAddress {
        /// The field being validated.
        field: &'static str,
        /// The refused value.
        value: String,
    },
    /// An address carries a zone scope suffix such as `%eth0` and cannot be rendered.
    ScopedAddress {
        /// The field being validated.
        field: &'static str,
        /// The refused value.
        value: String,
    },
    /// A value that has to be a network block is not one.
    InvalidNetwork {
        /// The field being validated.
        field: &'static str,
        /// The refused value.
        value: String,
    },
    /// A numeric field is negative.
    NegativeNumber {
        /// The field being validated.
        field: &'static str,
        /// The refused value.
        value: i64,
    },
    /// A numeric field is outside the range it has to fit.
    OutOfRange {
        /// The field being validated.
        field: &'static str,
        /// The refused value.
        value: i64,
    },
    /// A part of a deployment that a renderer needs is absent.
    MissingField {
        /// The absent field.
        field: &'static str,
    },
    /// A host record id appears twice.
    DuplicateHostId {
        /// The repeated id.
        id: String,
    },
    /// One name would resolve to two addresses in one view.
    NameCollision {
        /// The view the collision is in.
        view: String,
        /// The name carried by both records.
        name: String,
        /// The address already emitted for the name.
        first: String,
        /// The address the refused record asked for.
        second: String,
    },
    /// A host publishes in a view and carries no address for it.
    MissingAddress {
        /// The host id.
        id: String,
        /// The view it publishes in.
        view: String,
    },
    /// A LAN-style name carries no zone, so an alias has no zone to inherit.
    LanNameWithoutZone {
        /// The host id.
        id: String,
        /// The name that has no dot.
        name: String,
    },
    /// Two alias groups name the same host, so their order would decide the output.
    DuplicateAliasGroup {
        /// The host id both groups name.
        host: String,
    },
    /// Two resources of one kind carry one name, so the later one would silently win.
    DuplicateResource {
        /// The kind of resource, for example `router`.
        kind: &'static str,
        /// The repeated name.
        name: String,
    },
    /// An agent carries more than one transport key for the plane.
    MultipleTransportKeys {
        /// The agent id.
        id: String,
    },
    /// A public key is not a 32-byte key written as 64 hexadecimal characters.
    InvalidPublicKey {
        /// The agent id.
        id: String,
        /// Why the key was refused.
        detail: String,
    },
    /// A transport key names a relay that is not the deployment's relay.
    RelayMismatch {
        /// The agent id.
        id: String,
        /// The relay the record names.
        relay: String,
        /// The relay the deployment names.
        expected: String,
    },
    /// A transport key names a community that is not the deployment's community.
    CommunityMismatch {
        /// The agent id.
        id: String,
        /// The community the record names.
        community: String,
        /// The community the deployment names.
        expected: String,
    },
    /// A published agent has no purpose record and the deployment requires one.
    MissingPurpose {
        /// The agent id.
        id: String,
    },
    /// A purpose record declares no entry for the plane.
    NoPlaneEntry {
        /// The agent id.
        id: String,
        /// The plane name.
        plane: String,
    },
    /// A purpose record gives the plane a role other than the one that may speak on it.
    WrongRole {
        /// The agent id.
        id: String,
        /// The role the record names.
        role: String,
    },
    /// A purpose record carries no purpose text.
    BlankPurpose {
        /// The agent id.
        id: String,
    },
    /// An agent record id appears twice.
    DuplicateAgentId {
        /// The repeated id.
        id: String,
    },
    /// An agent name appears twice, compared with case folded.
    DuplicateAgentName {
        /// The repeated name.
        name: String,
    },
    /// A purpose record carries no subject.
    PurposeWithoutSubject {
        /// The record id, when it has one.
        record: String,
    },
    /// Two purpose records name one subject.
    DuplicatePurpose {
        /// The repeated subject.
        subject: String,
    },
    /// An agent id does not carry the profile's subject prefix.
    AgentOutsidePrefix {
        /// The agent id.
        id: String,
        /// The prefix the profile declares.
        prefix: String,
    },
    /// An identity name is not a single DNS label, so the DNS owner cannot be read back as a name.
    InvalidIdentityName {
        /// The refused name.
        name: String,
    },
    /// A purpose record carries no ingress block to render.
    NoIngress {
        /// The purpose id.
        id: String,
    },
    /// A middleware carries a type the renderer does not know.
    UnsupportedMiddleware {
        /// The middleware name.
        name: String,
        /// The type it names.
        kind: String,
    },
    /// The default certificate names a certificate no record declares.
    UnknownDefaultCertificate {
        /// The name that was looked up.
        name: String,
    },
    /// An output path is absolute, empty, or climbs out of its root.
    UnsafePath {
        /// The refused path.
        path: String,
    },
    /// A TXT record carries a protocol version the resolver does not accept.
    TxtNotVersioned {
        /// The version the record carries.
        got: String,
        /// The version the profile declares.
        expected: String,
    },
    /// A TXT record is missing a field the resolver requires.
    MissingTxtField {
        /// The absent field.
        field: &'static str,
    },
    /// A TXT record carries one field twice, so the later value would silently win.
    RepeatedTxtField {
        /// The repeated field.
        field: String,
    },
    /// A key is neither 64 hexadecimal characters nor base64 that decodes to 32 bytes.
    InvalidKey {
        /// Why the key was refused.
        detail: String,
    },
    /// A base64 value is not strict base64.
    InvalidBase64 {
        /// Why the value was refused.
        detail: String,
    },
    /// A document is not JSON, or not the JSON shape it has to be.
    Json {
        /// What the parser refused.
        detail: String,
    },
    /// A document is missing a field the reader requires.
    MissingDocumentField {
        /// The absent field.
        field: &'static str,
    },
    /// A source the caller read and could not use: the detail is the caller's message.
    Unreadable {
        /// Why the source could not be read.
        detail: String,
    },
    /// The published document carries no identity with this name.
    IdentityNotPublished {
        /// The name that was looked up.
        name: String,
    },
}

impl Error {
    /// The stable reason code for this refusal.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::UnsafeField { .. } => "unsafe-field",
            Self::EmptyField { .. } => "empty-field",
            Self::InvalidName { .. } => "invalid-name",
            Self::InvalidAddress { .. } => "invalid-address",
            Self::ScopedAddress { .. } => "scoped-address",
            Self::InvalidNetwork { .. } => "invalid-network",
            Self::NegativeNumber { .. } => "negative-number",
            Self::OutOfRange { .. } => "out-of-range",
            Self::MissingField { .. } => "missing-field",
            Self::DuplicateHostId { .. } => "duplicate-host-id",
            Self::NameCollision { .. } => "name-collision",
            Self::MissingAddress { .. } => "missing-address",
            Self::LanNameWithoutZone { .. } => "lan-name-without-zone",
            Self::DuplicateAliasGroup { .. } => "duplicate-alias-group",
            Self::DuplicateResource { .. } => "duplicate-resource",
            Self::MultipleTransportKeys { .. } => "multiple-transport-keys",
            Self::InvalidPublicKey { .. } => "invalid-public-key",
            Self::RelayMismatch { .. } => "relay-mismatch",
            Self::CommunityMismatch { .. } => "community-mismatch",
            Self::MissingPurpose { .. } => "missing-purpose",
            Self::NoPlaneEntry { .. } => "no-plane-entry",
            Self::WrongRole { .. } => "wrong-role",
            Self::BlankPurpose { .. } => "blank-purpose",
            Self::DuplicateAgentId { .. } => "duplicate-agent-id",
            Self::DuplicateAgentName { .. } => "duplicate-agent-name",
            Self::PurposeWithoutSubject { .. } => "purpose-without-subject",
            Self::DuplicatePurpose { .. } => "duplicate-purpose",
            Self::AgentOutsidePrefix { .. } => "agent-outside-prefix",
            Self::InvalidIdentityName { .. } => "invalid-identity-name",
            Self::NoIngress { .. } => "no-ingress",
            Self::UnsupportedMiddleware { .. } => "unsupported-middleware",
            Self::UnknownDefaultCertificate { .. } => "unknown-default-certificate",
            Self::UnsafePath { .. } => "unsafe-path",
            Self::TxtNotVersioned { .. } => "txt-not-versioned",
            Self::MissingTxtField { .. } => "missing-txt-field",
            Self::RepeatedTxtField { .. } => "repeated-txt-field",
            Self::InvalidKey { .. } => "invalid-key",
            Self::InvalidBase64 { .. } => "invalid-base64",
            Self::Json { .. } => "json-parse",
            Self::MissingDocumentField { .. } => "missing-document-field",
            Self::IdentityNotPublished { .. } => "identity-not-published",
            Self::Unreadable { .. } => "unreadable",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsafeField { field, value } => {
                write!(
                    f,
                    "{field}: {value:?} carries a character that is not interpolated"
                )
            }
            Self::EmptyField { field } => write!(f, "{field}: empty"),
            Self::InvalidName { field, value } => write!(f, "{field}: {value:?} is not a DNS name"),
            Self::InvalidAddress { field, value } => {
                write!(f, "{field}: {value:?} is not an IP address")
            }
            Self::ScopedAddress { field, value } => {
                write!(
                    f,
                    "{field}: {value:?} carries a zone scope and is not rendered"
                )
            }
            Self::InvalidNetwork { field, value } => {
                write!(f, "{field}: {value:?} is not a network block")
            }
            Self::NegativeNumber { field, value } => {
                write!(f, "{field}: {value} is negative")
            }
            Self::OutOfRange { field, value } => write!(f, "{field}: {value} is out of range"),
            Self::MissingField { field } => write!(f, "{field}: absent"),
            Self::DuplicateHostId { id } => write!(f, "duplicate host id: {id}"),
            Self::NameCollision {
                view,
                name,
                first,
                second,
            } => write!(
                f,
                "view {view}: {name} would resolve to {first} and to {second}"
            ),
            Self::MissingAddress { id, view } => {
                write!(f, "{id}: publishes in {view} but has no {view} address")
            }
            Self::LanNameWithoutZone { id, name } => {
                write!(f, "{id}: LAN name {name:?} has no zone to inherit")
            }
            Self::DuplicateAliasGroup { host } => {
                write!(f, "two alias groups name host {host}")
            }
            Self::DuplicateResource { kind, name } => write!(f, "duplicate {kind}: {name}"),
            Self::MultipleTransportKeys { id } => {
                write!(f, "{id}: more than one transport key for the plane")
            }
            Self::InvalidPublicKey { id, detail } => write!(f, "{id}: public key {detail}"),
            Self::RelayMismatch {
                id,
                relay,
                expected,
            } => write!(
                f,
                "{id}: relay {relay:?} is not the deployment relay {expected:?}"
            ),
            Self::CommunityMismatch {
                id,
                community,
                expected,
            } => write!(
                f,
                "{id}: community {community:?} is not the deployment community {expected:?}"
            ),
            Self::MissingPurpose { id } => {
                write!(f, "{id}: published on the plane but has no purpose record")
            }
            Self::NoPlaneEntry { id, plane } => {
                write!(f, "{id}: purpose record declares no {plane} entry")
            }
            Self::WrongRole { id, role } => {
                write!(
                    f,
                    "{id}: role on the plane is {role:?}, not a speaking role"
                )
            }
            Self::BlankPurpose { id } => write!(f, "{id}: purpose record has no purpose text"),
            Self::DuplicateAgentId { id } => write!(f, "duplicate agent id: {id}"),
            Self::DuplicateAgentName { name } => write!(f, "duplicate agent name {name:?}"),
            Self::PurposeWithoutSubject { record } => {
                write!(f, "{record}: purpose record without a subject")
            }
            Self::DuplicatePurpose { subject } => write!(f, "duplicate purpose for {subject}"),
            Self::AgentOutsidePrefix { id, prefix } => {
                write!(f, "{id}: does not carry the subject prefix {prefix:?}")
            }
            Self::InvalidIdentityName { name } => write!(
                f,
                "identity name {name:?} is not a single DNS label, so a DNS owner cannot carry it"
            ),
            Self::NoIngress { id } => write!(f, "{id}: no ingress block to render"),
            Self::UnsupportedMiddleware { name, kind } => {
                write!(f, "middleware {name}: unsupported type {kind:?}")
            }
            Self::UnknownDefaultCertificate { name } => {
                write!(f, "default certificate {name:?} is not declared")
            }
            Self::UnsafePath { path } => {
                write!(
                    f,
                    "output path {path:?} is absolute, empty or climbs out of its root"
                )
            }
            Self::TxtNotVersioned { got, expected } => {
                write!(f, "TXT carries version {got:?}, expected {expected:?}")
            }
            Self::MissingTxtField { field } => write!(f, "TXT is missing {field}"),
            Self::RepeatedTxtField { field } => write!(f, "TXT carries {field} more than once"),
            Self::InvalidKey { detail } => write!(f, "key: {detail}"),
            Self::InvalidBase64 { detail } => write!(f, "base64: {detail}"),
            Self::Json { detail } => write!(f, "document: {detail}"),
            Self::MissingDocumentField { field } => write!(f, "document has no {field}"),
            Self::Unreadable { detail } => f.write_str(detail),
            Self::IdentityNotPublished { name } => {
                write!(f, "{name:?} is not in the published document")
            }
        }
    }
}

impl std::error::Error for Error {}

/// Whether a rendered surface and a live surface agree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// The rendered surface and the live surface carry the same directives and values.
    InSync,
    /// They differ, at least one surface could not be read, or a rendered file is missing.
    Drift,
}

/// One surface a gate compared, with what it found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Surface {
    /// The surface's name: a directive class, `well-known`, `dns`, or an output path.
    pub name: String,
    /// The difference, in a form a human reads.
    pub detail: String,
}

/// The result of a gate: the surfaces that differ, and nothing when they agree.
///
/// The crate never maps this to an exit code. The reference exited 2 on drift; the caller owns
/// that mapping, because the caller also owns the install, the reload and the notification.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DriftReport {
    /// Every surface that differs, in the order the gate compared them.
    pub surfaces: Vec<Surface>,
}

impl DriftReport {
    /// A report from no surfaces: the live surface equals the rendered one.
    #[must_use]
    pub fn in_sync() -> Self {
        Self::default()
    }

    /// A report from one differing surface.
    pub fn surface(name: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            surfaces: vec![Surface {
                name: name.into(),
                detail: detail.into(),
            }],
        }
    }

    /// A report for a surface that could not be read at all.
    ///
    /// A surface nobody could read is never reported as in sync: not knowing and agreeing are
    /// different facts.
    pub fn unreadable(name: impl Into<String>, detail: impl Into<String>) -> Self {
        Self::surface(name, format!("unreadable: {}", detail.into()))
    }

    /// Add a surface to the report.
    pub fn push(&mut self, name: impl Into<String>, detail: impl Into<String>) {
        self.surfaces.push(Surface {
            name: name.into(),
            detail: detail.into(),
        });
    }

    /// The verdict: [`Verdict::InSync`] only when no surface differs.
    #[must_use]
    pub fn verdict(&self) -> Verdict {
        if self.surfaces.is_empty() {
            Verdict::InSync
        } else {
            Verdict::Drift
        }
    }

    /// Whether the report carries drift.
    #[must_use]
    pub fn is_drift(&self) -> bool {
        self.verdict() == Verdict::Drift
    }

    /// Every detail, one per line, in the order the gate compared them.
    #[must_use]
    pub fn text(&self) -> String {
        self.surfaces
            .iter()
            .map(|surface| surface.detail.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

impl fmt::Display for DriftReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.surfaces.is_empty() {
            return f.write_str("in sync");
        }
        for surface in &self.surfaces {
            writeln!(f, "== drift: {}", surface.name)?;
            writeln!(f, "{}", surface.detail)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{DriftReport, Error, Verdict};

    #[test]
    fn an_empty_report_is_in_sync_and_one_surface_is_drift() {
        assert_eq!(DriftReport::in_sync().verdict(), Verdict::InSync);
        let report = DriftReport::surface("dns", "~ alpha: a -> b");
        assert!(report.is_drift());
        assert_eq!(report.text(), "~ alpha: a -> b");
    }

    #[test]
    fn an_unreadable_surface_is_never_in_sync() {
        let report = DriftReport::unreadable("well-known", "connection refused");
        assert!(report.is_drift());
        assert!(report.text().starts_with("unreadable: "));
    }

    #[test]
    fn every_refusal_carries_a_code() {
        let refused = Error::UnsafeField {
            field: "view",
            value: "a\"b".to_owned(),
        };
        assert_eq!(refused.code(), "unsafe-field");
        assert!(!refused.to_string().is_empty());
    }
}
