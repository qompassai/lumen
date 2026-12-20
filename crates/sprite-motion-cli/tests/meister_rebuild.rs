//! The DESIGN §7 acceptance test, end to end: register → dump
//! manifest → rebuild from the manifest alone → compare on the
//! stack's vectors.
//!
//! The programme is the stack's own evidence set from the fleet
//! build (Leg 4, §10): the upstream-authored Run preset clip
//! (14 frames, 23 channels) sampled fractionally on a
//! 14 × 7 grid (2,254 channel values), and the recorded Ruby
//! guide evaluated at 41 points per channel over 19 channels
//! (779 points). The manifest is registered into a real meister
//! registry store through the store's own tools, read back from
//! the spine, and the rebuild that follows is given ONLY the
//! retrieved manifest: every artefact is fetched from a
//! hash-addressed pool by the manifest's hashes, verified
//! against them, and only then thawed, re-sampled, and
//! re-evaluated. The rebuilt vectors must equal the
//! pre-registration vectors exactly.
//!
//! These tests are `#[ignore]`d because they need a meister
//! binary built with the sprite registration tools; the lane
//! gate runs them with `MEISTER_BIN` set (see the lane record).
//! Run without it, an explicitly-run test fails by name rather
//! than skipping.

use std::path::{Path, PathBuf};

use sprite_motion_cli::clip_set_hash;
use sprite_motion_cli::meister_client::MeisterClient;
use sprite_motion_core::frozen;
use sprite_motion_core::guide::{curve_value, parse_guide};
use sprite_motion_core::json::{self, Value};
use sprite_motion_core::pose::{self, Clip};
use sprite_motion_core::registration::{ContentLabel, Registration, hash_hex};

/// SHA-256 of the fixture bytes `abc` (FIPS 180-4 example vector),
/// the cast identity's governing-reference hash.
const ABC_SHA: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

const PROVENANCE: &str =
    "rebuild test: Run preset frozen via sprite-motion/1; art is the recorded Ruby guide fixture";

fn meister_bin() -> String {
    std::env::var("MEISTER_BIN")
        .expect("MEISTER_BIN must name a meister binary built with the sprite registration tools")
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "sprite-motion-rebuild-{tag}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn run_clip() -> Clip {
    pose::examples()
        .into_iter()
        .find(|c| c.name == "Run")
        .expect("the Run preset exists")
}

/// The Leg-4 sampling grid: every frame × 7 fractional progress
/// points through the `between` sampler, all channel values.
fn sample_grid(clip: &Clip) -> Vec<f64> {
    let mut values = Vec::new();
    for frame in 0..clip.frames.len() {
        for k in 0..7 {
            let pose = pose::between(clip, frame, f64::from(k) / 7.0, true);
            values.extend_from_slice(&pose);
        }
    }
    values
}

fn guide_fixture_bytes() -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../sprite-motion-core/tests/fixtures/Ruby.guide.json");
    std::fs::read(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

/// The guide grid: every channel × 41 points through
/// `curve_value`.
fn guide_grid(bytes: &[u8]) -> Vec<f64> {
    let text = String::from_utf8(bytes.to_vec()).unwrap();
    let guide = parse_guide(&text).expect("the Ruby guide parses");
    let mut values = Vec::new();
    for (_, curve) in &guide.channels {
        for k in 0..41 {
            values.push(curve_value(&curve.keys, f64::from(k) / 40.0));
        }
    }
    values
}

/// The canonical stance-rig document: the rig the sampler
/// solves on, serialized from the core's own stance points.
fn rig_document() -> String {
    let points: Vec<Value> = pose::stance()
        .iter()
        .map(|p| Value::Arr(vec![Value::Num(p.x), Value::Num(p.y)]))
        .collect();
    json::write_compact(&Value::Obj(vec![
        (
            "rig".to_string(),
            Value::Str("sprite-motion/stance-1".into()),
        ),
        ("points".to_string(), Value::Arr(points)),
    ]))
}

fn s(text: &str) -> Value {
    Value::Str(text.into())
}

fn obj(fields: Vec<(&str, Value)>) -> Value {
    Value::Obj(
        fields
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect(),
    )
}

/// The cast identity for `ruby`, mirroring meister's own wire
/// fixture: every reference sourced from the `abc` fixture file.
fn identity(source: &Path) -> Value {
    let p = source.display().to_string();
    let reference = |extra: Vec<(&str, Value)>| {
        let mut fields = vec![
            ("path", s(&p)),
            ("sha256", s(ABC_SHA)),
            ("source", s("rebuild fixture")),
        ];
        fields.extend(extra);
        obj(fields)
    };
    obj(vec![
        ("display_name", s("Ruby")),
        ("role", s("sprite-motion rebuild test character")),
        ("model_scheme", s("single_model")),
        (
            "governing_references",
            Value::Arr(vec![reference(vec![
                ("id", s("sheet")),
                ("kind", s("sprite_sheet")),
                ("status", s("canonical")),
            ])]),
        ),
        (
            "appearance_references",
            Value::Arr(vec![reference(vec![("id", s("sheet-view"))])]),
        ),
        (
            "rig_references",
            Value::Arr(vec![reference(vec![("id", s("rig"))])]),
        ),
        (
            "forms",
            Value::Arr(vec![obj(vec![
                ("form_id", s("sheet")),
                ("kind", s("stage_sheet")),
                ("design_id", s("ruby-ns1")),
                ("canon_status", s("canonical")),
                ("governing_reference_id", s("sheet")),
            ])]),
        ),
        (
            "media_chain",
            Value::Arr(vec![obj(vec![
                ("path", s(&p)),
                ("snapshot_id", s("snap-1")),
                ("sha256", s(ABC_SHA)),
                ("status", s("candidate")),
                ("verdict", s("pending")),
            ])]),
        ),
        ("quarantined_variants", Value::Arr(vec![])),
    ])
}

struct Programme {
    store_root: PathBuf,
    pool: PathBuf,
    registration: Registration,
    retrieved: Registration,
    baseline_samples: Vec<f64>,
    baseline_guide: Vec<f64>,
    baseline_clip_hash: String,
}

/// Build the programme, register it into a fresh meister store,
/// and read the manifest back from the spine. Everything after
/// this point is given only `retrieved`.
fn setup(tag: &str) -> Programme {
    let bin = meister_bin();
    let root = temp_dir(tag);
    let store_root = root.join("store");
    let pool = root.join("pool");
    std::fs::create_dir_all(&pool).unwrap();

    // Artefacts and their manifest hashes. The baseline is the
    // frozen programme itself (freeze -> thaw): the manifest
    // pins the frozen clip, so the vectors are taken from its
    // thawed candidate, exactly what a rebuild can reproduce.
    let clip = run_clip();
    let frozen_clip = frozen::freeze_clip(&clip).expect("the Run clip freezes");
    let baseline_clip = frozen::thaw_to_candidate(&frozen_clip);
    let baseline_samples = sample_grid(&baseline_clip);
    assert_eq!(
        baseline_samples.len(),
        2254,
        "the Run vector set is 14 frames x 7 progress points x 23 channels"
    );
    let guide_bytes = guide_fixture_bytes();
    let baseline_guide = guide_grid(&guide_bytes);
    assert_eq!(
        baseline_guide.len(),
        779,
        "the guide vector set is 19 channels x 41 points"
    );
    let rig_bytes = rig_document().into_bytes();
    let frozen_doc = frozen::freeze_document(&frozen_clip);
    let rig_hash = hash_hex(&rig_bytes);
    let art_hash = hash_hex(&guide_bytes);
    let clip_hash = frozen::frozen_hash(&frozen_clip);
    std::fs::write(pool.join(&rig_hash), &rig_bytes).unwrap();
    std::fs::write(pool.join(&art_hash), &guide_bytes).unwrap();
    std::fs::write(pool.join(&clip_hash), frozen_doc.as_bytes()).unwrap();
    let registration = Registration::new(
        "ruby",
        rig_hash,
        vec![art_hash],
        vec![clip_hash.clone()],
        ContentLabel::Sfw,
        PROVENANCE,
    )
    .expect("the registration validates");

    // Meister setup over a full-profile session: project + cast.
    let source_dir = root.join("fixture");
    std::fs::create_dir_all(&source_dir).unwrap();
    let source = source_dir.join("source.txt");
    std::fs::write(&source, b"abc").unwrap();
    let store_arg = store_root.display().to_string();
    let mut setup_client =
        MeisterClient::spawn(&bin, Some(&store_arg), "full").expect("meister spawns");
    let envelope = |record_id: &str| {
        obj(vec![
            ("record_id", s(record_id)),
            ("origin_lane", s("qompass")),
            ("content_label", s("sfw")),
            ("evidence", s("rebuild test setup")),
        ])
    };
    setup_client
        .call_tool(
            "meister_project_create",
            obj(vec![
                ("envelope", envelope("rec-rebuild-create")),
                ("project_id", s("rebuild-game")),
                ("name", s("Rebuild Game")),
                ("engine", s("bevy")),
                ("genre_pack", s("platformer")),
            ]),
        )
        .expect("project_create succeeds");
    setup_client
        .call_tool(
            "meister_cast_add",
            obj(vec![
                ("envelope", envelope("rec-rebuild-cast")),
                ("project_id", s("rebuild-game")),
                ("character_id", s("ruby")),
                ("identity", identity(&source)),
            ]),
        )
        .expect("cast_add succeeds");
    drop(setup_client);

    // The registration itself goes through the assets profile —
    // the surface a sprite tool actually runs under.
    let mut client =
        MeisterClient::spawn(&bin, Some(&store_arg), "assets").expect("meister spawns");
    client
        .register("rebuild-game", &registration, "rec-rebuild-register")
        .expect("sprite_register succeeds");
    let retrieved = client
        .get("rebuild-game", "ruby")
        .expect("sprite_get returns the stored manifest");
    assert_eq!(
        retrieved, registration,
        "the manifest read back from the spine equals the emitted one"
    );
    Programme {
        store_root,
        pool,
        registration,
        retrieved,
        baseline_samples,
        baseline_guide,
        baseline_clip_hash: clip_set_hash(std::slice::from_ref(&baseline_clip)),
    }
}

/// Fetch one byte artefact from the pool and verify it against
/// its manifest hash; a mismatch or a missing file is a named
/// refusal, never a silent substitution.
fn fetch_bytes(pool: &Path, hash: &str) -> Result<Vec<u8>, String> {
    let bytes = std::fs::read(pool.join(hash))
        .map_err(|_| format!("pool holds no artefact for hash {hash}"))?;
    let actual = hash_hex(&bytes);
    if actual != hash {
        return Err(format!(
            "pool artefact for hash {hash} hashes to {actual} instead"
        ));
    }
    Ok(bytes)
}

fn max_diff(a: &[f64], b: &[f64]) -> f64 {
    assert_eq!(a.len(), b.len(), "vector lengths must agree");
    a.iter()
        .zip(b)
        .map(|(x, y)| (x - y).abs())
        .fold(0.0, f64::max)
}

/// Rebuild from the retrieved manifest alone and compare on
/// both vector sets. Returns the two max diffs.
fn rebuild(p: &Programme) -> Result<(f64, f64), String> {
    let m = &p.retrieved;
    // Rig: fetched and hash-verified (the rebuild solves on the
    // manifest's rig or not at all).
    fetch_bytes(&p.pool, &m.rig_hash)?;
    // Art: fetched, hash-verified, re-evaluated on the guide grid.
    let art = fetch_bytes(&p.pool, &m.art_hashes[0])?;
    let guide_values = guide_grid(&art);
    let guide_diff = max_diff(&guide_values, &p.baseline_guide);
    // Frozen clip: fetched, verified against its structural
    // hash, thawed, re-sampled on the Leg-4 grid.
    let doc_bytes = std::fs::read(p.pool.join(&m.frozen_clip_hashes[0])).map_err(|_| {
        format!(
            "pool holds no artefact for hash {}",
            m.frozen_clip_hashes[0]
        )
    })?;
    let doc_text = String::from_utf8(doc_bytes).map_err(|e| e.to_string())?;
    let doc = json::parse(&doc_text).map_err(|e| e.to_string())?;
    let frozen_clip = frozen::frozen_from_value(&doc).map_err(|e| e.to_string())?;
    let actual_hash = frozen::frozen_hash(&frozen_clip);
    if actual_hash != m.frozen_clip_hashes[0] {
        return Err(format!(
            "pool artefact for hash {} freezes to {actual_hash} instead",
            m.frozen_clip_hashes[0]
        ));
    }
    let rebuilt_clip = frozen::thaw_to_candidate(&frozen_clip);
    let rebuilt_hash = clip_set_hash(std::slice::from_ref(&rebuilt_clip));
    if rebuilt_hash != p.baseline_clip_hash {
        return Err(format!(
            "rebuilt clip set hash {rebuilt_hash} != baseline {}",
            p.baseline_clip_hash
        ));
    }
    let samples = sample_grid(&rebuilt_clip);
    Ok((max_diff(&samples, &p.baseline_samples), guide_diff))
}

#[test]
#[ignore = "needs MEISTER_BIN: a meister binary with the sprite registration tools"]
fn rebuild_from_manifest_alone_matches_the_vectors() {
    let p = setup("happy");
    assert!(
        p.store_root
            .join("rebuild-game/sprites/ruby.json")
            .is_file(),
        "the registration persists as a spine record"
    );
    let (sample_diff, guide_diff) = rebuild(&p).expect("the rebuild succeeds");
    assert_eq!(sample_diff, 0.0, "Run sampling rebuilt from the manifest");
    assert_eq!(
        guide_diff, 0.0,
        "guide evaluation rebuilt from the manifest"
    );
}

#[test]
#[ignore = "needs MEISTER_BIN: a meister binary with the sprite registration tools"]
fn rebuild_refuses_a_tampered_pool_artefact() {
    let p = setup("tamper");
    let art = p.pool.join(&p.retrieved.art_hashes[0]);
    let mut bytes = std::fs::read(&art).unwrap();
    bytes[0] ^= 0xFF;
    std::fs::write(&art, &bytes).unwrap();
    let err = rebuild(&p).expect_err("a tampered artefact must refuse the rebuild");
    assert!(
        err.contains(&p.retrieved.art_hashes[0]),
        "the refusal names the hash: {err}"
    );
}

#[test]
#[ignore = "needs MEISTER_BIN: a meister binary with the sprite registration tools"]
fn rebuild_refuses_a_missing_pool_artefact() {
    let p = setup("missing");
    std::fs::remove_file(p.pool.join(&p.retrieved.frozen_clip_hashes[0])).unwrap();
    let err = rebuild(&p).expect_err("a missing artefact must refuse the rebuild");
    assert!(
        err.contains(&p.retrieved.frozen_clip_hashes[0]),
        "the refusal names the hash: {err}"
    );
}

#[test]
#[ignore = "needs MEISTER_BIN: a meister binary with the sprite registration tools"]
fn nsfw_registration_is_refused_by_the_store() {
    let p = setup("nsfw");
    let bin = meister_bin();
    let store_arg = p.store_root.display().to_string();
    let mut client =
        MeisterClient::spawn(&bin, Some(&store_arg), "assets").expect("meister spawns");
    let nsfw = Registration::new(
        "ruby",
        p.registration.rig_hash.clone(),
        p.registration.art_hashes.clone(),
        p.registration.frozen_clip_hashes.clone(),
        ContentLabel::Nsfw,
        PROVENANCE,
    )
    .expect("the nsfw registration validates locally");
    let err = client
        .register("rebuild-game", &nsfw, "rec-rebuild-nsfw")
        .expect_err("the meister store must refuse an nsfw entry");
    assert!(
        err.contains("lane_mismatch"),
        "the refusal is the lane gate's, by name: {err}"
    );
}
