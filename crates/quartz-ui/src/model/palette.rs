//! The 14-slot categorical palette of 11 section 3.3 and the color a category uses.

pub(crate) use quartz_types::{CategoryColor, PaletteSlot};

/// Number of categorical palette slots.
const PALETTE_LEN: usize = PaletteSlot::ALL.len();

/// One value per palette slot, looked up without a fallback because every slot is present.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PaletteSlotMap<T>([T; PALETTE_LEN]);

impl<T: Copy> PaletteSlotMap<T> {
    /// Uses one system color for all category slots in high contrast (11 section 2).
    #[cfg(windows)]
    pub(crate) fn filled(value: T) -> Self {
        Self([value; PALETTE_LEN])
    }
}

impl<T> PaletteSlotMap<T> {
    /// Builds the map by calling `value` once per slot in palette order, stopping at the first
    /// error.
    ///
    /// # Errors
    /// Returns the first error `value` returns.
    pub(crate) fn try_from_fn<E>(
        mut value: impl FnMut(PaletteSlot) -> Result<T, E>,
    ) -> Result<Self, E> {
        let mut values = Vec::with_capacity(PALETTE_LEN);
        for slot in PaletteSlot::ALL {
            values.push(value(slot)?);
        }
        let Ok(values) = <[T; PALETTE_LEN]>::try_from(values) else {
            unreachable!("one value was built per slot");
        };
        Ok(Self(values))
    }

    /// The value of `slot`.
    #[must_use]
    pub(crate) fn get(&self, slot: PaletteSlot) -> &T {
        self.0
            .get(usize::from(slot.get() - 1))
            .expect("a palette slot always indexes the map")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_number_their_token_keys() {
        assert_eq!(PaletteSlot::numbered(1).token_key(), "cat.1");
        assert_eq!(PaletteSlot::numbered(14).token_key(), "cat.14");
        let keys: Vec<&str> = PaletteSlot::ALL
            .iter()
            .map(|slot| slot.token_key())
            .collect();
        assert_eq!(keys.len(), PALETTE_LEN);
    }

    #[test]
    #[should_panic(expected = "palette slots are numbered 1 to 14")]
    fn slot_fifteen_does_not_exist() {
        let _ = PaletteSlot::numbered(15);
    }

    #[test]
    fn first_unused_skips_taken_slots_and_ignores_neutral() {
        let used = [
            CategoryColor::Palette(PaletteSlot::numbered(1)),
            CategoryColor::Neutral,
            CategoryColor::Palette(PaletteSlot::numbered(3)),
        ];
        assert_eq!(
            PaletteSlot::first_unused(&used),
            Some(PaletteSlot::numbered(2))
        );
        let all = PaletteSlot::ALL.map(CategoryColor::Palette);
        assert_eq!(PaletteSlot::first_unused(&all), None);
    }

    #[test]
    fn map_returns_the_value_built_for_each_slot() {
        let map =
            PaletteSlotMap::try_from_fn(|slot| Ok::<_, std::convert::Infallible>(slot.token_key()))
                .expect("infallible");
        assert_eq!(*map.get(PaletteSlot::numbered(8)), "cat.8");
    }

    #[test]
    fn category_color_round_trips_canonical_wire_tokens() {
        assert_eq!(CategoryColor::ALL.len(), PALETTE_LEN + 1);
        for color in CategoryColor::ALL {
            assert_eq!(color.token_key().parse::<CategoryColor>().ok(), Some(color));
        }
        assert_eq!("cat.0".parse::<CategoryColor>().ok(), None);
        assert_eq!("cat.15".parse::<CategoryColor>().ok(), None);
        assert_eq!("".parse::<CategoryColor>().ok(), None);
    }
}
