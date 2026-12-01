//! SplitMix64, the one RNG `lvn-script/1` §7 defines. The
//! state is a single u64 held in implicit `f.` state: visible
//! in every save, reproducible in every replay.

/// SplitMix64 generator state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    /// Create a generator whose initial state is the project seed.
    pub fn new(seed: u64) -> Self {
        SplitMix64 { state: seed }
    }

    /// Rebuild a generator from a saved state word.
    pub fn from_state(state: u64) -> Self {
        SplitMix64 { state }
    }

    /// The current state word (what a save records).
    pub fn state(&self) -> u64 {
        self.state
    }

    /// Draw the next u64, advancing the state per the spec.
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Draw an index in `0..n`. Caller guarantees `n >= 1`.
    pub fn next_index(&mut self, n: usize) -> usize {
        debug_assert!(n >= 1);
        (self.next_u64() % n as u64) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::SplitMix64;

    #[test]
    fn seed_zero_first_draw_matches_published_vector() {
        // Positive control: the widely published SplitMix64
        // seed-0 first output. If the algorithm drifts, this
        // fails before any corpus test runs.
        let mut rng = SplitMix64::new(0);
        assert_eq!(rng.next_u64(), 0xE220_A839_7B1D_CDAF);
    }

    #[test]
    fn twin_generators_agree() {
        let mut a = SplitMix64::new(42);
        let mut b = SplitMix64::new(42);
        for _ in 0..128 {
            assert_eq!(a.next_u64(), b.next_u64());
        }
        assert_eq!(a.state(), b.state());
    }
}
