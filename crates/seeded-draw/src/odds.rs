//! The declared shape of a draw: what a slot list says it will pick.

use crate::Refusal;

/// One declared slot: how many picks of one tier a draw makes.
///
/// `count` is an integer by type, so there is no coercion from a string, a float or a boolean to
/// recover: `"3"`, `3.9` and `true` are not counts a caller can express here, and a negative one is
/// refused at generation rather than skipped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slot {
    /// The tier this slot picks from. Must be in the draw's vocabulary.
    pub tier: String,
    /// How many picks this slot makes.
    pub count: i64,
    /// Whether this slot may pick an item the draw already picked.
    pub allow_duplicates: bool,
}

impl Slot {
    /// A slot that may not pick an item twice.
    #[must_use]
    pub fn new(tier: impl Into<String>, count: i64) -> Self {
        Self {
            tier: tier.into(),
            count,
            allow_duplicates: false,
        }
    }

    /// A slot that may pick the same item more than once.
    #[must_use]
    pub fn allowing_duplicates(tier: impl Into<String>, count: i64) -> Self {
        Self {
            tier: tier.into(),
            count,
            allow_duplicates: true,
        }
    }

    /// The count as an unsigned value, refusing a negative one.
    pub(crate) fn checked_count(&self) -> Result<u64, Refusal> {
        if self.count < 0 {
            return Err(Refusal::OddsInvalid {
                detail: format!("slot {:?} has a negative count {}", self.tier, self.count),
            });
        }
        u64::try_from(self.count).map_err(|_| Refusal::OddsInvalid {
            detail: format!("slot {:?} count does not fit in u64", self.tier),
        })
    }
}

/// The declared shape of a draw: an optional declared size and the slots it is made of.
///
/// `draw_size` is what the declaration claims the draw will be. `None` means the caller declared no
/// size and the slot counts are the declaration, which is the reference's rule; `Some(n)` must agree
/// with the sum of the counts. A declared size of zero, a negative one, or a total of zero is
/// refused: a draw that picks nothing is not a draw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Odds {
    /// The declared draw size, if the caller declared one.
    pub draw_size: Option<i64>,
    /// The slots the draw is made of, in the order they are drawn.
    pub slots: Vec<Slot>,
}

impl Odds {
    /// A declaration from a declared size and a slot list.
    #[must_use]
    pub fn new(draw_size: Option<i64>, slots: Vec<Slot>) -> Self {
        Self { draw_size, slots }
    }

    /// The declared total, checked against `max` and against the declared size.
    ///
    /// The sum uses checked addition over the counts as unsigned, so a declaration no platform can
    /// hold is a refusal rather than a wrap. The bound is checked here, before any pick is
    /// allocated, so a slot count of a million costs one comparison and not a million picks.
    pub(crate) fn declared_total(&self, max: u64) -> Result<u64, Refusal> {
        if self.slots.is_empty() {
            return Err(Refusal::OddsInvalid {
                detail: "the declaration has no slots".to_owned(),
            });
        }

        let mut total: u64 = 0;
        for slot in &self.slots {
            let count = slot.checked_count()?;
            total = total
                .checked_add(count)
                .ok_or_else(|| Refusal::OddsInvalid {
                    detail: format!("the slot counts overflow u64 at tier {:?}", slot.tier),
                })?;
        }

        if let Some(declared) = self.draw_size {
            if declared < 0 {
                return Err(Refusal::OddsInvalid {
                    detail: format!("the declared draw size {declared} is negative"),
                });
            }
            let declared = u64::try_from(declared).map_err(|_| Refusal::OddsInvalid {
                detail: "the declared draw size does not fit in u64".to_owned(),
            })?;
            if declared != total {
                return Err(Refusal::OddsInvalid {
                    detail: format!(
                        "the slots total {total} but the declared draw size is {declared}"
                    ),
                });
            }
        }

        if total == 0 {
            return Err(Refusal::OddsInvalid {
                detail: "the declared total is zero, and a draw that picks nothing is not a draw"
                    .to_owned(),
            });
        }

        if total > max {
            return Err(Refusal::DrawTooLarge { total, max });
        }

        Ok(total)
    }
}
