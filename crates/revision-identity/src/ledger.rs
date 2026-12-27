//! The holdings ledger, and the transfer that moves a quantity between two holders.

use std::collections::BTreeMap;

use crate::Error;

/// Holdings as the database twin models them: one balance per holder and key, and no row for a
/// holder that holds nothing of a key.
///
/// A balance is signed rather than unsigned so that a corrupt row can be built and then refused;
/// the transfer checks every row before it writes any, so a negative row never reaches arithmetic.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Holdings {
    /// Outer key: the holder. Inner key: the content-derived key. A `BTreeMap` at each level is
    /// what makes iteration ordered by holder and then by key rather than by hash or arrival.
    rows: BTreeMap<String, BTreeMap<String, i64>>,
}

impl Holdings {
    /// An empty ledger.
    #[must_use]
    pub fn new() -> Self {
        Self {
            rows: BTreeMap::new(),
        }
    }

    /// The same ledger with one balance set.
    ///
    /// A negative balance is accepted here and refused by [`transfer`]. The corrupt input has to
    /// be expressible for the refusal to be testable, and a type that could not hold it would hide
    /// the case instead of answering it.
    #[must_use]
    pub fn with(mut self, holder: impl Into<String>, key: impl Into<String>, balance: i64) -> Self {
        let holder = holder.into();
        let key = key.into();
        self.set(&holder, &key, balance);
        self
    }

    /// What a holder holds of a key. A row that does not exist is a zero.
    #[must_use]
    pub fn held(&self, holder: &str, key: &str) -> i64 {
        self.rows
            .get(holder)
            .and_then(|keys| keys.get(key))
            .copied()
            .unwrap_or(0)
    }

    /// Every row, ordered by holder and then by key.
    pub fn rows(&self) -> impl Iterator<Item = (&str, &str, i64)> + '_ {
        self.rows.iter().flat_map(|(holder, keys)| {
            keys.iter()
                .map(move |(key, balance)| (holder.as_str(), key.as_str(), *balance))
        })
    }

    /// How many rows the ledger has.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rows.values().map(BTreeMap::len).sum()
    }

    /// Whether the ledger has no rows at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The sum of every balance, checked.
    ///
    /// # Errors
    ///
    /// [`Error::TotalOverflow`] when the sum would leave the signed range.
    pub fn total(&self) -> Result<i64, Error> {
        let mut total = 0i64;
        for (_, _, balance) in self.rows() {
            total = total.checked_add(balance).ok_or(Error::TotalOverflow)?;
        }
        Ok(total)
    }

    fn set(&mut self, holder: &str, key: &str, balance: i64) {
        self.rows
            .entry(holder.to_owned())
            .or_default()
            .insert(key.to_owned(), balance);
    }
}

/// One side of a transfer: what the holder had, what it has now, and what moved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Balance {
    holder: String,
    key: String,
    before: i64,
    after: i64,
    delta: i64,
}

impl Balance {
    fn new(holder: &str, key: &str, before: i64, after: i64, delta: i64) -> Self {
        Self {
            holder: holder.to_owned(),
            key: key.to_owned(),
            before,
            after,
            delta,
        }
    }

    /// The holder.
    #[must_use]
    pub fn holder(&self) -> &str {
        &self.holder
    }

    /// The key this balance is of.
    #[must_use]
    pub fn key(&self) -> &str {
        &self.key
    }

    /// What the holder held before the transfer.
    #[must_use]
    pub fn before(&self) -> i64 {
        self.before
    }

    /// What the holder holds after the transfer.
    #[must_use]
    pub fn after(&self) -> i64 {
        self.after
    }

    /// What the transfer did to this side: negative for the sender, positive for the receiver.
    ///
    /// Computed with checked arithmetic when the transfer happened, so this accessor cannot
    /// overflow.
    #[must_use]
    pub fn delta(&self) -> i64 {
        self.delta
    }
}

/// A transfer that happened: the holdings that result, and both sides of it.
///
/// Both sides are returned because a transfer has two: a quantity that leaves one holder arrives
/// at another. The ledger alone would show the result, but not which row moved, and a caller that
/// reconciles two stores needs both.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Applied {
    holdings: Holdings,
    sender: Balance,
    receiver: Balance,
    quantity: i64,
}

impl Applied {
    /// The holdings after the transfer. The input holdings are not part of this value and were
    /// never touched.
    #[must_use]
    pub fn holdings(&self) -> &Holdings {
        &self.holdings
    }

    /// The side that was debited.
    #[must_use]
    pub fn sender(&self) -> &Balance {
        &self.sender
    }

    /// The side that was credited.
    #[must_use]
    pub fn receiver(&self) -> &Balance {
        &self.receiver
    }

    /// The quantity that moved. Positive by construction.
    #[must_use]
    pub fn quantity(&self) -> i64 {
        self.quantity
    }
}

/// Move `quantity` of `key` from one holder to another.
///
/// The result is a new ledger with the sender's row debited and the receiver's row credited, plus
/// both sides as balances. The input is read and never written, and neither row is dropped: a
/// holder that spends its last unit keeps a row at zero, which is what the database twin's unique
/// row does.
///
/// A holder with no row for the key holds zero, so a transfer from a holder that never held it is
/// an insufficient holding rather than an absent sender. A transfer from a holder to itself is
/// refused ([`Error::SameHolder`]) rather than accepted: the two sides would cancel, so the call
/// would report a move that never happened, and in a ledger that is almost always a caller bug
/// with a swapped argument.
///
/// # Errors
///
/// Refusals are checked in this order, so a ledger that fails several answers the same one however
/// it was assembled:
///
/// 1. [`Error::TransferQuantity`]: the quantity is zero or negative.
/// 2. [`Error::SameHolder`]: the sender and the receiver are the same holder.
/// 3. [`Error::NegativeHolding`]: some row holds a negative quantity, named in ledger order.
/// 4. [`Error::InsufficientHolding`]: the sender holds less than the quantity.
/// 5. [`Error::QuantityOverflow`]: the credit would leave the signed range.
pub fn transfer(
    holdings: &Holdings,
    from: &str,
    to: &str,
    key: &str,
    quantity: i64,
) -> Result<Applied, Error> {
    if quantity <= 0 {
        return Err(Error::TransferQuantity { quantity });
    }
    if from == to {
        return Err(Error::SameHolder {
            holder: from.to_owned(),
        });
    }
    for (holder, row_key, balance) in holdings.rows() {
        if balance < 0 {
            return Err(Error::NegativeHolding {
                holder: holder.to_owned(),
                key: row_key.to_owned(),
                balance,
            });
        }
    }
    let held = holdings.held(from, key);
    if held < quantity {
        return Err(Error::InsufficientHolding {
            holder: from.to_owned(),
            key: key.to_owned(),
            held,
            quantity,
        });
    }
    let received = holdings.held(to, key);
    let credited = received
        .checked_add(quantity)
        .ok_or_else(|| Error::QuantityOverflow {
            holder: to.to_owned(),
            key: key.to_owned(),
            held: received,
            quantity,
        })?;
    let debited = held
        .checked_sub(quantity)
        .ok_or_else(|| Error::QuantityOverflow {
            holder: from.to_owned(),
            key: key.to_owned(),
            held,
            quantity,
        })?;
    let sender_delta = debited
        .checked_sub(held)
        .ok_or_else(|| Error::QuantityOverflow {
            holder: from.to_owned(),
            key: key.to_owned(),
            held,
            quantity,
        })?;
    let receiver_delta = credited
        .checked_sub(received)
        .ok_or_else(|| Error::QuantityOverflow {
            holder: to.to_owned(),
            key: key.to_owned(),
            held: received,
            quantity,
        })?;

    let mut rows = holdings.rows.clone();
    rows.entry(from.to_owned())
        .or_default()
        .insert(key.to_owned(), debited);
    rows.entry(to.to_owned())
        .or_default()
        .insert(key.to_owned(), credited);

    Ok(Applied {
        holdings: Holdings { rows },
        sender: Balance::new(from, key, held, debited, sender_delta),
        receiver: Balance::new(to, key, received, credited, receiver_delta),
        quantity,
    })
}
