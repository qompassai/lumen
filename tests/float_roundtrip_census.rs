//! Census gate for the serde_json float-roundtrip defect
//! (format-ingest PHASE0-RECORD finding 1, 2026-11-30).
//!
//! Without serde_json's `float_roundtrip` feature its float parser
//! is not correctly rounded: on 18-significant-digit strings it can
//! land 1 ulp off Rust's own parser, and iterated parse-then-format
//! does not reach a fixpoint. Any freeze hash computed over a
//! reparsed JSON document is then parser-luck. These tests measure
//! the defect the way the Phase 0 census did — iterated
//! parse/format over random f32-domain values, counting the values
//! that fail to settle on their own bits — plus the finding's named
//! string as a single-value control. Both must pass with the
//! workspace-level `float_roundtrip` enablement in place.

/// Deterministic SplitMix64 stream: the census is a gate, so its
/// sample must be identical on every run and every machine.
struct SplitMix64(u64);

impl SplitMix64 {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

/// 10,244 f32-domain values (the Phase 0 census size), widened to
/// f64: random finite f32 bit patterns from a fixed seed.
fn census_values() -> Vec<f64> {
    let mut rng = SplitMix64(0xCE15_2026_1130_0001);
    let mut values = Vec::with_capacity(10_244);
    while values.len() < 10_244 {
        let bits = (rng.next_u64() >> 32) as u32;
        let v = f32::from_bits(bits);
        if v.is_finite() {
            values.push(f64::from(v));
        }
    }
    values
}

#[test]
fn named_string_parses_correctly_rounded() {
    // The isolated repro from PHASE0-RECORD finding 1: this string
    // is the correctly rounded decimal form of one specific f64;
    // the non-roundtrip parser landed 1 ulp below it.
    let s = "0.985649467553650238";
    let via_serde: f64 = serde_json::from_str(s).expect("serde parse");
    let via_rust: f64 = s.parse().expect("rust parse");
    assert_eq!(
        via_serde.to_bits(),
        via_rust.to_bits(),
        "serde_json parse of {s} is not correctly rounded: \
         got bits {:#x}, correctly rounded is {:#x}",
        via_serde.to_bits(),
        via_rust.to_bits()
    );
}

#[test]
fn parse_format_reaches_fixpoint_census() {
    let values = census_values();
    let mut unsettled = 0usize;
    let mut misrounded = 0usize;
    let mut oscillating = 0usize;
    for &v in &values {
        let s0 = serde_json::to_string(&v).expect("format");
        let p1: f64 = serde_json::from_str(&s0).expect("parse 1");
        let s1 = serde_json::to_string(&p1).expect("format 2");
        let p2: f64 = serde_json::from_str(&s1).expect("parse 2");
        let s2 = serde_json::to_string(&p2).expect("format 3");
        let p3: f64 = serde_json::from_str(&s2).expect("parse 3");
        if p1.to_bits() != v.to_bits() {
            misrounded += 1;
        }
        if p2.to_bits() != p1.to_bits() && p3.to_bits() == p1.to_bits() {
            oscillating += 1;
        }
        if p1.to_bits() != v.to_bits() || p2.to_bits() != p1.to_bits() {
            unsettled += 1;
        }
    }
    eprintln!(
        "census breakdown: {misrounded} misrounded on first parse, \
         {oscillating} in a 2-cycle, {unsettled} unsettled of {}",
        values.len()
    );
    assert_eq!(
        unsettled,
        0,
        "{unsettled}/{} census values fail to settle under iterated \
         serde_json parse/format (float_roundtrip defect present)",
        values.len()
    );
}
