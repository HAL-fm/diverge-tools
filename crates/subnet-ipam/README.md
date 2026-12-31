# subnet-ipam

Deterministic, collision-free IPv4 allocation for one tenancy. A tenancy gets one block; the nodes
in it need addresses that do not collide, do not land on the block's ends, leave a range free for
whatever the platform runs before any node exists, and are reproducible. The allocated set never
lives in this crate: it arrives on every call as a slice of `Ipv4Addr`.

## Inputs and outputs

- `SubnetIpam::new(cidr: &str, reserved_infrastructure_count: u32) -> Result<Self, IpamError>`.
  `subnet_cidr()`, `network_address()`, `broadcast_address()`, `prefix_len()`,
  `reserved_infrastructure_count()`, `total_usable_hosts()`, `contains(addr)`, `is_reserved(addr)`
  and `reserved_range() -> Option<(Ipv4Addr, Ipv4Addr)>` describe the pool.
- `allocate(&[Ipv4Addr]) -> Result<Ipv4Addr, IpamError>` returns the lowest free host address.
- `allocate_preferred(&[Ipv4Addr], Ipv4Addr) -> Result<Ipv4Addr, IpamError>` honours the request or
  refuses with the reason. It never falls back to the next free address.
- `stats(&[Ipv4Addr]) -> SubnetStats`: `total_addresses`, `total_usable_hosts`, `allocated_hosts`,
  `available_hosts`, `reserved_infrastructure_count`, `utilization_percentage`, and `is_exhausted()`.

The order of the allocated set never reaches a decision: every entry point sorts it into ascending
numeric order and drops repeats before it looks at anything, so allocation and statistics are
functions of the set of allocated addresses and of nothing else.

## Refusal codes

| code | what it means |
|---|---|
| `invalid_cidr` | the pool's CIDR text was not an IPv4 block this crate can read |
| `preferred_outside_subnet` | the preferred address is outside the tenancy's block |
| `preferred_network_or_broadcast` | the preferred address is the block's network or broadcast address |
| `preferred_reserved` | the preferred address falls inside the reserved infrastructure range |
| `preferred_already_allocated` | the preferred address is already in the allocated set |
| `subnet_exhausted` | the block has no free host left, carrying the figures at the moment of refusal |

Each preferred-address refusal is checked in that order, because the first reason is the one a
caller reads. `IpamError::stats()` returns the figures on an exhaustion, so capacity can be reported
without re-deriving it.

## Seams the caller supplies

None, and that is safe. The allocated set is an argument rather than a store, so there is no store
seam, no clock, no lock and no default pool: the caller's own record stays the only truth, and a
pool this crate chose would be one a caller could hand out by forgetting to configure anything.
Addresses arrive as `std::net::Ipv4Addr` and leave the same way; the crate has no dependency outside
the standard library.

## Example

```rust
use std::net::Ipv4Addr;

use subnet_ipam::{IpamError, SubnetIpam};

fn main() -> Result<(), IpamError> {
let ipam = SubnetIpam::new("10.200.0.0/24", 10)?;

// The first ten hosts are reserved, so the first allocation is the eleventh.
let first = ipam.allocate(&[])?;
assert_eq!(first, Ipv4Addr::new(10, 200, 0, 11));

// The allocated set is the caller's, and its order does not matter.
let taken = [Ipv4Addr::new(10, 200, 0, 12), first];
assert_eq!(ipam.allocate(&taken)?, Ipv4Addr::new(10, 200, 0, 13));

// A preferred address is honoured when it is free.
let wanted = Ipv4Addr::new(10, 200, 0, 55);
assert_eq!(ipam.allocate_preferred(&taken, wanted)?, wanted);

// One inside the reserved range is refused with a coded reason.
let refused = ipam.allocate_preferred(&taken, Ipv4Addr::new(10, 200, 0, 5));
assert_eq!(refused.err().map(|error| error.code()), Some("preferred_reserved"));

// The figures come from the set, not from a counter this crate keeps.
let stats = ipam.stats(&taken);
assert_eq!(stats.total_usable_hosts, 244);
assert_eq!(stats.allocated_hosts, 2);
assert_eq!(stats.available_hosts, 242);
Ok(())
}
```
