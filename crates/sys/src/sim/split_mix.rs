//! The generator behind every choice the simulator makes.

use std::time::Duration;

use crate::sim::faults::Chance;

/// SplitMix64: a small generator whose whole state is one `u64`.
#[derive(Clone, Debug)]
pub(crate) struct SplitMix {
    state: u64,
}

impl SplitMix {
    pub(crate) const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    pub(crate) fn draw(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.state;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^ (mixed >> 31)
    }

    /// A number in `0..bound`, or zero when `bound` is zero.
    pub(crate) fn below(&mut self, bound: u64) -> u64 {
        let wide = u128::from(self.draw()) * u128::from(bound);
        u64::try_from(wide >> 64).expect("the high half of a product of two u64 fits a u64")
    }

    /// An index into a collection of `length` items.
    pub(crate) fn index(&mut self, length: usize) -> usize {
        let bound = u64::try_from(length).expect("a collection's length fits a u64");
        usize::try_from(self.below(bound)).expect("an index below a length fits a usize")
    }

    /// Whether an event of this chance happens this time.
    pub(crate) fn happens(&mut self, chance: Chance) -> bool {
        match chance.one_in_count() {
            0 => false,
            one_in => self.below(u64::from(one_in)) == 0,
        }
    }

    /// Whole milliseconds from `low` to `high`, both included.
    pub(crate) fn millis(&mut self, low: u64, high: u64) -> Duration {
        Duration::from_millis(low + self.below(high - low + 1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_seed_draws_one_stream() {
        let mut first = SplitMix::new(7);
        let mut second = SplitMix::new(7);
        let drawn: Vec<u64> = (0..4).map(|_| first.draw()).collect();
        assert_eq!(drawn, (0..4).map(|_| second.draw()).collect::<Vec<_>>());
        assert_ne!(drawn[0], SplitMix::new(8).draw());
    }

    #[test]
    fn a_bounded_draw_stays_below_its_bound() {
        let mut generator = SplitMix::new(1);
        assert!((0..1000).all(|_| generator.below(3) < 3));
        assert_eq!(generator.below(0), 0);
    }
}
