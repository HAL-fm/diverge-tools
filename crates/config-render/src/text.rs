//! Field validation: what the renderers refuse to interpolate, and how a name is checked.
//!
//! Every rendered line is assembled from record fields with a quoting rule, so a record field that
//! carries a quote, a line break or a `#` can end one directive and begin another. The reference
//! wrote every field verbatim; a host name of `x" 300 IN A 192.0.2.9\n  access-control: 0.0.0.0/0
//! allow` and the rest would be a second directive in the rendered file.
//!
//! The crate therefore validates each field at the point it is read, in three grades:
//!
//! - [`safe_line`]: no carriage return and no line feed. For text that is emitted as a whole line,
//!   such as a header comment.
//! - [`safe_token`]: additionally no whitespace, no `"` and no `#`. For text that is emitted inside
//!   one quoted or positional slot, such as a view name, an interface, a zone or a host id.
//! - [`dns_name`]: a token that is also a syntactically valid DNS name, for anything a resolver
//!   will parse as an owner name.
//!
//! A TXT value is assembled from key/value pairs, so a field that carries `;` or `=` would add a
//! field rather than extend a value: [`safe_txt_field`] refuses those too.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use crate::error::Error;

/// Refuse a carriage return or a line feed, which would end the emitted line.
///
/// # Errors
///
/// [`Error::UnsafeField`].
pub fn safe_line(value: &str, field: &'static str) -> Result<(), Error> {
    if value.contains(['\r', '\n']) {
        return Err(Error::UnsafeField {
            field,
            value: value.to_owned(),
        });
    }
    Ok(())
}

/// Refuse a value that is emitted inside double quotes.
///
/// A line-ending would end the directive, and a `"` would end the quoted string early, so the rest
/// of the value would land outside the quotes as configuration of its own.
///
/// # Errors
///
/// [`Error::UnsafeField`].
pub fn safe_quoted(value: &str, field: &'static str) -> Result<(), Error> {
    safe_line(value, field)?;
    if value.contains('"') {
        return Err(Error::UnsafeField {
            field,
            value: value.to_owned(),
        });
    }
    Ok(())
}

/// Refuse a value that would leave the one slot it is interpolated into.
///
/// Empty is [`Error::EmptyField`]; a quote, whitespace, a `#`, or any control character is
/// [`Error::UnsafeField`].
///
/// # Errors
///
/// [`Error::EmptyField`] or [`Error::UnsafeField`].
pub fn safe_token(value: &str, field: &'static str) -> Result<(), Error> {
    if value.is_empty() {
        return Err(Error::EmptyField { field });
    }
    if value
        .chars()
        .any(|c| c.is_whitespace() || c == '"' || c == '#' || c.is_control())
    {
        return Err(Error::UnsafeField {
            field,
            value: value.to_owned(),
        });
    }
    Ok(())
}

/// Refuse a value that would add a field or a separator to a TXT record.
///
/// # Errors
///
/// [`Error::EmptyField`] or [`Error::UnsafeField`].
pub fn safe_txt_field(value: &str, field: &'static str) -> Result<(), Error> {
    safe_token(value, field)?;
    if value.contains([';', '=', '\\']) {
        return Err(Error::UnsafeField {
            field,
            value: value.to_owned(),
        });
    }
    Ok(())
}

/// Refuse anything that is not a DNS name.
///
/// A name is one or more labels separated by dots, with an optional trailing dot. A label is one
/// to 63 bytes of `[A-Za-z0-9_-]` that neither begins nor ends with `-`; the name without its
/// trailing dot is at most 253 bytes. Underscore is allowed because a service label carries it.
///
/// # Errors
///
/// [`Error::EmptyField`], [`Error::UnsafeField`] for a character no name may carry, or
/// [`Error::InvalidName`] for a shape no resolver would accept.
pub fn dns_name(value: &str, field: &'static str) -> Result<(), Error> {
    safe_token(value, field)?;
    let name = value.strip_suffix('.').unwrap_or(value);
    if name.is_empty() {
        return Err(Error::EmptyField { field });
    }
    if name.len() > 253 {
        return Err(invalid_name(field, value));
    }
    for label in name.split('.') {
        if label.is_empty() || label.len() > 63 {
            return Err(invalid_name(field, value));
        }
        let mut chars = label.chars();
        let first = chars.next().unwrap_or('-');
        let last = label.chars().next_back().unwrap_or('-');
        if first == '-' || last == '-' {
            return Err(invalid_name(field, value));
        }
        if !label
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err(invalid_name(field, value));
        }
    }
    Ok(())
}

/// Refuse anything that is not a single DNS label.
///
/// An identity name becomes one label of a rendered owner name, so a name carrying a dot could not
/// be recovered from the owner: `<a>.<b>.<suffix>.<zone>` reads back as `<a>` alone.
///
/// # Errors
///
/// [`Error::InvalidIdentityName`] or [`Error::UnsafeField`].
pub fn identity_label(value: &str, field: &'static str) -> Result<(), Error> {
    dns_name(value, field).map_err(|error| match error {
        Error::UnsafeField { .. } | Error::EmptyField { .. } => error,
        _ => Error::InvalidIdentityName {
            name: value.to_owned(),
        },
    })?;
    if value.contains('.') {
        return Err(Error::InvalidIdentityName {
            name: value.to_owned(),
        });
    }
    Ok(())
}

/// Parse an IP address, refusing a zone scope suffix.
///
/// # Errors
///
/// [`Error::ScopedAddress`] when the value carries `%`, [`Error::InvalidAddress`] when it does not
/// parse. A leading zero in an IPv4 octet is invalid here, as it is in every resolver.
pub fn parse_address(value: &str, field: &'static str) -> Result<IpAddr, Error> {
    if value.contains('%') {
        return Err(Error::ScopedAddress {
            field,
            value: value.to_owned(),
        });
    }
    value.parse::<IpAddr>().map_err(|_| Error::InvalidAddress {
        field,
        value: value.to_owned(),
    })
}

/// Parse a network block written as `<address>/<prefix>`.
///
/// Returns the canonical text: the address in its standard form, the prefix as a decimal.
///
/// # Errors
///
/// [`Error::InvalidNetwork`] for anything else.
pub fn parse_network(value: &str, field: &'static str) -> Result<String, Error> {
    let Some((address, prefix)) = value.split_once('/') else {
        return Err(Error::InvalidNetwork {
            field,
            value: value.to_owned(),
        });
    };
    let address = parse_address(address, field)?;
    if prefix.is_empty() || prefix.len() > 3 || !prefix.chars().all(|c| c.is_ascii_digit()) {
        return Err(Error::InvalidNetwork {
            field,
            value: value.to_owned(),
        });
    }
    let bits: u8 = prefix.parse().map_err(|_| Error::InvalidNetwork {
        field,
        value: value.to_owned(),
    })?;
    let maximum = match address {
        IpAddr::V4(_) => 32,
        IpAddr::V6(_) => 128,
    };
    if bits > maximum {
        return Err(Error::InvalidNetwork {
            field,
            value: value.to_owned(),
        });
    }
    Ok(format!("{address}/{bits}"))
}

/// Whether `name` is `zone` or sits under it, comparing labels rather than string endings.
///
/// `fm.` is not a suffix of `a.hal` even though the text ends with it, and `example.` is a suffix
/// of `a.example.`. Trailing dots are ignored on both sides.
#[must_use]
pub fn under_zone(name: &str, zone: &str) -> bool {
    let name = name.strip_suffix('.').unwrap_or(name);
    let zone = zone.strip_suffix('.').unwrap_or(zone);
    if name == zone {
        return true;
    }
    name.strip_suffix(zone)
        .is_some_and(|prefix| prefix.ends_with('.'))
}

/// The address in the form a record carries it: the standard text of its family.
#[must_use]
pub fn address_text(address: IpAddr) -> String {
    match address {
        IpAddr::V4(v4) => v4.to_string(),
        IpAddr::V6(v6) => v6.to_string(),
    }
}

/// The record type an address belongs to: `A` for IPv4, `AAAA` for IPv6.
#[must_use]
pub const fn record_type(address: IpAddr) -> &'static str {
    match address {
        IpAddr::V4(_) => "A",
        IpAddr::V6(_) => "AAAA",
    }
}

/// A total order over addresses of both families: IPv4 first, then IPv6, each numerically.
///
/// The reference sorted on the integer value of the address, which interleaves the two families in
/// a way that depends on the width of the family rather than on the address. Ordering by family and
/// then by value keeps an IPv4 record above an IPv6 record in every render, which is a fixed rule a
/// reader can check.
#[must_use]
pub fn address_order(left: IpAddr, right: IpAddr) -> std::cmp::Ordering {
    match (left, right) {
        (IpAddr::V4(a), IpAddr::V4(b)) => a.to_bits().cmp(&b.to_bits()),
        (IpAddr::V6(a), IpAddr::V6(b)) => a.to_bits().cmp(&b.to_bits()),
        (IpAddr::V4(_), IpAddr::V6(_)) => std::cmp::Ordering::Less,
        (IpAddr::V6(_), IpAddr::V4(_)) => std::cmp::Ordering::Greater,
    }
}

/// The two address families, so a test can name them.
pub const ADDRESS_FAMILIES: (Ipv4Addr, Ipv6Addr) = (Ipv4Addr::UNSPECIFIED, Ipv6Addr::UNSPECIFIED);

fn invalid_name(field: &'static str, value: &str) -> Error {
    Error::InvalidName {
        field,
        value: value.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::{dns_name, identity_label, parse_address, parse_network, under_zone};

    #[test]
    fn a_name_with_a_quote_space_or_newline_is_refused() {
        for value in ["a\"b", "a b", "a\nb", "a#b", "a\rb", "a\tb"] {
            let refused = dns_name(value, "fqdn").expect_err("an unsafe name");
            assert!(
                matches!(refused.code(), "unsafe-field" | "invalid-name"),
                "{value:?} -> {}",
                refused.code()
            );
        }
    }

    #[test]
    fn a_label_boundary_is_compared_not_a_string_ending() {
        assert!(under_zone("a.example.test.", "example.test."));
        assert!(under_zone("example.test.", "example.test"));
        assert!(!under_zone("a.hal", "al."));
        assert!(!under_zone("a.hal", "l"));
    }

    #[test]
    fn a_scoped_address_is_refused_with_its_own_code() {
        assert_eq!(
            parse_address("fe80::1%eth0", "address")
                .expect_err("a scoped address")
                .code(),
            "scoped-address"
        );
        assert_eq!(
            parse_address("2001:db8::1", "address")
                .expect("an IPv6 address")
                .to_string(),
            "2001:db8::1"
        );
    }

    #[test]
    fn a_network_prefix_is_bounded_by_its_family() {
        assert!(parse_network("198.51.100.0/24", "network").is_ok());
        assert!(parse_network("2001:db8::/32", "network").is_ok());
        assert!(parse_network("198.51.100.0/33", "network").is_err());
        assert!(parse_network("198.51.100.0", "network").is_err());
        assert!(parse_network("198.51.100.0/-1", "network").is_err());
    }

    #[test]
    fn an_identity_name_may_not_carry_a_dot() {
        assert_eq!(
            identity_label("a.b", "name")
                .expect_err("a dotted name")
                .code(),
            "invalid-identity-name"
        );
        assert!(identity_label("alpha", "name").is_ok());
    }
}
