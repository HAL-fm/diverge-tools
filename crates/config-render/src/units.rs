//! Bounded numbers that reach the output: a TTL and a port.
//!
//! Both are newtypes rather than bare integers so that the arithmetic a renderer performs on them
//! is checked once, here, instead of at every interpolation site. [`Ttl::parse`] and
//! [`Port::parse`] take the signed integer a caller's parser produced and refuse a negative or
//! out-of-range value with a coded error; [`Ttl::of`] and [`Port::of`] exist for constants a
//! programmer writes inline, where the compiler already carried the range.

use std::fmt;

use crate::error::Error;

/// A DNS time to live, in seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Ttl(u32);

impl Ttl {
    /// Build a TTL from a value the compiler already checked.
    #[must_use]
    pub const fn of(seconds: u32) -> Self {
        Self(seconds)
    }

    /// Build a TTL from a signed value read out of a record, refusing a negative one.
    ///
    /// # Errors
    ///
    /// [`Error::NegativeNumber`] when `seconds` is below zero, [`Error::OutOfRange`] when it does
    /// not fit a `u32`.
    pub fn parse(seconds: i64) -> Result<Self, Error> {
        if seconds < 0 {
            return Err(Error::NegativeNumber {
                field: "ttl",
                value: seconds,
            });
        }
        u32::try_from(seconds)
            .map(Self)
            .map_err(|_| Error::OutOfRange {
                field: "ttl",
                value: seconds,
            })
    }

    /// The TTL in seconds.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }
}

impl fmt::Display for Ttl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

/// A TCP or UDP port, which is never zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Port(u16);

impl Port {
    /// Build a port from a value the compiler already checked.
    ///
    /// The value is not range-checked: `Port::of(0)` is possible and is the caller's choice. Use
    /// [`Port::parse`] for anything that came out of a record.
    #[must_use]
    pub const fn of(port: u16) -> Self {
        Self(port)
    }

    /// Build a port from a signed value read out of a record.
    ///
    /// # Errors
    ///
    /// [`Error::NegativeNumber`] when `port` is below zero, [`Error::OutOfRange`] when it is zero
    /// or does not fit a `u16`.
    pub fn parse(port: i64) -> Result<Self, Error> {
        if port < 0 {
            return Err(Error::NegativeNumber {
                field: "port",
                value: port,
            });
        }
        match u16::try_from(port) {
            Ok(value) if value > 0 => Ok(Self(value)),
            _ => Err(Error::OutOfRange {
                field: "port",
                value: port,
            }),
        }
    }

    /// The port number.
    #[must_use]
    pub const fn get(self) -> u16 {
        self.0
    }
}

impl fmt::Display for Port {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

#[cfg(test)]
mod tests {
    use super::{Port, Ttl};

    #[test]
    fn a_negative_ttl_is_refused_with_a_code() {
        let refused = Ttl::parse(-1).expect_err("a negative TTL");
        assert_eq!(refused.code(), "negative-number");
    }

    #[test]
    fn a_negative_or_zero_port_is_refused() {
        assert_eq!(
            Port::parse(-443).expect_err("a negative port").code(),
            "negative-number"
        );
        assert_eq!(
            Port::parse(0).expect_err("a zero port").code(),
            "out-of-range"
        );
        assert_eq!(Port::parse(443).expect("a port").get(), 443);
    }
}
