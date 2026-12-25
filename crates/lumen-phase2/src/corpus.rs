//! The G-1 clip corpus of record (cures F-1 + F-2,
//! Phase 2 grill, 2026-12-25).
//!
//! F-1: the landed corpus was vacuous by construction — the
//! contact channel was constant in the normal clip and
//! identically zero in the additive clip, the 64 specs varied
//! only in one non-contact channel, and the error was sampled
//! at a single index. This corpus is built to the torogao
//! standard: contact curves vary per spec AND per clip, the
//! baseline is the dominant normal clip compiled alone, and
//! the contact error is sampled at EVERY blend boundary.
//! The planted control (`control_spec`) has a deliberately
//! sliding contact: its measured error must read NONZERO; it
//! is asserted in the measure leg and in tests, and excluded
//! from the gate statistics.
//!
//! F-2: the corpus is frozen as files of record under
//! `fixtures/clip-corpus/` (64 spec files + `MANIFEST.sha256`
//! + `FREEZE.md`); the G-1 measure leg runs over the files.
//! The generator below still reproduces the frozen bytes
//! exactly — a provenance test pins that, so the freeze is
//! honest. Generation is a pure function of the spec index:
//! no clock, no randomness, no seed state.

use std::collections::BTreeMap;

use lumen_phase1::blend::{BlendMode, BlendSpec, Clip, Key, Track, Transition};

/// Corpus size: 64 blend specs.
pub const CORPUS_N: i64 = 64;
/// The contact channel measured by the G-1 contact leg.
pub const CONTACT_CHANNEL: &str = "foot.contact";

fn key(t_us: i64, v_milli: i64) -> Key {
    Key { t_us, v_milli }
}

/// Deterministic per-spec variation: distinct salts give each
/// clip/channel its own curve family.
fn var(i: i64, salt: i64, span: i64) -> i64 {
    (i * (37 + salt * 13) + salt * 101) % span
}

fn clip(name: &str, arm: Vec<Key>, contact: Vec<Key>) -> Clip {
    let mut channels = BTreeMap::new();
    channels.insert("arm.l".to_string(), arm);
    channels.insert(CONTACT_CHANNEL.to_string(), contact);
    Clip { name: name.to_string(), channels }
}

/// Corpus spec `i`: three clips (walk = dominant normal,
/// wave = additive, step = normal), each with its own varying
/// contact curve; three tracks with blend boundaries at
/// 50,000 us and 120,000 us.
pub fn corpus_spec(i: i64) -> BlendSpec {
    let walk = clip(
        "walk",
        vec![key(0, i % 500), key(100_000, 300 + i % 200)],
        vec![
            key(0, 800 + var(i, 1, 200)),
            key(50_000, 600 + var(i, 2, 250)),
            key(100_000, 850 + var(i, 3, 150)),
            key(150_000, 650 + var(i, 4, 200)),
            key(200_000, 800 + var(i, 1, 200)),
        ],
    );
    let wave = clip(
        "wave",
        vec![key(0, 0), key(50_000, 400)],
        vec![
            key(0, var(i, 5, 120)),
            key(50_000, 150 + var(i, 6, 200)),
            key(100_000, var(i, 7, 100)),
        ],
    );
    let step = clip(
        "step",
        vec![key(0, 100 + i % 100), key(80_000, 200)],
        vec![key(0, 500 + var(i, 8, 200)), key(80_000, 750 + var(i, 9, 150))],
    );
    BlendSpec {
        format: "lumen-blend-spec/1".into(),
        duration_us: 200_000,
        clips: vec![walk, wave, step],
        tracks: vec![
            Track {
                clip: "walk".into(),
                start_us: 0,
                weight: vec![key(0, 1000)],
                mode: BlendMode::Normal,
                transition: None,
            },
            Track {
                clip: "wave".into(),
                start_us: 50_000,
                weight: vec![key(0, 800)],
                mode: BlendMode::Additive,
                transition: Some(Transition {
                    window_us: 50_000,
                    curve: vec![key(0, 0), key(50_000, 1000)],
                }),
            },
            Track {
                clip: "step".into(),
                start_us: 120_000,
                weight: vec![key(0, 900)],
                mode: BlendMode::Normal,
                transition: Some(Transition {
                    window_us: 40_000,
                    curve: vec![key(0, 0), key(40_000, 1000)],
                }),
            },
        ],
        ik: vec![],
    }
}

/// The planted control: corpus spec 3 with the additive
/// clip's contact replaced by a full-scale constant under a
/// fully-open transition, so at the 50,000 us boundary the
/// blended contact steps by ~720 milli where the baseline
/// does not. Its contact error MUST read nonzero.
pub fn control_spec() -> BlendSpec {
    let mut spec = corpus_spec(3);
    let wave = spec.clips.iter_mut().find(|c| c.name == "wave").expect("control clip");
    wave.channels.insert(
        CONTACT_CHANNEL.to_string(),
        vec![key(0, 900), key(50_000, 900), key(100_000, 900)],
    );
    let track = spec.tracks.iter_mut().find(|t| t.clip == "wave").expect("control track");
    track.transition = Some(Transition {
        window_us: 50_000,
        curve: vec![key(0, 1000), key(50_000, 1000)],
    });
    spec
}

/// Sample indices just after each track start — every blend
/// boundary of the spec, in track order.
pub fn boundary_indices(spec: &BlendSpec) -> Vec<usize> {
    use lumen_phase1::blend::SAMPLE_US;
    let steps = (spec.duration_us / SAMPLE_US) as usize + 1;
    let mut out = Vec::new();
    for t in &spec.tracks {
        let idx = (t.start_us / SAMPLE_US) as usize;
        if idx > 0 && idx < steps {
            out.push(idx);
        }
    }
    out
}

/// The contact leg: error of the blended contact channel
/// against the dominant normal clip compiled alone (the
/// spec's first track, alone), sampled at every blend
/// boundary. Returns (max, sum, samples) in milli-units.
pub fn contact_error(spec: &BlendSpec) -> (i64, i64, usize) {
    let blended = spec.compile().expect("corpus spec compiles");
    let mut baseline_spec = spec.clone();
    baseline_spec.tracks.truncate(1);
    let baseline = baseline_spec.compile().expect("baseline compiles");
    let bchan = blended.channels.get(CONTACT_CHANNEL).expect("blended contact channel");
    let base = baseline.channels.get(CONTACT_CHANNEL).expect("baseline contact channel");
    let mut max = 0i64;
    let mut sum = 0i64;
    let mut n = 0usize;
    for idx in boundary_indices(spec) {
        let err = ((bchan[idx] - bchan[idx - 1]) - (base[idx] - base[idx - 1])).abs();
        max = max.max(err);
        sum += err;
        n += 1;
    }
    (max, sum, n)
}

/// The canonical frozen bytes of one corpus spec file.
pub fn spec_bytes(spec: &BlendSpec) -> Vec<u8> {
    serde_json::to_string(spec).expect("corpus spec serialises").into_bytes()
}
