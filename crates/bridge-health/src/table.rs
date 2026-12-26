//! The declared fleet: an injected table of bridges, with no endpoint and no default of its own.
//!
//! A [`ProbeTable`] is the fleet statement. Each [`Declaration`] says which bridge is being watched,
//! where it is probed, what "slow" and "unusable" mean for it, and how old a measurement about it may
//! be. All of that is data the caller supplies; this crate holds no hostname, no port, no threshold
//! and no window of its own, so a table is a declaration about a deployment rather than a guess about
//! one.
//!
//! Order is the declaration order, and membership is a linear scan over that order. Nothing here is
//! keyed by a hash, so a report's entries come out in the order the caller declared them and two runs
//! over the same inputs print the same lines.

use std::fmt;

use crate::report::FleetReport;
use crate::{BridgeId, Instant, Measurement, Refusal, Thresholds, Window};

/// The longest probe endpoint this crate accepts.
pub const MAX_ENDPOINT_LEN: usize = 512;

/// Where a bridge is probed.
///
/// A `scheme://host` reference, validated once at the boundary: printable ASCII only, at most
/// [`MAX_ENDPOINT_LEN`] bytes, a scheme made of letters, digits, `+`, `-` or `.`, and something after
/// the `://` that does not begin with a separator. The crate does not resolve it, does not parse it
/// further and does not know what any particular scheme means; it is carried so that a report line
/// can name what was supposed to be probed, and so that a table that says `""` or `"payments-a"` is
/// refused where it is written rather than at three in the morning.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Endpoint(String);

impl Endpoint {
    /// Read an endpoint, refusing anything that is not one.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedEndpoint`] naming the problem: empty, longer than [`MAX_ENDPOINT_LEN`]
    /// bytes, a character that is not printable ASCII, no `://` separator, a scheme that is not a
    /// scheme, or no host after the separator.
    pub fn parse(text: &str) -> Result<Self, Refusal> {
        let problem = if text.is_empty() {
            Some("the endpoint is empty")
        } else if text.len() > MAX_ENDPOINT_LEN {
            Some("the endpoint is longer than 512 bytes")
        } else if !text.bytes().all(|byte| (0x21..=0x7e).contains(&byte)) {
            Some("the endpoint holds whitespace, a control character or a non-ASCII byte")
        } else {
            match text.split_once("://") {
                None => {
                    Some("the endpoint has no scheme, so it does not say how to reach the bridge")
                }
                Some((scheme, rest)) => {
                    if scheme.is_empty()
                        || !scheme.bytes().all(|byte| {
                            byte.is_ascii_lowercase()
                                || byte.is_ascii_digit()
                                || byte == b'+'
                                || byte == b'-'
                                || byte == b'.'
                        })
                    {
                        Some("the endpoint's scheme is not a scheme")
                    } else if rest.is_empty() || rest.starts_with('/') {
                        Some("the endpoint names no host after its scheme")
                    } else {
                        None
                    }
                }
            }
        };
        match problem {
            Some(problem) => Err(Refusal::MalformedEndpoint {
                found: text.to_owned(),
                problem,
            }),
            None => Ok(Self(text.to_owned())),
        }
    }

    /// The endpoint as it was declared.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Endpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// One bridge in the fleet statement: where it is probed, and what judges it.
///
/// Every part is required and there is no constructor that fills one in. A declaration without
/// thresholds would have to borrow someone else's, and a declaration without a window would have to
/// borrow a freshness claim; both are the kind of default that turns a report into a formality.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Declaration {
    bridge: BridgeId,
    endpoint: Endpoint,
    thresholds: Thresholds,
    max_age: Window,
}

impl Declaration {
    /// A declaration of one bridge.
    #[must_use]
    pub fn new(
        bridge: BridgeId,
        endpoint: Endpoint,
        thresholds: Thresholds,
        max_age: Window,
    ) -> Self {
        Self {
            bridge,
            endpoint,
            thresholds,
            max_age,
        }
    }

    /// The bridge this declaration is about.
    #[must_use]
    pub fn bridge(&self) -> &BridgeId {
        &self.bridge
    }

    /// Where the bridge is probed.
    #[must_use]
    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }

    /// The latency thresholds that judge a measurement of this bridge.
    #[must_use]
    pub fn thresholds(&self) -> Thresholds {
        self.thresholds
    }

    /// How old a measurement of this bridge may be and still be evidence.
    #[must_use]
    pub fn max_age(&self) -> Window {
        self.max_age
    }
}

impl fmt::Display for Declaration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} at {}: {}, fresh within {}",
            self.bridge, self.endpoint, self.thresholds, self.max_age
        )
    }
}

/// The declared fleet, in declaration order.
///
/// One declaration per bridge. A second declaration for a bridge is refused rather than replacing the
/// first: which thresholds apply would depend on insertion order, and a report whose rule depends on
/// the order of a configuration file is a report nobody can check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeTable {
    declarations: Vec<Declaration>,
}

impl ProbeTable {
    /// A table over the given declarations, refusing a bridge declared twice.
    ///
    /// # Errors
    ///
    /// [`Refusal::DuplicateDeclaration`] naming the bridge, at the position of the second
    /// declaration.
    pub fn new(declarations: Vec<Declaration>) -> Result<Self, Refusal> {
        let mut table = Self::empty();
        for declaration in declarations {
            table.declare(declaration)?;
        }
        Ok(table)
    }

    /// A table with no declarations.
    ///
    /// Legal while a deployment is being assembled; a report over it is never healthy, because a
    /// claim about every declared bridge is a claim about a fleet, and no declarations is not a
    /// fleet.
    #[must_use]
    pub fn empty() -> Self {
        Self {
            declarations: Vec::new(),
        }
    }

    /// Add a bridge to the table.
    ///
    /// # Errors
    ///
    /// [`Refusal::DuplicateDeclaration`] when the bridge is already declared. The table is left
    /// unchanged, so a caller that ignores the refusal still holds the first declaration rather than
    /// a half-applied second one.
    pub fn declare(&mut self, declaration: Declaration) -> Result<(), Refusal> {
        if self.is_declared(declaration.bridge()) {
            return Err(Refusal::DuplicateDeclaration {
                bridge: declaration.bridge().clone(),
            });
        }
        self.declarations.push(declaration);
        Ok(())
    }

    /// The declaration of a bridge, when it is declared.
    #[must_use]
    pub fn declaration(&self, bridge: &BridgeId) -> Option<&Declaration> {
        self.declarations
            .iter()
            .find(|declaration| declaration.bridge() == bridge)
    }

    /// Whether a bridge is declared.
    #[must_use]
    pub fn is_declared(&self, bridge: &BridgeId) -> bool {
        self.declaration(bridge).is_some()
    }

    /// How many bridges are declared.
    #[must_use]
    pub fn len(&self) -> usize {
        self.declarations.len()
    }

    /// Whether no bridge is declared.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.declarations.is_empty()
    }

    /// The declarations, in the order they were declared.
    pub fn iter(&self) -> std::slice::Iter<'_, Declaration> {
        self.declarations.iter()
    }

    /// Report on the fleet at the instant the caller supplies.
    ///
    /// One measurement per bridge is selected - the newest by `observed_at`, with two measurements at
    /// the same instant resolved to the worse level - then judged for freshness against that bridge's
    /// own window, then adjudicated by that bridge's own thresholds. A declared bridge with no
    /// measurement is reported unmeasured; a measurement for a bridge that is not declared is
    /// reported as unknown rather than dropped. See [`FleetReport`].
    #[must_use]
    pub fn report(&self, measurements: &[Measurement], now: Instant) -> FleetReport {
        FleetReport::build(self, measurements, now)
    }
}

impl fmt::Display for ProbeTable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "a declared fleet of {} bridges", self.declarations.len())
    }
}

impl<'a> IntoIterator for &'a ProbeTable {
    type Item = &'a Declaration;
    type IntoIter = std::slice::Iter<'a, Declaration>;

    fn into_iter(self) -> Self::IntoIter {
        self.declarations.iter()
    }
}
