//! The port against the reference's own answers.
//!
//! `tests/vectors/reference.psv` was produced by **running** the reference implementation over the
//! table below, never written by hand, and every record is replayed here against the port. An
//! allocation record carries the reference's answer or its refusal; a refusal also carries the
//! reference's own exception class, so a divergence shows up as a failing line rather than as a
//! claim in a comment.
//!
//! The grammar is in the file's header. Counts are asserted so a truncated or over-eagerly edited
//! vector file fails instead of silently checking less.

use std::net::Ipv4Addr;

use subnet_ipam::SubnetIpam;

const VECTORS: &str = include_str!("vectors/reference.psv");

/// The vector records, comments and blank lines removed.
fn records() -> impl Iterator<Item = &'static str> {
    VECTORS
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.trim_start().is_empty() && !line.trim_start().starts_with('#'))
}

/// A comma separated address list, where an empty field means no addresses at all.
fn addresses(text: &str) -> Vec<Ipv4Addr> {
    text.split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(|part| part.parse().expect("a dotted quad in the vectors"))
        .collect()
}

/// The number of records of one kind.
fn count(kind: &str) -> usize {
    records()
        .filter(|line| line.split_once('|').is_some_and(|(head, _)| head == kind))
        .count()
}

/// The reference's canonical text of the address, which is also the port's `Display`.
fn text(address: Ipv4Addr) -> String {
    address.to_string()
}

#[test]
fn construction_vectors_agree_with_the_reference() {
    let mut checked = 0;
    for line in records() {
        let Some(rest) = line.strip_prefix("ctor|") else {
            continue;
        };
        let fields: Vec<&str> = rest.splitn(4, '|').collect();
        let name = fields[0];
        let reserved: u32 = fields[2].parse().expect("a reserved count");
        let outcome = SubnetIpam::new(fields[1], reserved);
        let verdict = fields[3];

        if let Some(ok) = verdict.strip_prefix("ok|") {
            let mut parts = ok.rsplitn(2, '|');
            let usable: u64 = parts
                .next()
                .expect("a usable count")
                .parse()
                .expect("a number");
            let canonical = parts.next().expect("a canonical block");
            let ipam =
                outcome.unwrap_or_else(|error| panic!("{name}: the port refused it ({error})"));
            assert_eq!(ipam.subnet_cidr(), canonical, "{name}");
            assert_eq!(ipam.total_usable_hosts(), usable, "{name}");
        } else {
            let mut parts = verdict.splitn(4, '|');
            assert_eq!(parts.next(), Some("err"), "{name}");
            let class = parts.next().expect("the reference class");
            let code = parts.next().expect("the port code");
            let message = parts.next().expect("the reference message");
            let error = outcome.expect_err("the port accepted a block the reference refused");
            assert_eq!(class, "IPAllocationConflictError", "{name}");
            assert_eq!(error.code(), code, "{name}");
            assert!(
                message.contains("Invalid subnet CIDR"),
                "{name}: the reference refused it as a bad block"
            );
        }
        checked += 1;
    }
    assert_eq!(checked, count("ctor"), "every construction record replayed");
    assert_eq!(checked, 14, "the vector file's construction records");
}

#[test]
fn allocation_vectors_agree_with_the_reference() {
    let mut checked = 0;
    for line in records() {
        let Some(rest) = line.strip_prefix("alloc|") else {
            continue;
        };
        let fields: Vec<&str> = rest.splitn(6, '|').collect();
        let name = fields[0];
        let ipam = SubnetIpam::new(fields[1], fields[2].parse().expect("a reserved count"))
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        let allocated = addresses(fields[3]);
        // The reference reads a preferred address as text and trims it; the port takes a typed
        // address, so the trim happens at the caller's parse and cannot reach this crate.
        let preferred = match fields[4].trim() {
            "-" => None,
            wanted => Some(wanted.parse::<Ipv4Addr>().expect("a preferred address")),
        };
        let outcome = match preferred {
            Some(wanted) => ipam.allocate_preferred(&allocated, wanted),
            None => ipam.allocate(&allocated),
        };

        let verdict = fields[5];
        if let Some(ip) = verdict.strip_prefix("ip|") {
            let want: Ipv4Addr = ip.parse().expect("an address");
            let got = outcome.unwrap_or_else(|error| panic!("{name}: refused ({error})"));
            assert_eq!(got, want, "{name}");
        } else {
            let mut parts = verdict.splitn(4, '|');
            assert_eq!(parts.next(), Some("err"), "{name}");
            let class = parts.next().expect("the reference class");
            let code = parts.next().expect("the port code");
            let message = parts.next().expect("the reference message");
            let error = outcome.expect_err("the port allocated where the reference refused");
            assert_eq!(error.code(), code, "{name}");
            if class == "SubnetExhaustionError" {
                // The reference's exhaustion detail is the statistics dictionary; the port's
                // refusal carries the same figures.
                let stats = error.stats().expect("statistics on an exhaustion");
                assert_eq!(stats.available_hosts, 0, "{name}");
                assert_eq!(stats.utilization_percentage, 100.0, "{name}");
            } else {
                assert_eq!(class, "IPAllocationConflictError", "{name}");
                // Every conflict the reference names is about the address in the request.
                if let Some(wanted) = preferred {
                    assert!(
                        error.to_string().contains(&text(wanted)),
                        "{name}: {error} names the address it refused"
                    );
                }
            }
            assert!(!message.trim().is_empty(), "{name}: a reason came with it");
        }
        checked += 1;
    }
    assert_eq!(checked, count("alloc"), "every allocation record replayed");
    assert_eq!(checked, 26, "the vector file's allocation records");
}

#[test]
fn statistics_vectors_agree_with_the_reference() {
    let mut checked = 0;
    for line in records() {
        let Some(rest) = line.strip_prefix("stats|") else {
            continue;
        };
        let fields: Vec<&str> = rest.splitn(10, '|').collect();
        let name = fields[0];
        let ipam = SubnetIpam::new(fields[1], fields[2].parse().expect("a reserved count"))
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        let allocated = addresses(fields[3]);
        let stats = ipam.stats(&allocated);

        let number: u64 = fields[4].parse().expect("a total");
        assert_eq!(stats.total_addresses, number, "{name}: total addresses");
        let number: u64 = fields[5].parse().expect("a usable count");
        assert_eq!(stats.total_usable_hosts, number, "{name}: usable hosts");
        let number: u64 = fields[6].parse().expect("an allocated count");
        assert_eq!(stats.allocated_hosts, number, "{name}: allocated hosts");
        let number: u64 = fields[7].parse().expect("an available count");
        assert_eq!(stats.available_hosts, number, "{name}: available hosts");
        let number: f64 = fields[8].parse().expect("a percentage");
        assert_eq!(
            stats.utilization_percentage, number,
            "{name}: utilisation percentage"
        );
        assert_eq!(stats.subnet_cidr, fields[9], "{name}: canonical block");
        checked += 1;
    }
    assert_eq!(checked, count("stats"), "every statistics record replayed");
    assert_eq!(checked, 12, "the vector file's statistics records");
}

#[test]
fn sequence_vectors_agree_with_the_reference() {
    let mut checked = 0;
    for line in records() {
        let Some(rest) = line.strip_prefix("sequence|") else {
            continue;
        };
        let fields: Vec<&str> = rest.splitn(7, '|').collect();
        let name = fields[0];
        let ipam = SubnetIpam::new(fields[1], fields[2].parse().expect("a reserved count"))
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        let steps: usize = fields[4].parse().expect("a step count");
        let want = addresses(fields[5]);

        let mut allocated = addresses(fields[3]);
        let mut got = Vec::new();
        for _ in 0..steps {
            match ipam.allocate(&allocated) {
                Ok(address) => {
                    allocated.push(address);
                    got.push(address);
                }
                Err(error) => {
                    // The trailing error field is where the reference says the pool ran out.
                    assert!(
                        fields[6].starts_with("err|"),
                        "{name}: exhausted at step {} ({error}) where the reference did not",
                        got.len()
                    );
                    assert_eq!(error.code(), "subnet_exhausted", "{name}");
                }
            }
        }

        assert_eq!(got, want, "{name}: the sequence the reference produced");
        if fields[6].starts_with("err|") {
            assert_eq!(
                got.len(),
                want.len(),
                "{name}: the sequence stops at the refusal"
            );
            assert!(
                ipam.allocate(&allocated).is_err(),
                "{name}: the pool stays exhausted"
            );
        }
        checked += 1;
    }
    assert_eq!(checked, count("sequence"), "every sequence record replayed");
    assert_eq!(checked, 3, "the vector file's sequence records");
}
