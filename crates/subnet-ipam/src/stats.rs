//! Utilisation of one subnet, derived from the tenancy's allocated set.

/// What a subnet looks like from the allocation set alone.
///
/// The record is the reference's statistics dictionary, field for field and value for value:
/// `total_addresses` counts every address in the block, `total_usable_hosts` is that count less the
/// two ends less the reserved infrastructure range, `allocated_hosts` counts the distinct allocated
/// addresses that fall inside the block (a reserved or end address that somebody reports as
/// allocated is counted, because the set says it is in use), `available_hosts` is the difference,
/// and `utilization_percentage` is `allocated_hosts / total_usable_hosts` rounded to two decimals.
///
/// A block whose usable capacity is zero reports 100 percent, which is the reference's answer and
/// the safe one: nothing more can be allocated from it.
#[derive(Debug, Clone, PartialEq)]
pub struct SubnetStats {
    /// The block these figures are about, in canonical `<network>/<prefix>` form.
    pub subnet_cidr: String,
    /// Every address in the block, including the network and broadcast addresses.
    pub total_addresses: u64,
    /// The number of leading addresses of the host walk that allocation never hands out.
    pub reserved_infrastructure_count: u32,
    /// Hosts that allocation may hand out: the walk's length less the reserved range.
    pub total_usable_hosts: u64,
    /// Distinct allocated addresses reported inside the block.
    pub allocated_hosts: u64,
    /// `total_usable_hosts - allocated_hosts`, floored at zero.
    pub available_hosts: u64,
    /// Allocated hosts as a percentage of usable hosts, rounded to two decimals.
    pub utilization_percentage: f64,
}

impl SubnetStats {
    /// Whether the block has nothing left to hand out.
    #[must_use]
    pub const fn is_exhausted(&self) -> bool {
        self.available_hosts == 0
    }
}

/// Round a non-negative percentage to two decimals, half to even.
///
/// The reference rounds with the language's own `round(value, 2)`, which is half to even on the
/// value as it stands. Rounding the value scaled by 100 reproduces that answer for every vector in
/// `tests/vectors/reference.psv`; the alternative Rust idiom, `(value * 100.0).round() / 100.0`,
/// rounds halves away from zero and would disagree on an exact half.
pub(crate) fn round_percentage(value: f64) -> f64 {
    let scaled = value * 100.0;
    let lower = scaled.floor();
    let remainder = scaled - lower;
    let rounded = if remainder > 0.5 {
        lower + 1.0
    } else if remainder < 0.5 || lower % 2.0 == 0.0 {
        // Below the half, or exactly on it with an even neighbour to round to.
        lower
    } else {
        lower + 1.0
    };
    rounded / 100.0
}
