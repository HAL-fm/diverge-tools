//! The two record shapes as a caller hands them over, with absence kept as absence.
//!
//! Reading records - files, YAML, a database, an API - stays with the caller. This crate takes the
//! values and never reads a path: [`IntranetRecord`] and [`HostRecord`] are built from what was
//! read, field by field, and every field a record may lack is an `Option` rather than a default.
//!
//! That is not a convenience. The reference read each record with `doc[key]` and raised `KeyError`
//! when a field was absent, so a record it could not read stopped the whole check rather than being
//! reported; and it read `addresses` as a mapping, so a list raised `AttributeError`. Both shapes
//! are representable here - a field that is absent, and an `addresses` that is present and is not a
//! mapping - because a shape that cannot be built cannot be reported (deviation 1).
//!
//! # The fields this crate reads
//!
//! An intranet record is an identifier, a kind, and (for `kind: lan`) the default root domain. A
//! host record is an identifier, the intranet it belongs to, and a map from plane name to the
//! allocation that plane holds. Everything else a placement record may carry - names, host classes,
//! provenance, notes - is the caller's and is not modelled here: a checker that only needs four
//! fields should not ask a caller to supply twenty.
//!
//! # Addresses
//!
//! [`Addresses::Planes`] is a map keyed by plane name, so two allocations for one plane cannot both
//! exist and the planes are walked in name order. A plane's [`Allocation`] carries the address as
//! text, exactly as the record wrote it: this crate compares addresses as strings and does not
//! parse, normalise or canonicalise them (deviation 6).

use std::collections::BTreeMap;

/// Which of the two collections a record came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Collection {
    /// The intranet collection: address spaces.
    Intranet,
    /// The host collection: placements.
    Host,
}

impl Collection {
    /// A stable name: `"intranet"` or `"host"`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Intranet => "intranet",
            Self::Host => "host",
        }
    }
}

impl std::fmt::Display for Collection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One intranet record, as the caller read it.
///
/// Built with [`IntranetRecord::default`] and the `with_` methods, so a field the record did not
/// carry stays absent:
///
/// ```
/// use placement_check::IntranetRecord;
///
/// let record = IntranetRecord::default()
///     .with_id("net:intranet:a")
///     .with_kind("lan")
///     .with_root("home.arpa.");
/// assert_eq!(record.id(), Some("net:intranet:a"));
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IntranetRecord {
    id: Option<String>,
    kind: Option<String>,
    default_root_domain: Option<String>,
}

impl IntranetRecord {
    /// Set the record's identifier.
    #[must_use]
    pub fn with_id(mut self, id: impl Into<String>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// Set the record's kind, exactly as written.
    ///
    /// The kind is compared as text: only the exact spelling `lan` is a lan intranet, so `LAN` is
    /// a kind this crate does not check the root of, as the reference did not (`kind: "LAN"` never
    /// equalled `"lan"`, measured).
    #[must_use]
    pub fn with_kind(mut self, kind: impl Into<String>) -> Self {
        self.kind = Some(kind.into());
        self
    }

    /// Set the record's declared default root domain.
    #[must_use]
    pub fn with_root(mut self, root: impl Into<String>) -> Self {
        self.default_root_domain = Some(root.into());
        self
    }

    /// The record's identifier, when it declares one.
    #[must_use]
    pub fn id(&self) -> Option<&str> {
        self.id.as_deref()
    }

    /// The record's kind, when it declares one.
    #[must_use]
    pub fn kind(&self) -> Option<&str> {
        self.kind.as_deref()
    }

    /// The root domain the record declares, when it declares one.
    #[must_use]
    pub fn root(&self) -> Option<&str> {
        self.default_root_domain.as_deref()
    }
}

/// What one plane of a host's addresses holds: the address, when the allocation declares one.
///
/// A placement record's allocation also says how the address is held - static, dynamic, a
/// reservation - and that is the record contract's business, not this checker's. Only the address
/// is read, because only the address is compared.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Allocation {
    address: Option<String>,
}

impl Allocation {
    /// An allocation holding this address, exactly as the record wrote it.
    #[must_use]
    pub fn new(address: impl Into<String>) -> Self {
        Self {
            address: Some(address.into()),
        }
    }

    /// An allocation that declares no address, which is a field the check reports.
    #[must_use]
    pub fn without_address() -> Self {
        Self { address: None }
    }

    /// The address, when the allocation declares one.
    #[must_use]
    pub fn address(&self) -> Option<&str> {
        self.address.as_deref()
    }
}

/// The `addresses` field of a host record, in the three shapes a caller can read it in.
///
/// The two shapes that are not a map are kept apart because they are different facts about the
/// record: a field that was not written at all, and a field that was written as something the
/// contract does not allow. The reference distinguished them too, by raising two different
/// exceptions.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Addresses {
    /// The record declares no `addresses` field.
    #[default]
    Absent,
    /// The field is present and is not a mapping from plane name to allocation.
    NotAMap,
    /// Plane name to allocation, in plane-name order.
    Planes(BTreeMap<String, Allocation>),
}

impl Addresses {
    /// The field is absent.
    #[must_use]
    pub fn absent() -> Self {
        Self::Absent
    }

    /// The field is present and is not a mapping.
    #[must_use]
    pub fn not_a_map() -> Self {
        Self::NotAMap
    }

    /// The field is a mapping from plane name to allocation.
    #[must_use]
    pub fn planes(planes: BTreeMap<String, Allocation>) -> Self {
        Self::Planes(planes)
    }

    /// The planes, when the field is a mapping.
    #[must_use]
    pub fn as_planes(&self) -> Option<&BTreeMap<String, Allocation>> {
        match self {
            Self::Planes(planes) => Some(planes),
            Self::Absent | Self::NotAMap => None,
        }
    }
}

/// One host record, as the caller read it.
///
/// ```
/// use placement_check::{Addresses, Allocation, HostRecord};
/// use std::collections::BTreeMap;
///
/// let planes = BTreeMap::from([(String::from("overlay"), Allocation::new("198.51.100.1"))]);
/// let record = HostRecord::default()
///     .with_id("net:host:h1")
///     .with_intranet("net:intranet:a")
///     .with_addresses(Addresses::planes(planes));
/// assert_eq!(record.intranet(), Some("net:intranet:a"));
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HostRecord {
    id: Option<String>,
    intranet: Option<String>,
    addresses: Addresses,
}

impl HostRecord {
    /// Set the record's identifier.
    #[must_use]
    pub fn with_id(mut self, id: impl Into<String>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// Set the intranet the record says the host belongs to.
    #[must_use]
    pub fn with_intranet(mut self, intranet: impl Into<String>) -> Self {
        self.intranet = Some(intranet.into());
        self
    }

    /// Set the record's addresses.
    #[must_use]
    pub fn with_addresses(mut self, addresses: Addresses) -> Self {
        self.addresses = addresses;
        self
    }

    /// The record's identifier, when it declares one.
    #[must_use]
    pub fn id(&self) -> Option<&str> {
        self.id.as_deref()
    }

    /// The intranet the record names, when it names one.
    #[must_use]
    pub fn intranet(&self) -> Option<&str> {
        self.intranet.as_deref()
    }

    /// The record's addresses, in whichever of the three shapes it read them in.
    #[must_use]
    pub fn addresses(&self) -> &Addresses {
        &self.addresses
    }
}
