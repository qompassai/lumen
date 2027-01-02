//! The `import-seethrough` adapter gate: an estate-authored
//! synthetic proposer-output directory (tag stack + depth file,
//! drawn by this suite) exercised through the adapter gate
//! (drafted order, identity mapping, footprint counts, cited
//! hashes, twin-draft byte identity), the provenance gate (the
//! drafted spec, authored, compiles through the existing §6
//! gates), the identity gate (zero proposer-class pixels in
//! identity layers), the CLI surface, and the adversarial split
//! (unknown tag, duplicate tag, missing depth, empty layer,
//! hash mismatch — each refused by name).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use lumen_layerdecomp::compile::{compile, load_manifest};
use lumen_layerdecomp::import::import_seethrough;
use lumen_layerdecomp::spec::{Completion, LayerClass, Spec};
use lumen_layerdecomp::{Img, Mask, sha256_hex};

const W: u32 = 96;
const H: u32 = 80;

/// The fixture's tags in drafted order (depth median descending,
/// the 0.50 tie broken by tag).
const ORDER: [&str; 6] = [
    "back hair",
    "bottomwear",
    "topwear",
    "face",
    "front hair",
    "irides",
];

fn depth_of(tag: &str) -> f64 {
    match tag {
        "back hair" => 0.90,
        "bottomwear" => 0.50,
        "topwear" => 0.50,
        "face" => 0.40,
        "front hair" => 0.30,
        "irides" => 0.20,
        _ => 0.10,
    }
}

/// Paint one proposer layer (binary alpha; the loud proposer
/// colour is deliberately not any source colour — proposer
/// pixels are cited data, never delivered art) and count its
/// footprint pixels as painted.
fn paint_layer(tag: &str) -> (Img, u64) {
    let mut img = Img::new(W, H);
    let mut count = 0u64;
    let rect = |img: &mut Img, x0: u32, y0: u32, w: u32, h: u32, count: &mut u64| {
        for y in y0..y0 + h {
            for x in x0..x0 + w {
                img.set(x, y, [255, 0, 255, 255]);
                *count += 1;
            }
        }
    };
    match tag {
        "back hair" => rect(&mut img, 36, 8, 24, 26, &mut count),
        "bottomwear" => rect(&mut img, 30, 52, 36, 22, &mut count),
        "topwear" => rect(&mut img, 30, 30, 36, 28, &mut count),
        "front hair" => rect(&mut img, 34, 6, 28, 10, &mut count),
        "irides" => {
            rect(&mut img, 44, 20, 3, 3, &mut count);
            rect(&mut img, 50, 20, 3, 3, &mut count);
        }
        "face" => {
            for y in 0..H {
                for x in 0..W {
                    let (dx, dy) = (x as f64 + 0.5 - 48.0, y as f64 + 0.5 - 22.0);
                    if dx * dx + dy * dy <= 121.0 {
                        img.set(x, y, [255, 0, 255, 255]);
                        count += 1;
                    }
                }
            }
        }
        _ => rect(&mut img, 4, 4, 6, 6, &mut count),
    }
    (img, count)
}

fn source_colour(tag: &str) -> [u8; 3] {
    match tag {
        "back hair" => [58, 40, 28],
        "bottomwear" => [40, 60, 110],
        "topwear" => [70, 130, 90],
        "face" => [232, 196, 160],
        "front hair" => [88, 58, 36],
        "irides" => [40, 90, 200],
        _ => [120, 120, 120],
    }
}

/// The source still: the layers' footprints painted back to
/// front in drafted order with source colours; transparent
/// outside the union.
fn paint_source() -> Img {
    let mut src = Img::new(W, H);
    for tag in ORDER {
        let (layer_img, _) = paint_layer(tag);
        let c = source_colour(tag);
        for y in 0..H {
            for x in 0..W {
                if layer_img.get(x, y)[3] > 0 {
                    src.set(x, y, [c[0], c[1], c[2], 255]);
                }
            }
        }
    }
    src
}

#[derive(Default)]
struct Opts {
    /// Extra (tag, image, depth) entries appended to the stack.
    extra: Vec<(String, Img, f64)>,
    /// A second manifest entry for this tag (same image).
    duplicate: Option<String>,
    /// Tags left out of depth.json.
    omit_depth: Vec<String>,
    /// The manifest pin for this tag is replaced by a wrong hash.
    corrupt_pin_for: Option<String>,
}

/// Materialise a proposer-output directory; returns the
/// directory and the painter's footprint counts by tag.
fn write_set(root: &Path, opts: &Opts) -> (PathBuf, BTreeMap<String, u64>) {
    let dir = root.join("proposer");
    std::fs::create_dir_all(&dir).unwrap();
    let source = paint_source();
    source.save(&dir.join("source.png")).unwrap();
    let source_sha = sha256_hex(&std::fs::read(dir.join("source.png")).unwrap());

    let mut counts = BTreeMap::new();
    let mut entries: Vec<(String, Img)> = Vec::new();
    // Manifest order is deliberately scrambled: the draft's
    // order must come from depth, never from file order.
    for tag in [
        "irides",
        "topwear",
        "face",
        "back hair",
        "bottomwear",
        "front hair",
    ] {
        let (img, n) = paint_layer(tag);
        counts.insert(tag.to_string(), n);
        entries.push((tag.to_string(), img));
    }
    for (tag, img, _) in &opts.extra {
        entries.push((tag.clone(), img.clone()));
    }
    if let Some(tag) = &opts.duplicate {
        let (img, _) = paint_layer(tag);
        entries.push((tag.clone(), img));
    }

    let mut depth = serde_json::Map::new();
    for tag in ORDER {
        if !opts.omit_depth.contains(&tag.to_string()) {
            depth.insert(tag.to_string(), serde_json::json!(depth_of(tag)));
        }
    }
    for (tag, _, d) in &opts.extra {
        depth.insert(tag.clone(), serde_json::json!(d));
    }
    std::fs::write(
        dir.join("depth.json"),
        serde_json::to_string_pretty(&serde_json::Value::Object(depth)).unwrap(),
    )
    .unwrap();

    let mut layer_json = Vec::new();
    let mut file_no = 0;
    for (tag, img) in &entries {
        file_no += 1;
        let file = format!("layer{file_no:02}.png");
        img.save(&dir.join(&file)).unwrap();
        let mut pin = sha256_hex(&std::fs::read(dir.join(&file)).unwrap());
        if opts.corrupt_pin_for.as_deref() == Some(tag.as_str()) {
            pin = sha256_hex(b"not the layer bytes");
        }
        layer_json.push(serde_json::json!({"tag": tag, "file": file, "sha256": pin}));
    }
    let manifest = serde_json::json!({
        "format": "seethrough/1",
        "source": {"file": "source.png", "sha256": source_sha, "width": W, "height": H},
        "layers": layer_json,
    });
    std::fs::write(
        dir.join("seethrough.json"),
        serde_json::to_string_pretty(&manifest).unwrap(),
    )
    .unwrap();
    (dir, counts)
}

fn import_err(opts: &Opts) -> lumen_layerdecomp::Error {
    let dir = tempfile::tempdir().unwrap();
    let (set, _) = write_set(dir.path(), opts);
    import_seethrough(&set, &dir.path().join("draft")).unwrap_err()
}

#[test]
fn drafts_expected_spec() {
    let dir = tempfile::tempdir().unwrap();
    let (set, counts) = write_set(dir.path(), &Opts::default());
    let out_dir = dir.path().join("draft");
    let spec_path = import_seethrough(&set, &out_dir).expect("import");
    let (spec, _) = Spec::load(&spec_path).unwrap();
    assert!(spec.draft);
    assert_eq!(spec.name, "imported-draft");
    assert_eq!(spec.source.width, W);
    assert_eq!(spec.source.height, H);
    assert_eq!(
        spec.source.sha256,
        sha256_hex(&std::fs::read(set.join("source.png")).unwrap())
    );
    let ids: Vec<&str> = spec.layers.iter().map(|l| l.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "back_hair",
            "bottomwear",
            "topwear",
            "face",
            "front_hair",
            "irides"
        ]
    );
    // Hand counts for the rectilinear layers; the face count is
    // the painter's own (circle, pixel-centre rule).
    assert_eq!(counts["back hair"], 624);
    assert_eq!(counts["bottomwear"], 792);
    assert_eq!(counts["topwear"], 1008);
    assert_eq!(counts["front hair"], 280);
    assert_eq!(counts["irides"], 18);
    for layer in &spec.layers {
        assert_eq!(layer.group, "imported");
        assert_eq!(layer.completion, Completion::None);
        let tag = layer.id.replace('_', " ");
        let expect_class = if ["back hair", "face", "front hair", "irides"].contains(&tag.as_str())
        {
            LayerClass::Identity
        } else {
            LayerClass::Standard
        };
        assert_eq!(layer.class, expect_class, "layer {}", layer.id);
        let mref = layer.footprint_mask.as_ref().unwrap();
        let mask_path = out_dir.join(&mref.path);
        assert_eq!(mref.sha256, sha256_hex(&std::fs::read(&mask_path).unwrap()));
        let mask = Mask::load_gray(&mask_path).unwrap();
        assert_eq!(
            mask.count_nonzero(),
            counts[tag.as_str()],
            "footprint of {}",
            layer.id
        );
    }
    // Pivots are alpha-bounding-box centres (hand-derived).
    let by_id: BTreeMap<&str, &lumen_layerdecomp::spec::LayerSpec> =
        spec.layers.iter().map(|l| (l.id.as_str(), l)).collect();
    assert_eq!(by_id["back_hair"].mesh.pivot, [48.0, 21.0]);
    assert_eq!(by_id["irides"].mesh.pivot, [48.5, 21.5]);
    // Twin drafts are byte-identical (spec and masks).
    let out2 = dir.path().join("draft2");
    let spec2 = import_seethrough(&set, &out2).expect("import twin");
    assert_eq!(
        std::fs::read(&spec_path).unwrap(),
        std::fs::read(&spec2).unwrap()
    );
    for layer in &spec.layers {
        let name = &layer.footprint_mask.as_ref().unwrap().path;
        assert_eq!(
            std::fs::read(out_dir.join(name)).unwrap(),
            std::fs::read(out2.join(name)).unwrap()
        );
    }
}

#[test]
fn compiled_draft_passes_provenance_and_identity_gates() {
    let dir = tempfile::tempdir().unwrap();
    let (set, _) = write_set(dir.path(), &Opts::default());
    let out_dir = dir.path().join("draft");
    let spec_path = import_seethrough(&set, &out_dir).expect("import");
    // Author the draft: clear the flag, place the source still
    // beside the spec under its recorded name.
    std::fs::copy(set.join("source.png"), out_dir.join("source.png")).unwrap();
    let (mut spec, _) = Spec::load(&spec_path).unwrap();
    spec.draft = false;
    let authored = out_dir.join("authored.json");
    std::fs::write(&authored, serde_json::to_string_pretty(&spec).unwrap()).unwrap();
    let pkg = dir.path().join("pkg");
    let report = compile(&authored, &pkg).expect("compile");
    assert!(report.pass, "report: {report:?}");
    assert_eq!(report.source_fidelity.bad, 0);
    assert!(report.source_fidelity.checked > 0);
    assert_eq!(report.recomposite.unclaimed, 0);
    assert_eq!(report.recomposite.exact, report.recomposite.claimed);
    assert_eq!(report.confinement.identity_layer_bad_px, 0);
    assert_eq!(report.confinement.identity_zone_bad_px, 0);
    assert_eq!(report.confinement.route_visible_at_rest, 0);
    assert_eq!(report.mesh_atlas.atlas_mismatch_px, 0);
    // Identity gate, from the report and from the package
    // manifest on disk: proposer-class pixels in identity
    // layers are zero — identity art is source pixels only.
    let by_id: BTreeMap<&str, &lumen_layerdecomp::compile::LayerReport> =
        report.layers.iter().map(|l| (l.id.as_str(), l)).collect();
    for id in ["back_hair", "face", "front_hair", "irides"] {
        assert_eq!(by_id[id].extension_px, 0, "{id} extension");
        assert_eq!(by_id[id].route_px, 0, "{id} route");
        assert!(by_id[id].source_px > 0, "{id} source");
    }
    let manifest = load_manifest(&pkg).expect("manifest");
    for layer in &manifest.layers {
        if layer.class == "identity" {
            assert_eq!(layer.provenance.extension, 0, "{} extension", layer.id);
            assert_eq!(layer.provenance.route, 0, "{} route", layer.id);
        }
    }
}

fn bin_path(name: &str) -> PathBuf {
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
fn cli_import_seethrough_smoke() {
    let dir = tempfile::tempdir().unwrap();
    let (set, _) = write_set(dir.path(), &Opts::default());
    let bin = bin_path("lumen-layerdecomp");
    let out_dir = dir.path().join("draft");
    let run = std::process::Command::new(&bin)
        .arg("import-seethrough")
        .arg(&set)
        .arg(&out_dir)
        .output()
        .unwrap();
    assert_eq!(
        run.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    let stdout = String::from_utf8_lossy(&run.stdout).to_string();
    assert!(stdout.contains("IMPORT PASS"), "stdout: {stdout}");
    // The drafted spec is refused by compile, by name.
    let run = std::process::Command::new(&bin)
        .arg("compile")
        .arg(out_dir.join("draft-spec.json"))
        .arg(dir.path().join("pkg"))
        .output()
        .unwrap();
    assert_eq!(run.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&run.stdout).to_string();
    assert!(stdout.contains("SPEC_IS_DRAFT"), "stdout: {stdout}");
}

#[test]
fn unknown_tag_refused() {
    let (img, _) = paint_layer("tail");
    let err = import_err(&Opts {
        extra: vec![("mecha".to_string(), img, 0.15)],
        ..Default::default()
    });
    assert_eq!(err.name(), "SEETHROUGH_UNKNOWN_TAG");
}

#[test]
fn duplicate_tag_refused() {
    let err = import_err(&Opts {
        duplicate: Some("face".to_string()),
        ..Default::default()
    });
    assert_eq!(err.name(), "SEETHROUGH_DUPLICATE_TAG");
}

#[test]
fn missing_depth_refused() {
    let err = import_err(&Opts {
        omit_depth: vec!["irides".to_string()],
        ..Default::default()
    });
    assert_eq!(err.name(), "SEETHROUGH_DEPTH_MISSING");
}

#[test]
fn empty_layer_refused() {
    let err = import_err(&Opts {
        extra: vec![("tail".to_string(), Img::new(W, H), 0.10)],
        ..Default::default()
    });
    assert_eq!(err.name(), "SEETHROUGH_EMPTY_LAYER");
}

#[test]
fn hash_mismatch_refused() {
    let err = import_err(&Opts {
        corrupt_pin_for: Some("topwear".to_string()),
        ..Default::default()
    });
    assert_eq!(err.name(), "SEETHROUGH_HASH_MISMATCH");
}
