//! The typed refusals: one variant and one stable code per way the crate can say no.

use std::fmt;

/// Why a key could not be derived, or why a transfer refused.
///
/// Every variant carries a stable [`code`](Self::code). A consumer routes on the code; the
/// [`Display`](fmt::Display) text is for a human reading a log line and is not a contract.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The requested quantity is zero or negative.
    TransferQuantity {
        /// What was asked for.
        quantity: i64,
    },
    /// The sender holds less of the key than the transfer asks for.
    InsufficientHolding {
        /// The holder that did not hold enough.
        holder: String,
        /// The key the transfer named.
        key: String,
        /// What the holder had. A row that does not exist is a zero.
        held: i64,
        /// What the transfer asked for.
        quantity: i64,
    },
    /// The sender and the receiver are the same holder.
    SameHolder {
        /// The holder named on both sides.
        holder: String,
    },
    /// A stored row holds a negative quantity.
    ///
    /// The ledger is corrupt, or the caller assembled it from something that was. The database
    /// twin refuses this with `quantity >= 0`, and so does the transfer: no arithmetic follows a
    /// corrupt row.
    NegativeHolding {
        /// The holder whose row is negative.
        holder: String,
        /// The key whose row is negative.
        key: String,
        /// The quantity stored, which is below zero.
        balance: i64,
    },
    /// Crediting the receiver would leave the signed range.
    QuantityOverflow {
        /// The holder whose row would overflow.
        holder: String,
        /// The key whose row would overflow.
        key: String,
        /// What the row holds now.
        held: i64,
        /// What the transfer would add.
        quantity: i64,
    },
    /// Summing every row would leave the signed range.
    TotalOverflow,
    /// The collection slug contains the delimiter the draw key joins its fields with.
    CollectionDelimiter {
        /// The offending collection slug.
        collection: String,
    },
    /// The seed hash contains the delimiter the draw key joins its fields with.
    SeedHashDelimiter {
        /// The offending seed hash.
        seed_hash: String,
    },
}

impl Error {
    /// A stable code for this refusal.
    ///
    /// A consumer routes on this string, and a log line carries it. It does not change between
    /// releases of a minor version.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::TransferQuantity { .. } => "transfer_quantity",
            Self::InsufficientHolding { .. } => "insufficient_holding",
            Self::SameHolder { .. } => "same_holder",
            Self::NegativeHolding { .. } => "negative_holding",
            Self::QuantityOverflow { .. } => "quantity_overflow",
            Self::TotalOverflow => "total_overflow",
            Self::CollectionDelimiter { .. } => "collection_delimiter",
            Self::SeedHashDelimiter { .. } => "seed_hash_delimiter",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TransferQuantity { quantity } => {
                write!(f, "a transfer quantity must be positive, not {quantity}")
            }
            Self::InsufficientHolding {
                holder,
                key,
                held,
                quantity,
            } => write!(
                f,
                "insufficient holding: {holder} holds {held} of {key} and {quantity} was asked for"
            ),
            Self::SameHolder { holder } => {
                write!(f, "{holder} cannot be both the sender and the receiver")
            }
            Self::NegativeHolding {
                holder,
                key,
                balance,
            } => write!(
                f,
                "a stored quantity is negative: {holder} holds {balance} of {key}"
            ),
            Self::QuantityOverflow {
                holder,
                key,
                held,
                quantity,
            } => write!(
                f,
                "crediting {quantity} to {holder} for {key} would overflow a balance of {held}"
            ),
            Self::TotalOverflow => f.write_str("the total across the ledger would overflow"),
            Self::CollectionDelimiter { collection } => write!(
                f,
                "a collection slug may not contain the draw key's delimiter: {collection}"
            ),
            Self::SeedHashDelimiter { seed_hash } => write!(
                f,
                "a seed hash may not contain the draw key's delimiter: {seed_hash}"
            ),
        }
    }
}

impl std::error::Error for Error {}
