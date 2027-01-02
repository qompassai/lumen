//! The lenient loader: mirror shapes for the model JSON
//! that deserialize without validation, converted into the
//! editor's [`Document`] with the format's defaults resolved
//! exactly as `lumen_rig_core::validate` resolves them
//! (part/mesh opacity 1.0, blend mode normal, draw order 0,
//! rendered true, no clipping masks, gravity [0, -9.8],
//! wind [0, 0], turbulence 0.0).
//!
//! What leniency means here, precisely: cross-references,
//! ranges, and lattice completeness are unchecked (those
//! are states a work-in-progress document may be in, and
//! [`Document::freeze`] reports them with rig-core's own
//! codes). Shape errors — unknown fields, wrong types, a
//! wrong format header, an unknown blend mode — refuse
//! here, because they are format errors, not states. This
//! mirrors rig-core's own raw layer field-for-field; the
//! mirror exists because rig-core's raw layer is
//! crate-private and its validated types are Serialize-only
//! by design.

use crate::EditorError;
use lumen_rig_core::{
    Anchor, AnchorKind, BlendMode, CombinedParameter, CombinedTerm, Deformer, FORMAT_VERSION,
    Lattice, Mesh, MeshForm, Parameter, Part, Particle, PhysicsGroup, PhysicsInput, PhysicsOutput,
    RotationDeformer, RotationForm, ScalarParameter, Strand, Texture, WarpDeformer, WarpForm,
};
use serde::Deserialize;

use crate::Document;

/// Loads `text` leniently into a document. See the module
/// docs for what is and is not checked.
pub fn load_lenient(text: &str) -> Result<Document, EditorError> {
    let mirror: MirrorModel = serde_json::from_str(text)
        .map_err(|e| EditorError::new("model_format", format!("model JSON does not parse: {e}")))?;
    if mirror.format != "lumen-rig-model" {
        return Err(EditorError::new(
            "model_format",
            format!("format id {:?} is not \"lumen-rig-model\"", mirror.format),
        ));
    }
    if mirror.format_version != FORMAT_VERSION {
        return Err(EditorError::new(
            "model_format",
            format!(
                "format_version {} is not {}",
                mirror.format_version, FORMAT_VERSION
            ),
        ));
    }
    Ok(Document {
        id: mirror.id,
        generator: mirror.generator,
        parameters: mirror
            .parameters
            .into_iter()
            .map(convert_parameter)
            .collect(),
        parts: mirror.parts.into_iter().map(convert_part).collect(),
        textures: mirror.textures.into_iter().map(convert_texture).collect(),
        deformers: mirror.deformers.into_iter().map(convert_deformer).collect(),
        meshes: mirror
            .meshes
            .into_iter()
            .map(convert_mesh)
            .collect::<Result<Vec<_>, _>>()?,
        physics: mirror
            .physics
            .into_iter()
            .map(convert_physics_group)
            .collect(),
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MirrorModel {
    format: String,
    format_version: u32,
    id: String,
    generator: Option<String>,
    parameters: Vec<MirrorParameter>,
    parts: Vec<MirrorPart>,
    textures: Vec<MirrorTexture>,
    deformers: Vec<MirrorDeformer>,
    meshes: Vec<MirrorMesh>,
    physics: Vec<MirrorPhysicsGroup>,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum MirrorParameter {
    Scalar {
        id: String,
        min: f32,
        max: f32,
        default: f32,
    },
    Combined {
        id: String,
        min: f32,
        max: f32,
        terms: Vec<MirrorCombinedTerm>,
        offset: f32,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MirrorCombinedTerm {
    parameter: String,
    weight: f32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MirrorPart {
    id: String,
    parent: Option<String>,
    opacity: Option<f32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MirrorTexture {
    id: String,
    source: String,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum MirrorDeformer {
    Rotation {
        id: String,
        parent: Option<String>,
        origin: [f32; 2],
        base_angle_degrees: f32,
        keyforms: Option<MirrorLattice<MirrorRotationForm>>,
    },
    Warp {
        id: String,
        parent: Option<String>,
        columns: u32,
        rows: u32,
        rest_positions: Vec<[f32; 2]>,
        keyforms: Option<MirrorLattice<MirrorWarpForm>>,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MirrorLattice<F> {
    axes: Vec<String>,
    keys: Vec<Vec<f32>>,
    forms: Vec<F>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MirrorRotationForm {
    at: Vec<u32>,
    angle_degrees: f32,
    scale: [f32; 2],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MirrorWarpForm {
    at: Vec<u32>,
    positions: Vec<[f32; 2]>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MirrorMeshForm {
    at: Vec<u32>,
    vertices: Vec<[f32; 2]>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MirrorMesh {
    id: String,
    part: String,
    texture: String,
    deformer: Option<String>,
    vertices: Vec<[f32; 2]>,
    uvs: Vec<[f32; 2]>,
    indices: Vec<u32>,
    opacity: Option<f32>,
    blend_mode: Option<String>,
    draw_order: Option<i32>,
    rendered: Option<bool>,
    clipping_mask_ids: Option<Vec<String>>,
    keyforms: Option<MirrorLattice<MirrorMeshForm>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MirrorPhysicsGroup {
    id: String,
    gravity: Option<[f32; 2]>,
    wind: Option<[f32; 2]>,
    turbulence_amplitude: Option<f32>,
    inputs: Vec<MirrorPhysicsInput>,
    strands: Vec<MirrorStrand>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MirrorPhysicsInput {
    parameter: String,
    scale_degrees: f32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MirrorStrand {
    id: String,
    anchor: MirrorAnchor,
    particles: Vec<MirrorParticle>,
    output: Option<MirrorPhysicsOutput>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MirrorAnchor {
    kind: MirrorAnchorKind,
    id: String,
    offset: [f32; 2],
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum MirrorAnchorKind {
    Deformer,
    Mesh,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MirrorParticle {
    length: f32,
    radius: f32,
    mobility: f32,
    delay: f32,
    damping: f32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MirrorPhysicsOutput {
    parameter: String,
    scale: f32,
    offset: f32,
}

fn convert_parameter(parameter: MirrorParameter) -> Parameter {
    match parameter {
        MirrorParameter::Scalar {
            id,
            min,
            max,
            default,
        } => Parameter::Scalar(ScalarParameter {
            id,
            min,
            max,
            default,
        }),
        MirrorParameter::Combined {
            id,
            min,
            max,
            terms,
            offset,
        } => Parameter::Combined(CombinedParameter {
            id,
            min,
            max,
            terms: terms
                .into_iter()
                .map(|term| CombinedTerm {
                    parameter: term.parameter,
                    weight: term.weight,
                })
                .collect(),
            offset,
        }),
    }
}

fn convert_part(part: MirrorPart) -> Part {
    Part {
        id: part.id,
        parent: part.parent,
        opacity: part.opacity.unwrap_or(1.0),
        translation_keyforms: None,
    }
}

fn convert_texture(texture: MirrorTexture) -> Texture {
    Texture {
        id: texture.id,
        source: texture.source,
    }
}

fn convert_lattice<F, G>(lattice: MirrorLattice<F>, convert_form: impl Fn(F) -> G) -> Lattice<G> {
    Lattice {
        axes: lattice.axes,
        keys: lattice.keys,
        forms: lattice.forms.into_iter().map(convert_form).collect(),
    }
}

fn convert_deformer(deformer: MirrorDeformer) -> Deformer {
    match deformer {
        MirrorDeformer::Rotation {
            id,
            parent,
            origin,
            base_angle_degrees,
            keyforms,
        } => Deformer::Rotation(RotationDeformer {
            id,
            parent,
            origin,
            base_angle_degrees,
            keyforms: keyforms.map(|lattice| {
                convert_lattice(lattice, |form| RotationForm {
                    at: form.at,
                    angle_degrees: form.angle_degrees,
                    scale: form.scale,
                })
            }),
        }),
        MirrorDeformer::Warp {
            id,
            parent,
            columns,
            rows,
            rest_positions,
            keyforms,
        } => Deformer::Warp(WarpDeformer {
            id,
            parent,
            columns,
            rows,
            rest_positions,
            keyforms: keyforms.map(|lattice| {
                convert_lattice(lattice, |form| WarpForm {
                    at: form.at,
                    positions: form.positions,
                })
            }),
        }),
    }
}

fn convert_mesh(mesh: MirrorMesh) -> Result<Mesh, EditorError> {
    let blend_mode = match &mesh.blend_mode {
        None => BlendMode::Normal,
        Some(text) => BlendMode::from_format_str(text).ok_or_else(|| {
            // rig-core reports this as LRF-405; the lenient
            // loader keeps the format's own code so a refusal
            // reads the same on both load paths.
            EditorError::new(
                "LRF-405",
                format!("mesh {:?}: unsupported blend mode {text:?}", mesh.id),
            )
        })?,
    };
    Ok(Mesh {
        id: mesh.id,
        part: mesh.part,
        texture: mesh.texture,
        deformer: mesh.deformer,
        vertices: mesh.vertices,
        uvs: mesh.uvs,
        indices: mesh.indices,
        opacity: mesh.opacity.unwrap_or(1.0),
        blend_mode,
        draw_order: mesh.draw_order.unwrap_or(0),
        rendered: mesh.rendered.unwrap_or(true),
        clipping_mask_ids: mesh.clipping_mask_ids.unwrap_or_default(),
        keyforms: mesh.keyforms.map(|lattice| {
            convert_lattice(lattice, |form| MeshForm {
                at: form.at,
                vertices: form.vertices,
            })
        }),
    })
}

fn convert_physics_group(group: MirrorPhysicsGroup) -> PhysicsGroup {
    PhysicsGroup {
        id: group.id,
        gravity: group.gravity.unwrap_or([0.0, -9.8]),
        wind: group.wind.unwrap_or([0.0, 0.0]),
        turbulence_amplitude: group.turbulence_amplitude.unwrap_or(0.0),
        inputs: group
            .inputs
            .into_iter()
            .map(|input| PhysicsInput {
                parameter: input.parameter,
                scale_degrees: input.scale_degrees,
            })
            .collect(),
        strands: group.strands.into_iter().map(convert_strand).collect(),
    }
}

fn convert_strand(strand: MirrorStrand) -> Strand {
    Strand {
        id: strand.id,
        anchor: Anchor {
            kind: match strand.anchor.kind {
                MirrorAnchorKind::Deformer => AnchorKind::Deformer,
                MirrorAnchorKind::Mesh => AnchorKind::Mesh,
            },
            id: strand.anchor.id,
            offset: strand.anchor.offset,
        },
        particles: strand
            .particles
            .into_iter()
            .map(|particle| Particle {
                length: particle.length,
                radius: particle.radius,
                mobility: particle.mobility,
                delay: particle.delay,
                damping: particle.damping,
            })
            .collect(),
        output: strand.output.map(|output| PhysicsOutput {
            parameter: output.parameter,
            scale: output.scale,
            offset: output.offset,
        }),
    }
}

/// Parses one parameter from its JSON text (the shape the
/// format writes), resolving it to the validated element
/// type. The Slint surface's element-JSON path: what a user
/// types is exactly what code authors write.
///
/// # Errors
/// Returns `model_format` for shape errors.
pub fn parameter_from_json(text: &str) -> Result<Parameter, EditorError> {
    let mirror: MirrorParameter = serde_json::from_str(text).map_err(|e| {
        EditorError::new(
            "model_format",
            format!("parameter JSON does not parse: {e}"),
        )
    })?;
    Ok(convert_parameter(mirror))
}

/// Parses one part from its JSON text; the opacity default
/// resolves as the validator resolves it.
///
/// # Errors
/// Returns `model_format` for shape errors.
pub fn part_from_json(text: &str) -> Result<Part, EditorError> {
    let mirror: MirrorPart = serde_json::from_str(text)
        .map_err(|e| EditorError::new("model_format", format!("part JSON does not parse: {e}")))?;
    Ok(convert_part(mirror))
}

/// Parses one texture from its JSON text.
///
/// # Errors
/// Returns `model_format` for shape errors.
pub fn texture_from_json(text: &str) -> Result<Texture, EditorError> {
    let mirror: MirrorTexture = serde_json::from_str(text).map_err(|e| {
        EditorError::new("model_format", format!("texture JSON does not parse: {e}"))
    })?;
    Ok(convert_texture(mirror))
}

/// Parses one deformer from its JSON text.
///
/// # Errors
/// Returns `model_format` for shape errors.
pub fn deformer_from_json(text: &str) -> Result<Deformer, EditorError> {
    let mirror: MirrorDeformer = serde_json::from_str(text).map_err(|e| {
        EditorError::new("model_format", format!("deformer JSON does not parse: {e}"))
    })?;
    Ok(convert_deformer(mirror))
}

/// Parses one mesh from its JSON text; the mesh defaults
/// resolve as the validator resolves them.
///
/// # Errors
/// Returns `model_format` for shape errors and `LRF-405`
/// for an unknown blend mode.
pub fn mesh_from_json(text: &str) -> Result<Mesh, EditorError> {
    let mirror: MirrorMesh = serde_json::from_str(text)
        .map_err(|e| EditorError::new("model_format", format!("mesh JSON does not parse: {e}")))?;
    convert_mesh(mirror)
}

/// Parses one physics group from its JSON text; the group
/// defaults resolve as the validator resolves them.
///
/// # Errors
/// Returns `model_format` for shape errors.
pub fn physics_group_from_json(text: &str) -> Result<PhysicsGroup, EditorError> {
    let mirror: MirrorPhysicsGroup = serde_json::from_str(text).map_err(|e| {
        EditorError::new(
            "model_format",
            format!("physics group JSON does not parse: {e}"),
        )
    })?;
    Ok(convert_physics_group(mirror))
}
