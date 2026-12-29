//! The proving gate: a lumen-native SFW specimen (a synthetic
//! geometric still, drawn by this suite) exercised through every
//! contract gate of the design — source fidelity, recomposite,
//! completion confinement, mesh/atlas validity, twin-run byte
//! identity, the adversarial split, the export orientation
//! control, the layersplit bridge, and both surfaces.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use lumen_layerdecomp::compile::{compile, verify_package};
use lumen_layerdecomp::completion::{ingest_completion, plan_completion};
use lumen_layerdecomp::export::export_lumen;
use lumen_layerdecomp::import::import_layersplit;
use lumen_layerdecomp::spec::{
    Completion, LayerClass, LayerSpec, MeshSpec, Op, Shape, SourceSpec, Spec, Zone,
};
use lumen_layerdecomp::{Img, Mask, sha256_hex};

const W: u32 = 96;
const H: u32 = 80;

fn rect(x: f64, y: f64, w: f64, h: f64) -> Shape {
    Shape::Rect {
        op: Op::Add,
        x,
        y,
        w,
        h,
    }
}

fn layer(
    id: &str,
    group: &str,
    class: LayerClass,
    footprint: Vec<Shape>,
    completion: Completion,
    cell_px: u32,
) -> LayerSpec {
    LayerSpec {
        id: id.to_string(),
        group: group.to_string(),
        class,
        footprint,
        footprint_mask: None,
        alpha_shapes: None,
        alpha_mask: None,
        observed_add: None,
        observed_subtract: None,
        completion,
        margin_px: 0,
        swap_set: None,
        mesh: MeshSpec {
            cell_px,
            pivot: [W as f64 / 2.0, H as f64 / 2.0],
        },
        prompt: None,
        route: None,
        fallback_reason: None,
        consent_ref: None,
    }
}

/// The specimen spec, back to front.
fn specimen_spec(source_sha: String) -> Spec {
    let mut cloak = layer(
        "cloak",
        "body",
        LayerClass::Standard,
        vec![rect(18.0, 36.0, 60.0, 42.0)],
        Completion::Routed,
        8,
    );
    cloak.prompt = Some("continue the plain deep-teal cloth, flat colour, no pattern".to_string());
    // The torso has an authored hole at (40,44,3x3): the flat
    // image's truth is that the cloak shows there.
    cloak.observed_add = Some(vec![rect(40.0, 44.0, 3.0, 3.0)]);
    let mut torso = layer(
        "torso",
        "body",
        LayerClass::Standard,
        vec![rect(30.0, 26.0, 36.0, 44.0)],
        Completion::None,
        8,
    );
    torso.observed_subtract = Some(vec![rect(40.0, 44.0, 3.0, 3.0)]);
    // The sleeve's hidden strip (under the scarves, far from any
    // identity zone) is the extend-policy demonstrator: an extend
    // layer whose region touched an identity zone would be
    // refused by the confinement gate, by design.
    let sleeve = layer(
        "sleeve",
        "body",
        LayerClass::Standard,
        vec![rect(28.0, 52.0, 44.0, 18.0)],
        Completion::Extend,
        8,
    );
    let mut scarf_a = layer(
        "scarf_a",
        "outfit",
        LayerClass::Standard,
        vec![rect(34.0, 58.0, 28.0, 8.0)],
        Completion::None,
        4,
    );
    scarf_a.swap_set = Some("scarf".to_string());
    let mut scarf_b = layer(
        "scarf_b",
        "outfit",
        LayerClass::Standard,
        vec![rect(36.0, 57.0, 28.0, 10.0)],
        Completion::None,
        4,
    );
    scarf_b.swap_set = Some("scarf".to_string());
    Spec {
        format: "estate-layer-decomp/1".to_string(),
        name: "gate-specimen".to_string(),
        source: SourceSpec {
            path: "specimen.png".to_string(),
            sha256: source_sha,
            width: W,
            height: H,
        },
        travel_px: 6,
        feather_px: 2,
        draft: false,
        identity_zones: vec![
            Zone {
                name: "face_zone".to_string(),
                shapes: vec![rect(36.0, 10.0, 24.0, 24.0)],
                mask: None,
            },
            Zone {
                name: "hands_zone".to_string(),
                shapes: vec![rect(0.0, 60.0, 10.0, 20.0)],
                mask: None,
            },
        ],
        ignore: Vec::new(),
        layers: vec![
            layer(
                "plate",
                "background",
                LayerClass::Plate,
                vec![rect(0.0, 0.0, W as f64, H as f64)],
                Completion::None,
                16,
            ),
            cloak,
            torso,
            sleeve,
            scarf_a,
            scarf_b,
            layer(
                "hair_back",
                "head",
                LayerClass::Identity,
                vec![rect(36.0, 8.0, 24.0, 26.0)],
                Completion::None,
                8,
            ),
            LayerSpec {
                footprint: vec![Shape::Circle {
                    op: Op::Add,
                    cx: 48.0,
                    cy: 22.0,
                    r: 11.0,
                }],
                ..layer(
                    "face",
                    "head",
                    LayerClass::Identity,
                    vec![],
                    Completion::None,
                    4,
                )
            },
            layer(
                "eye",
                "head",
                LayerClass::Identity,
                vec![rect(44.0, 29.0, 4.0, 3.0)],
                Completion::None,
                1,
            ),
            layer(
                "hair_front",
                "head",
                LayerClass::Identity,
                vec![Shape::Polygon {
                    op: Op::Add,
                    points: vec![
                        [34.0, 6.0],
                        [62.0, 6.0],
                        [62.0, 30.0],
                        [70.0, 44.0],
                        [70.0, 52.0],
                        [58.0, 52.0],
                        [56.0, 28.0],
                        [40.0, 28.0],
                        [34.0, 30.0],
                    ],
                }],
                Completion::None,
                8,
            ),
        ],
    }
}

fn layer_colour(id: &str) -> [u8; 3] {
    match id {
        "cloak" => [20, 90, 95],
        "torso" => [180, 80, 40],
        "sleeve" => [100, 120, 60],
        "scarf_a" => [210, 170, 30],
        "scarf_b" => [120, 60, 180],
        "hair_back" => [60, 40, 25],
        "face" => [240, 205, 170],
        "eye" => [25, 25, 30],
        "hair_front" => [95, 65, 35],
        _ => [0, 0, 0],
    }
}

/// Paint the flattened still the spec describes: back-to-front,
/// opaque footprints, the torso's authored hole respected, plus
/// two asymmetric orientation markers (a yellow block top-left on
/// the plate, a magenta triangle on the torso).
fn paint_specimen(spec: &Spec) -> Img {
    let mut img = Img::new(W, H);
    // plate: vertical gradient
    for y in 0..H {
        let t = y as f32 / (H - 1) as f32;
        let c = [
            (200.0 - 30.0 * t) as u8,
            (210.0 - 30.0 * t) as u8,
            (220.0 - 25.0 * t) as u8,
        ];
        for x in 0..W {
            img.set(x, y, [c[0], c[1], c[2], 255]);
        }
    }
    for layer in &spec.layers {
        if layer.id == "plate" {
            continue;
        }
        let fp = lumen_layerdecomp::spec::rasterize(&layer.footprint, W, H);
        let col = layer_colour(&layer.id);
        for y in 0..H {
            for x in 0..W {
                if fp.get(x, y) == 0 {
                    continue;
                }
                if layer.id == "torso" && (40..43).contains(&x) && (44..47).contains(&y) {
                    continue; // the authored hole: cloak shows
                }
                img.set(x, y, [col[0], col[1], col[2], 255]);
            }
        }
    }
    // orientation markers
    for y in 0..4 {
        for x in 0..4 {
            img.set(x, y, [255, 255, 0, 255]);
        }
    }
    for y in 27..35 {
        for x in 31..39 {
            if x - 31 <= y - 27 {
                img.set(x, y, [255, 0, 255, 255]);
            }
        }
    }
    img
}

struct Fixture {
    _dir: tempfile::TempDir,
    spec_path: PathBuf,
    source_path: PathBuf,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let source_path = dir.path().join("specimen.png");
    // Two-pass: the spec pins the source hash.
    let probe = specimen_spec(String::new());
    let img = paint_specimen(&probe);
    img.save(&source_path).unwrap();
    let sha = sha256_hex(&std::fs::read(&source_path).unwrap());
    let spec = specimen_spec(sha);
    let spec_path = dir.path().join("spec.json");
    std::fs::write(&spec_path, serde_json::to_string_pretty(&spec).unwrap()).unwrap();
    Fixture {
        _dir: dir,
        spec_path,
        source_path,
    }
}

fn dir_bytes(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    fn walk(base: &Path, cur: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for e in std::fs::read_dir(cur).unwrap() {
            let e = e.unwrap();
            let p = e.path();
            if p.is_dir() {
                walk(base, &p, out);
            } else {
                out.insert(
                    p.strip_prefix(base).unwrap().to_string_lossy().to_string(),
                    std::fs::read(&p).unwrap(),
                );
            }
        }
    }
    walk(dir, dir, &mut out);
    out
}

#[test]
fn compile_passes_all_gates() {
    let fx = fixture();
    let out = fx._dir.path().join("pkg");
    let report = compile(&fx.spec_path, &out).expect("compile");
    assert!(report.pass, "report: {report:?}");
    assert_eq!(report.source_fidelity.bad, 0);
    assert!(report.source_fidelity.checked > 0);
    assert_eq!(report.recomposite.unclaimed, 0);
    assert_eq!(report.recomposite.exact, report.recomposite.claimed);
    assert_eq!(report.confinement.identity_layer_bad_px, 0);
    assert_eq!(report.confinement.identity_zone_bad_px, 0);
    assert_eq!(report.confinement.route_visible_at_rest, 0);
    assert_eq!(report.mesh_atlas.atlas_mismatch_px, 0);
    let by_id: BTreeMap<&str, &lumen_layerdecomp::compile::LayerReport> =
        report.layers.iter().map(|l| (l.id.as_str(), l)).collect();
    // Identity: hair over the face leaves the face incomplete,
    // measured — never completed.
    assert_eq!(by_id["face"].completion_state, "incomplete");
    assert!(by_id["face"].incomplete_px > 0);
    assert_eq!(by_id["face"].extension_px, 0);
    assert_eq!(by_id["face"].route_px, 0);
    // The cloak waits for the completion stage.
    assert_eq!(by_id["cloak"].completion_state, "awaiting_completion");
    assert!(by_id["cloak"].incomplete_px > 0);
    // The torso's strip under the hair stays honestly incomplete.
    assert_eq!(by_id["torso"].completion_state, "incomplete");
    assert!(by_id["torso"].incomplete_px > 0);
    // The sleeve's hidden strip (under the scarves) is
    // extension-filled, outside every identity zone.
    assert_eq!(by_id["sleeve"].completion_state, "complete");
    assert!(by_id["sleeve"].extension_px > 0);
    // The eye is fully observed source.
    assert_eq!(by_id["eye"].completion_state, "complete");
    assert_eq!(by_id["eye"].source_px, 12);
    // Verify from disk agrees.
    let report2 = verify_package(&out, &fx.source_path).expect("verify");
    assert!(report2.pass);
}

#[test]
fn twin_run_byte_identical() {
    let fx = fixture();
    let a = fx._dir.path().join("pkg-a");
    let b = fx._dir.path().join("pkg-b");
    compile(&fx.spec_path, &a).expect("compile a");
    compile(&fx.spec_path, &b).expect("compile b");
    assert_eq!(dir_bytes(&a), dir_bytes(&b));
}

#[test]
fn completion_plan_and_ingest_confined() {
    let fx = fixture();
    let out = fx._dir.path().join("pkg");
    compile(&fx.spec_path, &out).expect("compile");
    let composite_before = std::fs::read(out.join("composite.png")).unwrap();
    let packets = plan_completion(&out, &fx.source_path).expect("plan");
    assert_eq!(packets.len(), 1);
    let packet = &packets[0];
    assert_eq!(packet.layer, "cloak");
    assert!(packet.eligible_px > 0, "eligible: {packet:?}");
    assert!(packet.excluded_px > 0, "excluded: {packet:?}");
    // A synthetic return: correct inside the mask, garbage outside.
    let source = Img::load(&fx.source_path).unwrap();
    let mask = Mask::load_gray(&out.join(&packet.mask_file)).unwrap();
    let mut ret = source.clone();
    for y in 0..H {
        for x in 0..W {
            if mask.get(x, y) == 255 {
                ret.set(x, y, [15, 70, 80, 255]);
            }
        }
    }
    ret.set(0, 79, [255, 0, 0, 255]); // outside-mask garbage
    ret.set(95, 0, [255, 0, 0, 255]);
    let return_path = fx._dir.path().join("return.png");
    ret.save(&return_path).unwrap();
    let receipt = ingest_completion(&out, &fx.source_path, "cloak", &return_path).expect("ingest");
    assert_eq!(receipt.accepted_px, packet.eligible_px);
    assert!(receipt.discarded_outside_mask_changed_px >= 2);
    assert_eq!(receipt.rest_diff_px, 0);
    // At rest, nothing changed: the composite is byte-identical.
    let composite_after = std::fs::read(out.join("composite.png")).unwrap();
    assert_eq!(composite_before, composite_after);
    let report = verify_package(&out, &fx.source_path).expect("verify");
    assert!(report.pass, "report: {report:?}");
    let cloak = report.layers.iter().find(|l| l.id == "cloak").unwrap();
    assert_eq!(cloak.completion_state, "completed");
    assert_eq!(cloak.route_px, packet.eligible_px);
}

#[test]
fn adversarial_split() {
    let fx = fixture();
    // Mutated source hash.
    let mut spec = specimen_spec("0".repeat(64));
    let bad_path = fx._dir.path().join("bad-spec.json");
    std::fs::write(&bad_path, serde_json::to_string_pretty(&spec).unwrap()).unwrap();
    let err = compile(&bad_path, &fx._dir.path().join("pkg-bad")).unwrap_err();
    assert_eq!(err.name(), "SOURCE_HASH_MISMATCH");
    // Identity layer with a routed policy.
    spec = specimen_spec(sha256_hex(&std::fs::read(&fx.source_path).unwrap()));
    spec.layers
        .iter_mut()
        .find(|l| l.id == "face")
        .unwrap()
        .completion = Completion::Routed;
    let p = fx._dir.path().join("id-spec.json");
    std::fs::write(&p, serde_json::to_string_pretty(&spec).unwrap()).unwrap();
    let err = compile(&p, &fx._dir.path().join("pkg-id")).unwrap_err();
    assert_eq!(err.name(), "COMPLETION_ON_IDENTITY");
    // Hosted packet without consent record.
    spec = specimen_spec(sha256_hex(&std::fs::read(&fx.source_path).unwrap()));
    let cloak = spec.layers.iter_mut().find(|l| l.id == "cloak").unwrap();
    cloak.route = Some("hosted".to_string());
    let p = fx._dir.path().join("hosted-spec.json");
    std::fs::write(&p, serde_json::to_string_pretty(&spec).unwrap()).unwrap();
    let err = compile(&p, &fx._dir.path().join("pkg-hosted")).unwrap_err();
    assert_eq!(err.name(), "HOSTED_PACKET_INCOMPLETE");
    // Unclaimed hole: drop the plate.
    spec = specimen_spec(sha256_hex(&std::fs::read(&fx.source_path).unwrap()));
    spec.layers.retain(|l| l.id != "plate");
    let p = fx._dir.path().join("hole-spec.json");
    std::fs::write(&p, serde_json::to_string_pretty(&spec).unwrap()).unwrap();
    let err = compile(&p, &fx._dir.path().join("pkg-hole")).unwrap_err();
    assert_eq!(err.name(), "UNCLAIMED_SOURCE_PIXEL");
    // Mesh vertex cap: a 300x300 plate at cell_px 1 needs
    // 301x301 vertices — over the consumer's 32,767 cap
    // (minimum legal cell is 2). The main specimen's canvas is
    // too small to ever trip the cap, so this case is separate.
    let big_dir = fx._dir.path().join("big");
    std::fs::create_dir_all(&big_dir).unwrap();
    let mut big_img = Img::new(300, 300);
    for y in 0..300 {
        for x in 0..300 {
            big_img.set(x, y, [150, 160, 170, 255]);
        }
    }
    big_img.save(&big_dir.join("big.png")).unwrap();
    let big_sha = sha256_hex(&std::fs::read(big_dir.join("big.png")).unwrap());
    let mut big_spec = specimen_spec(big_sha.clone());
    big_spec.name = "big".to_string();
    big_spec.source = SourceSpec {
        path: "big.png".to_string(),
        sha256: big_sha,
        width: 300,
        height: 300,
    };
    big_spec.identity_zones = Vec::new();
    big_spec.layers = vec![LayerSpec {
        mesh: MeshSpec {
            cell_px: 1,
            pivot: [150.0, 150.0],
        },
        ..layer(
            "plate",
            "background",
            LayerClass::Plate,
            vec![rect(0.0, 0.0, 300.0, 300.0)],
            Completion::None,
            1,
        )
    }];
    let p = big_dir.join("spec.json");
    std::fs::write(&p, serde_json::to_string_pretty(&big_spec).unwrap()).unwrap();
    let err = compile(&p, &big_dir.join("pkg")).unwrap_err();
    assert_eq!(err.name(), "MESH_VERTEX_CAP");
}

/// The export orientation control: simulate the consumer's
/// documented render mapping (pixel = centre + ppu × position,
/// v-down UV, NEAREST texel, pixel-centre barycentric coverage)
/// over the exported spec and require a pixel-exact match with
/// the package composite. A flipped conversion fails here.
#[test]
fn export_orientation_control() {
    let fx = fixture();
    let out = fx._dir.path().join("pkg");
    compile(&fx.spec_path, &out).expect("compile");
    let export_dir = fx._dir.path().join("export");
    let ppu = 100.0f32;
    let file = export_lumen(&out, &export_dir, ppu).expect("export");
    let spec: serde_json::Value =
        serde_json::from_slice(&std::fs::read(export_dir.join(&file)).unwrap()).unwrap();
    let composite = Img::load(&out.join("composite.png")).unwrap();
    // Consumer-simulated render.
    let mut canvas = Img::new(W, H);
    let textures: Vec<Img> = spec["textures"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| Img::load(&export_dir.join(t.as_str().unwrap())).unwrap())
        .collect();
    for d in spec["drawables"].as_array().unwrap() {
        let tex = &textures[d["texture"].as_i64().unwrap() as usize];
        let uvs: Vec<[f64; 2]> = d["uvs"]
            .as_array()
            .unwrap()
            .chunks(2)
            .map(|c| [c[0].as_f64().unwrap(), c[1].as_f64().unwrap()])
            .collect();
        let pos: Vec<[f64; 2]> = d["keyforms"][0]["positions"]
            .as_array()
            .unwrap()
            .chunks(2)
            .map(|c| [c[0].as_f64().unwrap(), c[1].as_f64().unwrap()])
            .collect();
        assert_eq!(pos.len(), uvs.len());
        // model position -> canvas pixel, per the consumer contract
        let pts: Vec<[f64; 2]> = pos
            .iter()
            .map(|p| {
                [
                    W as f64 / 2.0 + ppu as f64 * p[0],
                    H as f64 / 2.0 + ppu as f64 * p[1],
                ]
            })
            .collect();
        for tri in d["indices"].as_array().unwrap().chunks(3) {
            let idx: Vec<usize> = tri.iter().map(|v| v.as_i64().unwrap() as usize).collect();
            let (a, b, c) = (pts[idx[0]], pts[idx[1]], pts[idx[2]]);
            let denom = (b[1] - c[1]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[1] - c[1]);
            if denom == 0.0 {
                continue;
            }
            let (minx, maxx) = (
                a[0].min(b[0]).min(c[0]).floor().max(0.0) as u32,
                a[0].max(b[0]).max(c[0]).ceil().min(W as f64) as u32,
            );
            let (miny, maxy) = (
                a[1].min(b[1]).min(c[1]).floor().max(0.0) as u32,
                a[1].max(b[1]).max(c[1]).ceil().min(H as f64) as u32,
            );
            for y in miny..maxy {
                for x in minx..maxx {
                    let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
                    let w0 = ((b[1] - c[1]) * (px - c[0]) + (c[0] - b[0]) * (py - c[1])) / denom;
                    let w1 = ((c[1] - a[1]) * (px - c[0]) + (a[0] - c[0]) * (py - c[1])) / denom;
                    let w2 = 1.0 - w0 - w1;
                    if w0 < -1e-9 || w1 < -1e-9 || w2 < -1e-9 {
                        continue;
                    }
                    let u = w0 * uvs[idx[0]][0] + w1 * uvs[idx[1]][0] + w2 * uvs[idx[2]][0];
                    let v = w0 * uvs[idx[0]][1] + w1 * uvs[idx[1]][1] + w2 * uvs[idx[2]][1];
                    let tx = (u * tex.w as f64).floor().clamp(0.0, tex.w as f64 - 1.0) as u32;
                    let ty = (v * tex.h as f64).floor().clamp(0.0, tex.h as f64 - 1.0) as u32;
                    let s = tex.get(tx, ty);
                    // single-layer drawables here are opaque where
                    // covered; composite source-over generally:
                    let mut one = Img::new(1, 1);
                    one.set(0, 0, s);
                    let mut px_img = Img::new(1, 1);
                    px_img.set(0, 0, canvas.get(x, y));
                    lumen_layerdecomp::composite_over(&mut px_img, &one, 0, 0);
                    canvas.set(x, y, px_img.get(0, 0));
                }
            }
        }
    }
    assert_eq!(
        canvas.px, composite.px,
        "consumer-simulated render must equal the package composite"
    );
}

#[test]
fn import_layersplit_draft() {
    let dir = tempfile::tempdir().unwrap();
    let set = dir.path().join("set");
    std::fs::create_dir_all(&set).unwrap();
    // Input still + two layer files (full-canvas RGBA).
    let mut input = Img::new(8, 8);
    for y in 0..8 {
        for x in 0..8 {
            input.set(x, y, [200, 200, 200, 255]);
        }
    }
    input.save(&set.join("input.png")).unwrap();
    let input_sha = sha256_hex(&std::fs::read(set.join("input.png")).unwrap());
    let mut hair = Img::new(8, 8);
    for y in 0..3 {
        for x in 0..8 {
            hair.set(x, y, [50, 30, 20, 255]);
        }
    }
    hair.save(&set.join("hair_front.png")).unwrap();
    let mut clothes = Img::new(8, 8);
    for y in 3..8 {
        for x in 0..8 {
            clothes.set(x, y, [40, 80, 120, 255]);
        }
    }
    clothes.save(&set.join("clothes.png")).unwrap();
    let manifest = serde_json::json!({
        "format": "layersplit/1",
        "input": {"file": "input.png", "sha256": input_sha, "width": 8, "height": 8},
        "layers": [
            {"name": "clothes", "z": 1, "file": "clothes.png"},
            {"name": "hair_front", "z": 2, "file": "hair_front.png"}
        ]
    });
    std::fs::write(
        set.join("layersplit.json"),
        serde_json::to_string_pretty(&manifest).unwrap(),
    )
    .unwrap();
    let out_dir = dir.path().join("draft");
    let spec_path = import_layersplit(&set, &out_dir).expect("import");
    let (spec, _) = Spec::load(&spec_path).unwrap();
    assert!(spec.draft);
    let hair_spec = spec.layers.iter().find(|l| l.id == "hair_front").unwrap();
    assert_eq!(hair_spec.class, LayerClass::Identity);
    let clothes_spec = spec.layers.iter().find(|l| l.id == "clothes").unwrap();
    assert_eq!(clothes_spec.class, LayerClass::Standard);
    // A draft never compiles.
    let err = compile(&spec_path, &dir.path().join("pkg-draft")).unwrap_err();
    assert_eq!(err.name(), "SPEC_IS_DRAFT");
}

fn bin_path(name: &str) -> PathBuf {
    // Standard layout: <profile>/deps/<test-bin>, bins in <profile>/.
    // Some estate layouts differ; ascend until the bin is found.
    let exe = std::env::current_exe().unwrap();
    let mut dir = exe.parent().map(|p| p.to_path_buf());
    for _ in 0..8 {
        let Some(d) = dir else { break };
        let candidate = d.join(name);
        if candidate.is_file() {
            return candidate;
        }
        dir = d.parent().map(|p| p.to_path_buf());
    }
    panic!("bin {name} not found above {}", exe.display());
}

#[test]
fn cli_and_tui_surfaces() {
    let fx = fixture();
    let cli = bin_path("lumen-layerdecomp");
    let out = std::process::Command::new(&cli)
        .arg("validate")
        .arg(&fx.spec_path)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("VALIDATE PASS"));
    let out = std::process::Command::new(&cli)
        .arg("bogus")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    // The TUI answers the same commands over stdin.
    let tui = bin_path("lumen-layerdecomp-tui");
    let mut child = std::process::Command::new(&tui)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    {
        use std::io::Write;
        let stdin = child.stdin.as_mut().unwrap();
        writeln!(stdin, "layers {}", fx.spec_path.display()).unwrap();
        writeln!(stdin, "validate {}", fx.spec_path.display()).unwrap();
        writeln!(stdin, "quit").unwrap();
    }
    let out = child.wait_with_output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("id=hair_front"), "tui out: {text}");
    assert!(text.contains("VALIDATE PASS"), "tui out: {text}");
}
