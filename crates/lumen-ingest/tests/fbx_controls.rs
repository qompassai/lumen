//! The FBX control battery (drei-parity census gap 2 rung).
//!
//! Witnesses, per the crate's control discipline:
//!
//! 1. **Authored intent.** The synthetic files below are
//!    built byte-by-byte by this file's own writer; every
//!    number in them is authored, and the expectations are
//!    the authored numbers, not the reader's output echoed
//!    back.
//! 2. **The estate fixture.** `fixtures/fbx/fixture.fbx` is
//!    the estate's own 2,018-byte v7700 fixture (from the
//!    luna10 build tree, cleanroom archive 2026-12-14): a
//!    real writer's output, pinned by exact census counts.
//! 3. **Planted defects.** Corruptions and out-of-scope
//!    constructs, each refused by name with its stable code.

use lumen_ingest::fbx::read_fbx;

// ---------------------------------------------------------------------
// A minimal binary FBX writer (test-side, independent of the reader)
// ---------------------------------------------------------------------

#[derive(Clone)]
enum P {
    I64(i64),
    I32(i32),
    F64(f64),
    Str(String),
    F64s(Vec<f64>),
    F32s(Vec<f32>),
    I32s(Vec<i32>),
    I64s(Vec<i64>),
    /// Verbatim array payload after the type byte (defects).
    RawArray {
        ty: u8,
        payload: Vec<u8>,
    },
}

fn s(v: &str) -> P {
    P::Str(v.to_string())
}

fn prop_len(p: &P) -> usize {
    match p {
        P::I64(_) | P::F64(_) => 9,
        P::I32(_) => 5,
        P::Str(v) => 5 + v.len(),
        P::F64s(v) => 13 + v.len() * 8,
        P::F32s(v) => 13 + v.len() * 4,
        P::I32s(v) => 13 + v.len() * 4,
        P::I64s(v) => 13 + v.len() * 8,
        P::RawArray { payload, .. } => 1 + payload.len(),
    }
}

fn prop_write(p: &P, out: &mut Vec<u8>) {
    match p {
        P::I64(v) => {
            out.push(b'L');
            out.extend_from_slice(&v.to_le_bytes());
        }
        P::I32(v) => {
            out.push(b'I');
            out.extend_from_slice(&v.to_le_bytes());
        }
        P::F64(v) => {
            out.push(b'D');
            out.extend_from_slice(&v.to_le_bytes());
        }
        P::Str(v) => {
            out.push(b'S');
            out.extend_from_slice(&(v.len() as u32).to_le_bytes());
            out.extend_from_slice(v.as_bytes());
        }
        P::F64s(v) => {
            out.push(b'd');
            out.extend_from_slice(&(v.len() as u32).to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&((v.len() * 8) as u32).to_le_bytes());
            for x in v {
                out.extend_from_slice(&x.to_le_bytes());
            }
        }
        P::F32s(v) => {
            out.push(b'f');
            out.extend_from_slice(&(v.len() as u32).to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&((v.len() * 4) as u32).to_le_bytes());
            for x in v {
                out.extend_from_slice(&x.to_le_bytes());
            }
        }
        P::I32s(v) => {
            out.push(b'i');
            out.extend_from_slice(&(v.len() as u32).to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&((v.len() * 4) as u32).to_le_bytes());
            for x in v {
                out.extend_from_slice(&x.to_le_bytes());
            }
        }
        P::I64s(v) => {
            out.push(b'l');
            out.extend_from_slice(&(v.len() as u32).to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&((v.len() * 8) as u32).to_le_bytes());
            for x in v {
                out.extend_from_slice(&x.to_le_bytes());
            }
        }
        P::RawArray { ty, payload } => {
            out.push(*ty);
            out.extend_from_slice(payload);
        }
    }
}

struct Spec {
    name: &'static str,
    props: Vec<P>,
    children: Vec<Spec>,
}

fn spec(name: &'static str, props: Vec<P>, children: Vec<Spec>) -> Spec {
    Spec {
        name,
        props,
        children,
    }
}

fn header_len(wide: bool) -> usize {
    if wide { 25 } else { 13 }
}

fn spec_size(sp: &Spec, wide: bool, bare: bool) -> usize {
    let props: usize = sp.props.iter().map(prop_len).sum();
    let kids: usize = sp.children.iter().map(|c| spec_size(c, wide, bare)).sum();
    // Bare-leaf shape: a childless node omits its terminating
    // null record entirely (the exporter shape the corpus
    // carries); every other node keeps it.
    let sentinel = if bare && sp.children.is_empty() {
        0
    } else {
        header_len(wide)
    };
    header_len(wide) + sp.name.len() + props + kids + sentinel
}

fn emit(sp: &Spec, wide: bool, bare: bool, start: usize, out: &mut Vec<u8>) {
    let end = start + spec_size(sp, wide, bare);
    let props_len: usize = sp.props.iter().map(prop_len).sum();
    if wide {
        out.extend_from_slice(&(end as u64).to_le_bytes());
        out.extend_from_slice(&(sp.props.len() as u64).to_le_bytes());
        out.extend_from_slice(&(props_len as u64).to_le_bytes());
    } else {
        out.extend_from_slice(&(end as u32).to_le_bytes());
        out.extend_from_slice(&(sp.props.len() as u32).to_le_bytes());
        out.extend_from_slice(&(props_len as u32).to_le_bytes());
    }
    out.push(sp.name.len() as u8);
    out.extend_from_slice(sp.name.as_bytes());
    for p in &sp.props {
        prop_write(p, out);
    }
    let mut off = start + header_len(wide) + sp.name.len() + props_len;
    for child in &sp.children {
        emit(child, wide, bare, off, out);
        off += spec_size(child, wide, bare);
    }
    if !(bare && sp.children.is_empty()) {
        out.extend(std::iter::repeat_n(0u8, header_len(wide)));
    }
}

fn file(wide: bool, version: u32, roots: &[Spec]) -> Vec<u8> {
    file_bare(wide, version, roots, false)
}

fn file_bare(wide: bool, version: u32, roots: &[Spec], bare: bool) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"Kaydara FBX Binary  \x00\x1a\x00");
    out.extend_from_slice(&version.to_le_bytes());
    for r in roots {
        let start = out.len();
        emit(r, wide, bare, start, &mut out);
    }
    out.extend(std::iter::repeat_n(0u8, header_len(wide)));
    out
}

fn p70(entries: &[(&str, Vec<P>)]) -> Spec {
    let children = entries
        .iter()
        .map(|(name, values)| {
            let mut props = vec![s(name), s("double"), s(""), s("A")];
            props.extend(values.iter().cloned());
            spec("P", props, vec![])
        })
        .collect();
    spec("Properties70", vec![], children)
}

fn d3(x: f64, y: f64, z: f64) -> Vec<P> {
    vec![P::F64(x), P::F64(y), P::F64(z)]
}

fn obj(id: i64, name: &str, class: &str, kind: &'static str, children: Vec<Spec>) -> Spec {
    spec(
        kind,
        vec![P::I64(id), s(&format!("{name}\u{0}\u{1}{kind}")), s(class)],
        children,
    )
}

/// The authored test scene, in either record width.
/// Root(Null) at origin; Bone(LimbNode) at (0,1,0);
/// Body(Mesh) at (1,0,0) carrying a unit quad, one material,
/// one skin cluster from Bone, and one 2-key curve on the
/// bone's Lcl Translation d|Y.
fn authored_scene(wide: bool) -> Vec<u8> {
    authored_scene_bare(wide, false)
}

fn authored_scene_bare(wide: bool, bare: bool) -> Vec<u8> {
    let version = if wide { 7500 } else { 7400 };
    let ident: Vec<f64> = vec![
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ];
    let quad = spec(
        "Geometry",
        vec![P::I64(200), s("Quad\u{0}\u{1}Geometry"), s("Mesh")],
        vec![
            spec(
                "Vertices",
                vec![P::F64s(vec![
                    0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0,
                ])],
                vec![],
            ),
            spec(
                "PolygonVertexIndex",
                vec![P::I32s(vec![0, 1, 2, -4])],
                vec![],
            ),
            spec(
                "LayerElementNormal",
                vec![],
                vec![
                    spec("MappingInformationType", vec![s("ByPolygonVertex")], vec![]),
                    spec("ReferenceInformationType", vec![s("Direct")], vec![]),
                    spec(
                        "Normals",
                        vec![P::F64s(vec![
                            0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0,
                        ])],
                        vec![],
                    ),
                ],
            ),
            spec(
                "LayerElementUV",
                vec![],
                vec![
                    spec("MappingInformationType", vec![s("ByPolygonVertex")], vec![]),
                    spec("ReferenceInformationType", vec![s("IndexToDirect")], vec![]),
                    spec(
                        "UV",
                        vec![P::F64s(vec![0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0])],
                        vec![],
                    ),
                    spec("UVIndex", vec![P::I32s(vec![0, 1, 2, 3])], vec![]),
                ],
            ),
            spec(
                "LayerElementMaterial",
                vec![],
                vec![
                    spec("MappingInformationType", vec![s("AllSame")], vec![]),
                    spec("ReferenceInformationType", vec![s("Direct")], vec![]),
                    spec("Materials", vec![P::I32s(vec![0])], vec![]),
                ],
            ),
        ],
    );
    let objects = spec(
        "Objects",
        vec![],
        vec![
            obj(
                100,
                "Root",
                "Null",
                "Model",
                vec![p70(&[("Lcl Translation", d3(0.0, 0.0, 0.0))])],
            ),
            obj(
                101,
                "Bone",
                "LimbNode",
                "Model",
                vec![p70(&[("Lcl Translation", d3(0.0, 1.0, 0.0))])],
            ),
            obj(
                102,
                "Body",
                "Mesh",
                "Model",
                vec![p70(&[("Lcl Translation", d3(1.0, 0.0, 0.0))])],
            ),
            quad,
            obj(
                300,
                "Skin",
                "",
                "Material",
                vec![p70(&[("DiffuseColor", d3(0.5, 0.25, 0.125))])],
            ),
            obj(400, "", "Skin", "Deformer", vec![]),
            obj(
                401,
                "",
                "Cluster",
                "Deformer",
                vec![
                    spec("Indexes", vec![P::I32s(vec![0, 2])], vec![]),
                    spec("Weights", vec![P::F64s(vec![0.75, 0.25])], vec![]),
                    spec("Transform", vec![P::F64s(ident.clone())], vec![]),
                    spec("TransformLink", vec![P::F64s(ident)], vec![]),
                ],
            ),
            obj(500, "Take", "", "AnimationStack", vec![]),
            obj(501, "Layer", "", "AnimationLayer", vec![]),
            obj(502, "", "", "AnimationCurveNode", vec![]),
            obj(
                503,
                "",
                "",
                "AnimationCurve",
                vec![
                    spec("KeyTime", vec![P::I64s(vec![0, 46_186_158_000])], vec![]),
                    spec("KeyValueFloat", vec![P::F32s(vec![0.0, 2.5])], vec![]),
                ],
            ),
        ],
    );
    let oo = |src: i64, dst: i64| spec("C", vec![s("OO"), P::I64(src), P::I64(dst)], vec![]);
    let op = |src: i64, dst: i64, prop: &str| {
        spec(
            "C",
            vec![s("OP"), P::I64(src), P::I64(dst), s(prop)],
            vec![],
        )
    };
    let connections = spec(
        "Connections",
        vec![],
        vec![
            oo(101, 100),
            oo(102, 100),
            oo(200, 102),
            oo(300, 102),
            // Exporter shape carried by the corpus (sasha):
            // the skin is also attached to the scene root
            // ahead of its geometry link; the geometry link
            // must still win.
            oo(400, 0),
            oo(400, 200),
            oo(401, 400),
            oo(101, 401),
            oo(501, 500),
            oo(502, 501),
            op(502, 101, "Lcl Translation"),
            op(503, 502, "d|Y"),
        ],
    );
    let global = spec(
        "GlobalSettings",
        vec![],
        vec![p70(&[
            ("UpAxis", vec![P::I32(1)]),
            ("UnitScaleFactor", vec![P::F64(100.0)]),
        ])],
    );
    file_bare(wide, version, &[global, objects, connections], bare)
}

fn assert_scene(bytes: &[u8], version: u32) {
    let read = read_fbx(bytes).expect("authored scene must parse");
    let scene = &read.scene;
    assert_eq!(scene.version, version);
    assert_eq!(scene.up_axis, Some(1));
    assert_eq!(scene.unit_scale_factor, Some(100.0));
    // Nodes
    assert_eq!(scene.nodes.len(), 3);
    let root = &scene.nodes[0];
    let bone = &scene.nodes[1];
    let body = &scene.nodes[2];
    assert_eq!(root.name, "Root");
    assert_eq!(root.parent, None);
    assert_eq!(bone.name, "Bone");
    assert_eq!(bone.class, "LimbNode");
    assert_eq!(bone.parent, Some(0));
    assert_eq!(bone.rest_world_position, [0.0, 1.0, 0.0]);
    assert_eq!(body.name, "Body");
    assert_eq!(body.parent, Some(0));
    assert_eq!(body.rest_world_position, [1.0, 0.0, 0.0]);
    assert_eq!(body.geometry, Some(0));
    assert_eq!(body.materials, vec![0]);
    // Geometry
    let geo = &scene.geometries[0];
    assert_eq!(geo.vertices.len(), 4);
    assert_eq!(geo.polygons, 1);
    assert_eq!(geo.indices, vec![[0, 1, 2], [0, 2, 3]]);
    let normals = geo.corner_normals.as_ref().expect("normals carried");
    assert_eq!(normals.len(), 6);
    assert!(normals.iter().all(|n| *n == [0.0, 0.0, 1.0]));
    let uvs = geo.corner_uvs.as_ref().expect("uvs carried");
    assert_eq!(
        uvs,
        &vec![
            [0.0, 0.0],
            [1.0, 0.0],
            [1.0, 1.0],
            [0.0, 0.0],
            [1.0, 1.0],
            [0.0, 1.0]
        ]
    );
    assert_eq!(geo.triangle_materials, Some(vec![0, 0]));
    // Material
    assert_eq!(scene.materials.len(), 1);
    assert_eq!(scene.materials[0].name, "Skin");
    assert_eq!(scene.materials[0].diffuse, Some([0.5, 0.25, 0.125]));
    // Skin
    assert_eq!(scene.skins.len(), 1);
    assert_eq!(scene.skins[0].geometry, 0);
    let cluster = &scene.skins[0].clusters[0];
    assert_eq!(cluster.bone, Some(1));
    assert_eq!(cluster.indexes, vec![0, 2]);
    assert_eq!(cluster.weights, vec![0.75, 0.25]);
    // Animation
    assert_eq!(scene.animations.len(), 1);
    let curve = &scene.animations[0].layers[0].curves[0];
    assert_eq!(curve.target, Some(1));
    assert_eq!(curve.property, "Lcl Translation");
    assert_eq!(curve.component, "d|Y");
    assert_eq!(curve.times, vec![0, 46_186_158_000]);
    assert_eq!(curve.values, vec![0.0, 2.5]);
    // Census + record
    let census = &read.census;
    assert_eq!(census.models, 3);
    assert_eq!(census.geometries, 1);
    assert_eq!(census.materials, 1);
    assert_eq!(census.skins, 1);
    assert_eq!(census.clusters, 1);
    assert_eq!(census.animation_stacks, 1);
    assert_eq!(census.animation_curves, 1);
    assert_eq!(census.animation_keys, 2);
    let record = census.to_value();
    assert_eq!(record["format"], "lumen-ingest-fbx-record/1");
    assert_eq!(record["meshes"][0]["triangles"], 2);
    assert_eq!(
        record["meshes"][0]["bbox_min"],
        serde_json::json!([0.0, 0.0, 0.0])
    );
    assert_eq!(
        record["meshes"][0]["bbox_max"],
        serde_json::json!([1.0, 1.0, 0.0])
    );
    assert_eq!(
        record["meshes"][0]["centroid"],
        serde_json::json!([0.5, 0.5, 0.0])
    );
    // Twin run: byte-identical record, structurally equal scene.
    let again = read_fbx(bytes).expect("second read");
    assert_eq!(read, again);
    assert_eq!(
        record.to_string(),
        again.census.to_value().to_string(),
        "twin-run record must be byte-identical"
    );
}

#[test]
fn authored_scene_v7400() {
    assert_scene(&authored_scene(false), 7400);
}

#[test]
fn authored_scene_v7500() {
    assert_scene(&authored_scene(true), 7500);
}

#[test]
fn authored_scene_bare_leaves_v7400() {
    // Regression: real exporters omit the terminating null
    // record on childless nodes (every corpus file carries
    // this shape; the first differential round refused all
    // seven real files on it). The bare-leaf encoding of the
    // same authored scene must extract identically.
    assert_scene(&authored_scene_bare(false, true), 7400);
}

#[test]
fn authored_scene_bare_leaves_v7500() {
    assert_scene(&authored_scene_bare(true, true), 7500);
}

#[test]
fn estate_fixture_v7700() {
    let bytes = include_bytes!("fixtures/fbx/fixture.fbx");
    let read = read_fbx(bytes).expect("the estate fixture must parse");
    assert_eq!(read.scene.version, 7700);
    // Exact counts pinned from the fixture's own census
    // (cross-checked against the Blender oracle in the lane
    // differential; see the lane record).
    assert_eq!(read.census.models, FIXTURE_MODELS);
    assert_eq!(read.census.geometries, FIXTURE_GEOMETRIES);
    assert_eq!(read.census.clusters, FIXTURE_CLUSTERS);
}

// Pinned by the lane after the first fixture read.
const FIXTURE_MODELS: usize = 2;
const FIXTURE_GEOMETRIES: usize = 1;
const FIXTURE_CLUSTERS: usize = 0;

#[test]
fn refuses_bad_magic() {
    let mut bytes = authored_scene(false);
    bytes[0] = b'X';
    let err = read_fbx(&bytes).expect_err("bad magic must refuse");
    assert_eq!(err.code(), "LMN-ING-FBX-FORMAT");
}

#[test]
fn refuses_ascii() {
    let bytes = b"; FBX 7.4.0 project file\n; ----\n";
    let err = read_fbx(bytes).expect_err("ASCII must refuse");
    assert_eq!(err.code(), "LMN-ING-FBX-UNSUPPORTED");
}

#[test]
fn refuses_version_6100() {
    let mut bytes = authored_scene(false);
    bytes[23..27].copy_from_slice(&6100u32.to_le_bytes());
    let err = read_fbx(&bytes).expect_err("v6100 must refuse");
    assert_eq!(err.code(), "LMN-ING-FBX-UNSUPPORTED");
}

#[test]
fn refuses_truncated() {
    let bytes = authored_scene(false);
    let half = &bytes[..bytes.len() / 2];
    let err = read_fbx(half).expect_err("truncation must refuse");
    assert_eq!(err.code(), "LMN-ING-FBX-FORMAT");
}

#[test]
fn refuses_array_length_bomb() {
    // A Vertices array header claiming 2^28+1 elements.
    let mut payload = Vec::new();
    payload.extend_from_slice(&268_435_457u32.to_le_bytes());
    payload.extend_from_slice(&0u32.to_le_bytes());
    payload.extend_from_slice(&0u32.to_le_bytes());
    let objects = spec(
        "Objects",
        vec![],
        vec![spec(
            "Geometry",
            vec![P::I64(200), s("G\u{0}\u{1}Geometry"), s("Mesh")],
            vec![spec(
                "Vertices",
                vec![P::RawArray { ty: b'd', payload }],
                vec![],
            )],
        )],
    );
    let bytes = file(false, 7400, &[objects]);
    let err = read_fbx(&bytes).expect_err("array bomb must refuse");
    assert_eq!(err.code(), "LMN-ING-FBX-FORMAT");
}

#[test]
fn refuses_corrupt_zlib_array() {
    let mut payload = Vec::new();
    payload.extend_from_slice(&4u32.to_le_bytes()); // 4 elements
    payload.extend_from_slice(&1u32.to_le_bytes()); // encoding 1 (zlib)
    payload.extend_from_slice(&5u32.to_le_bytes()); // compressed length
    payload.extend_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF, 0x00]); // not zlib
    let objects = spec(
        "Objects",
        vec![],
        vec![spec(
            "Geometry",
            vec![P::I64(200), s("G\u{0}\u{1}Geometry"), s("Mesh")],
            vec![spec(
                "Vertices",
                vec![P::RawArray { ty: b'd', payload }],
                vec![],
            )],
        )],
    );
    let bytes = file(false, 7400, &[objects]);
    let err = read_fbx(&bytes).expect_err("corrupt zlib must refuse");
    assert_eq!(err.code(), "LMN-ING-FBX-FORMAT");
}

#[test]
fn refuses_spheric_rotation_order() {
    let objects = spec(
        "Objects",
        vec![],
        vec![obj(
            100,
            "M",
            "Null",
            "Model",
            vec![p70(&[("RotationOrder", vec![P::I32(6)])])],
        )],
    );
    let bytes = file(false, 7400, &[objects]);
    let err = read_fbx(&bytes).expect_err("spheric order must refuse");
    assert_eq!(err.code(), "LMN-ING-FBX-UNSUPPORTED");
}
