//! Seeded hashing PRNG: every random influence in a stroke derives
//! from `(seed, step index, salt)` through splitmix64, so a frozen
//! spec replays byte-identically in any process.

/// splitmix64 finaliser over a mixed input word.
pub fn hash64(seed: u64, index: u64, salt: u64) -> u64 {
    let mut z = seed
        .wrapping_add(index.wrapping_mul(0x9E37_79B9_7F4A_7C15))
        .wrapping_add(salt.wrapping_mul(0xBF58_476D_1CE4_E5B9));
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Uniform value in [0, 1) from `(seed, index, salt)`.
pub fn hash01(seed: u64, index: u64, salt: u64) -> f64 {
    let h = hash64(seed, index, salt);
    (h >> 11) as f64 / (1u64 << 53) as f64
}

pub const SALT_SCATTER_R: u64 = 1;
pub const SALT_SCATTER_A: u64 = 2;
pub const SALT_JITTER: u64 = 3;
pub const SALT_ROTATE: u64 = 4;
pub const SALT_PEAK: u64 = 101;
pub const SALT_EXPONENT: u64 = 102;
