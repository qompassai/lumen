//! The estate flat-rig spec form: the JSON shape fathom's
//! writer consumes (canvas, parts, parameters, art-mesh
//! drawables with per-keyform geometry, parameter bindings,
//! draw-order groups, and physics / motion / expression
//! companions), parsed and validated by the same rules, and
//! the extraction of that form back out of a loaded flat
//! model. This is the editing surface: author or modify a
//! rig here, then emit it with `write`.
//!
//! A spec naming deformers is refused by name — never
//! silently dropped (see the crate docs for the evidence
//! boundary).

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::moc3::{
    ART_MESH_KEYFORMS_MAX, DRAWABLE_MASKS_MAX, DRAWABLES_MAX, ID_SLOT_BYTES, KEYFORM_POSITIONS_MAX,
    PARAMETERS_MAX, PARTS_MAX, POSITION_INDICES_MAX, UV_VALUES_MAX,
};
use crate::{Live2dResult, ModelSet, malformed, unsupported};

/// The spec's canvas.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CanvasSpec {
    /// Pixels per model unit.
    pub pixels_per_unit: f32,
    /// Canvas width in pixels.
    pub width: f32,
    /// Canvas height in pixels.
    pub height: f32,
}

/// One part in the spec.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PartSpec {
    /// The part's ID.
    pub id: String,
    /// Parent part index, or −1 for a root part.
    pub parent: i32,
}

/// One parameter in the spec.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParameterSpec {
    /// The parameter's ID.
    pub id: String,
    /// Minimum value.
    pub min: f32,
    /// Maximum value.
    pub max: f32,
    /// Default value, inside [min, max].
    pub default: f32,
}

/// One keyform in the spec.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeyformSpec {
    /// Vertex positions, (x, y) pairs — exactly the
    /// drawable's UV count of values.
    pub positions: Vec<f32>,
    /// The keyform's opacity.
    pub opacity: f32,
    /// The keyform's draw order.
    pub draw_order: f32,
}

/// One drawable in the spec.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DrawableSpec {
    /// The drawable's ID.
    pub id: String,
    /// Parent part index, or −1.
    pub part: i32,
    /// Texture index into the spec's texture list.
    pub texture: i32,
    /// The drawable flags byte (0–255).
    pub flags: i32,
    /// UV pairs in vertex order.
    pub uvs: Vec<f32>,
    /// Triangle indices into the drawable's vertices.
    pub indices: Vec<i32>,
    /// Clipping-mask drawable indices (−1 = no-mask
    /// sentinel); may be omitted.
    #[serde(default)]
    pub masks: Vec<i32>,
    /// The drawable's keyforms, in binding-product order
    /// (the first-listed bound parameter's key index
    /// varying slowest).
    pub keyforms: Vec<KeyformSpec>,
}

/// One binding in the spec: a parameter driving a drawable
/// at the given key values.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BindingSpec {
    /// The driving parameter's index.
    pub parameter: i32,
    /// The driven drawable's index.
    pub drawable: i32,
    /// The parameter values at which keyforms sit:
    /// strictly increasing, inside the parameter's range.
    pub keys: Vec<f32>,
}

/// One object of a draw-order group in the spec.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DrawOrderObjectSpec {
    /// "drawable" or "part".
    #[serde(rename = "type")]
    pub kind: String,
    /// The object's index in its own list.
    pub index: i32,
}

/// One draw-order group in the spec.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DrawOrderGroupSpec {
    /// The group's minimum draw order.
    pub min: i32,
    /// The group's maximum draw order.
    pub max: i32,
    /// The ordered objects.
    pub objects: Vec<DrawOrderObjectSpec>,
}

/// The spec's parameter groups (model3 EyeBlink / LipSync).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroupsSpec {
    /// Parameter IDs in the EyeBlink group.
    #[serde(default)]
    pub eye_blink: Vec<String>,
    /// Parameter IDs in the LipSync group.
    #[serde(default)]
    pub lip_sync: Vec<String>,
}

/// One motion or expression companion in the spec.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompanionSpec {
    /// The motion group (motions only; "Idle" when absent).
    #[serde(default)]
    pub group: Option<String>,
    /// The companion's name.
    pub name: String,
    /// The companion's file name.
    pub file: String,
    /// The companion document (a JSON object).
    pub document: Value,
}

/// A flat-rig spec: the editing form of one model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spec {
    /// The model name (also the emitted files' stem).
    pub name: String,
    /// The canvas.
    pub canvas: CanvasSpec,
    /// Texture paths, relative to the model directory.
    #[serde(default)]
    pub textures: Vec<String>,
    /// Parts (at least one).
    pub parts: Vec<PartSpec>,
    /// Parameters.
    #[serde(default)]
    pub parameters: Vec<ParameterSpec>,
    /// Drawables (at least one).
    pub drawables: Vec<DrawableSpec>,
    /// Bindings.
    #[serde(default)]
    pub bindings: Vec<BindingSpec>,
    /// Draw-order groups.
    #[serde(default)]
    pub draw_order_groups: Vec<DrawOrderGroupSpec>,
    /// Parameter groups.
    #[serde(default)]
    pub groups: GroupsSpec,
    /// The physics3 document, carried verbatim.
    #[serde(default)]
    pub physics: Option<Value>,
    /// Motion companions.
    #[serde(default)]
    pub motions: Vec<CompanionSpec>,
    /// Expression companions.
    #[serde(default)]
    pub expressions: Vec<CompanionSpec>,
    /// Refusal probe: a spec carrying a non-empty
    /// deformers list is refused by name (see `validate`).
    #[serde(default)]
    pub deformers: Option<Vec<Value>>,
}

/// An ID as the format's 64-byte slots carry it: printable
/// ASCII, 1–63 bytes.
fn check_id(id: &str, what: &str) -> Live2dResult<()> {
    if id.is_empty()
        || id.len() >= ID_SLOT_BYTES
        || !id.bytes().all(|byte| (0x20..=0x7E).contains(&byte))
    {
        return Err(malformed(format!(
            "{what} ID '{id}' does not fit a moc3 ID slot (printable ASCII, 1–63 bytes)"
        )));
    }
    Ok(())
}

fn check_unique(ids: &[String], what: &str) -> Live2dResult<()> {
    let mut seen = std::collections::BTreeSet::new();
    for id in ids {
        if !seen.insert(id) {
            return Err(malformed(format!("{what} ID '{id}' is duplicated")));
        }
    }
    Ok(())
}

/// A plain file name: no path separators, no leading dot,
/// bounded length.
fn check_file_name(name: &str, what: &str) -> Live2dResult<()> {
    if name.is_empty()
        || name.len() > 128
        || name.starts_with('.')
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
    {
        return Err(malformed(format!(
            "{what} '{name}' is not a plain file name ([A-Za-z0-9._-], no leading dot)"
        )));
    }
    Ok(())
}

/// The evenly spaced key set for a keyless binary: the
/// named estate convention for evaluating (and extracting)
/// a model whose moc3 carries no key sections. Exact for
/// specs whose keys are evenly spaced.
pub(crate) fn even_keys(min: f32, max: f32, default: f32, key_count: usize) -> Vec<f32> {
    if key_count == 0 {
        return Vec::new();
    }
    if key_count == 1 {
        return vec![default.clamp(min, max)];
    }
    (0..key_count)
        .map(|index| min + (max - min) * index as f32 / (key_count - 1) as f32)
        .collect()
}

impl Spec {
    /// Parses a spec from its JSON document.
    pub fn parse(document: &Value) -> Live2dResult<Spec> {
        let spec: Spec = serde_json::from_value(document.clone()).map_err(|error| {
            malformed(format!("spec does not match the flat-rig form: {error}"))
        })?;
        spec.validate()?;
        Ok(spec)
    }

    /// The spec as a JSON document.
    pub fn to_document(&self) -> Value {
        serde_json::to_value(self).expect("a spec serializes")
    }

    /// Validates the spec by the writer's rules (closed
    /// vocabularies, named refusals). Emission assumes a
    /// validated spec.
    pub fn validate(&self) -> Live2dResult<()> {
        if let Some(deformers) = &self.deformers
            && !deformers.is_empty()
        {
            return Err(unsupported(
                "spec names deformers; the moc3 deformer keyform data sections are not \
                 covered by the recovered format evidence, so the writer refuses \
                 deformers rather than writing a rig a runtime cannot pose",
            ));
        }
        check_file_name(&self.name, "spec name")?;
        if self.canvas.pixels_per_unit <= 0.0
            || !self.canvas.pixels_per_unit.is_finite()
            || self.canvas.width <= 0.0
            || !self.canvas.width.is_finite()
            || self.canvas.height <= 0.0
            || !self.canvas.height.is_finite()
        {
            return Err(malformed(
                "canvas pixels_per_unit, width, and height must be positive and finite",
            ));
        }
        for (index, path) in self.textures.iter().enumerate() {
            if path.is_empty()
                || path.starts_with('/')
                || path.split('/').any(|part| part == ".." || part.is_empty())
            {
                return Err(malformed(format!(
                    "spec textures[{index}] '{path}' is not a plain relative texture path"
                )));
            }
        }
        // Parts.
        if self.parts.is_empty() {
            return Err(malformed("spec must name at least one part"));
        }
        if self.parts.len() > PARTS_MAX {
            return Err(malformed(format!(
                "spec names {} parts, over the bound ({PARTS_MAX})",
                self.parts.len()
            )));
        }
        for (index, part) in self.parts.iter().enumerate() {
            check_id(&part.id, "part")?;
            if part.parent < -1
                || (part.parent >= 0
                    && (part.parent as usize >= self.parts.len() || part.parent == index as i32))
            {
                return Err(malformed(format!(
                    "part '{}' parent {} does not name another part (or -1 for root)",
                    part.id, part.parent
                )));
            }
        }
        check_unique(
            &self
                .parts
                .iter()
                .map(|part| part.id.clone())
                .collect::<Vec<_>>(),
            "part",
        )?;
        // Parameters.
        if self.parameters.len() > PARAMETERS_MAX {
            return Err(malformed(format!(
                "spec names {} parameters, over the bound ({PARAMETERS_MAX})",
                self.parameters.len()
            )));
        }
        for parameter in &self.parameters {
            check_id(&parameter.id, "parameter")?;
            if !parameter.min.is_finite()
                || !parameter.max.is_finite()
                || !parameter.default.is_finite()
                || parameter.min > parameter.max
                || parameter.default < parameter.min
                || parameter.default > parameter.max
            {
                return Err(malformed(format!(
                    "parameter '{}' default {} is outside [{}, {}]",
                    parameter.id, parameter.default, parameter.min, parameter.max
                )));
            }
        }
        check_unique(
            &self
                .parameters
                .iter()
                .map(|parameter| parameter.id.clone())
                .collect::<Vec<_>>(),
            "parameter",
        )?;
        // Bindings (parameter side; the drawable side is
        // checked with the drawables).
        {
            let mut pairs = std::collections::BTreeSet::new();
            for (index, binding) in self.bindings.iter().enumerate() {
                let what = format!("spec bindings[{index}]");
                if binding.parameter < 0 || binding.parameter as usize >= self.parameters.len() {
                    return Err(malformed(format!(
                        "{what} parameter index {} is out of range",
                        binding.parameter
                    )));
                }
                if binding.drawable < 0 || binding.drawable as usize >= self.drawables.len() {
                    return Err(malformed(format!(
                        "{what} drawable index {} is out of range",
                        binding.drawable
                    )));
                }
                if binding.keys.is_empty() {
                    return Err(malformed(format!("{what} keys must not be empty")));
                }
                let range = &self.parameters[binding.parameter as usize];
                if binding
                    .keys
                    .iter()
                    .any(|key| !key.is_finite() || *key < range.min || *key > range.max)
                    || binding.keys.windows(2).any(|pair| pair[0] >= pair[1])
                {
                    return Err(malformed(format!(
                        "{what} keys must be strictly increasing inside the parameter's [{}, {}]",
                        range.min, range.max
                    )));
                }
                if !pairs.insert((binding.parameter, binding.drawable)) {
                    return Err(malformed(format!(
                        "parameter {} is bound to drawable {} twice",
                        binding.parameter, binding.drawable
                    )));
                }
            }
        }
        // Drawables.
        if self.drawables.is_empty() {
            return Err(malformed("spec must name at least one drawable"));
        }
        if self.drawables.len() > DRAWABLES_MAX {
            return Err(malformed(format!(
                "spec names {} drawables, over the bound ({DRAWABLES_MAX})",
                self.drawables.len()
            )));
        }
        let mut total_keyforms = 0_usize;
        let mut total_positions = 0_usize;
        let mut total_uvs = 0_usize;
        let mut total_indices = 0_usize;
        let mut total_masks = 0_usize;
        for (index, drawable) in self.drawables.iter().enumerate() {
            let what = format!("spec drawables[{index}]");
            check_id(&drawable.id, "drawable")?;
            if drawable.uvs.len() < 2 || !drawable.uvs.len().is_multiple_of(2) {
                return Err(malformed(format!(
                    "{what} uvs must hold at least one (x, y) pair"
                )));
            }
            if drawable.uvs.iter().any(|value| !value.is_finite()) {
                return Err(malformed(format!("{what} uvs carry a non-finite value")));
            }
            let vertex_count = drawable.uvs.len() / 2;
            if vertex_count > 32_767 {
                return Err(malformed(format!(
                    "{what} holds {vertex_count} vertices; moc3 position indices are i16, \
                     so a drawable holds at most 32767 vertices"
                )));
            }
            if drawable.indices.is_empty() || !drawable.indices.len().is_multiple_of(3) {
                return Err(malformed(format!(
                    "{what} indices must be a non-empty triangle list (a multiple of 3)"
                )));
            }
            if drawable
                .indices
                .iter()
                .any(|vertex| *vertex < 0 || *vertex as usize >= vertex_count)
            {
                return Err(malformed(format!(
                    "{what} indices name a vertex outside its own {vertex_count} vertices"
                )));
            }
            if drawable.part < -1
                || (drawable.part >= 0 && drawable.part as usize >= self.parts.len())
            {
                return Err(malformed(format!(
                    "{what} part {} is out of range",
                    drawable.part
                )));
            }
            if drawable.texture < 0 || drawable.texture as usize >= self.textures.len().max(1) {
                return Err(malformed(format!(
                    "{what} texture {} does not name a spec texture",
                    drawable.texture
                )));
            }
            if !(0..=255).contains(&drawable.flags) {
                return Err(malformed(format!(
                    "{what} flags {} is not a u8",
                    drawable.flags
                )));
            }
            for (kf_index, keyform) in drawable.keyforms.iter().enumerate() {
                let kf_what = format!("{what} keyforms[{kf_index}]");
                if keyform.positions.len() != drawable.uvs.len() {
                    return Err(malformed(format!(
                        "{kf_what} positions hold {} values; the drawable has {} vertices ({} values)",
                        keyform.positions.len(),
                        vertex_count,
                        drawable.uvs.len()
                    )));
                }
                if keyform.positions.iter().any(|value| !value.is_finite())
                    || !keyform.opacity.is_finite()
                    || !keyform.draw_order.is_finite()
                {
                    return Err(malformed(format!("{kf_what} carries a non-finite value")));
                }
            }
            let expected: usize = self
                .bindings
                .iter()
                .filter(|binding| binding.drawable == index as i32)
                .map(|binding| binding.keys.len())
                .product::<usize>()
                .max(1);
            if drawable.keyforms.len() != expected {
                return Err(malformed(format!(
                    "{what} supplies {} keyforms; its bindings require {expected} \
                     (the product of its bound parameters' key counts)",
                    drawable.keyforms.len()
                )));
            }
            if drawable
                .masks
                .iter()
                .any(|mask| *mask < -1 || (*mask >= 0 && *mask as usize >= self.drawables.len()))
            {
                return Err(malformed(format!(
                    "drawable '{}' masks name a drawable outside the spec (or below -1)",
                    drawable.id
                )));
            }
            total_keyforms += drawable.keyforms.len();
            total_positions += drawable
                .keyforms
                .iter()
                .map(|kf| kf.positions.len())
                .sum::<usize>();
            total_uvs += drawable.uvs.len();
            total_indices += drawable.indices.len();
            total_masks += drawable.masks.len();
        }
        check_unique(
            &self
                .drawables
                .iter()
                .map(|drawable| drawable.id.clone())
                .collect::<Vec<_>>(),
            "drawable",
        )?;
        if total_keyforms > ART_MESH_KEYFORMS_MAX
            || total_positions > KEYFORM_POSITIONS_MAX
            || total_uvs > UV_VALUES_MAX
            || total_indices > POSITION_INDICES_MAX
            || total_masks > DRAWABLE_MASKS_MAX
        {
            return Err(malformed(
                "spec geometry exceeds a format bound the reader enforces",
            ));
        }
        // Draw-order groups.
        for (index, group) in self.draw_order_groups.iter().enumerate() {
            let what = format!("spec draw_order_groups[{index}]");
            if group.min > group.max {
                return Err(malformed(format!(
                    "{what} min {} exceeds max {}",
                    group.min, group.max
                )));
            }
            for (obj_index, object) in group.objects.iter().enumerate() {
                let bound = match object.kind.as_str() {
                    "drawable" => self.drawables.len(),
                    "part" => self.parts.len(),
                    other => {
                        return Err(malformed(format!(
                            "{what} objects[{obj_index}] type '{other}' is not 'drawable' or 'part'"
                        )));
                    }
                };
                if object.index < 0 || object.index as usize >= bound {
                    return Err(malformed(format!(
                        "{what} objects[{obj_index}] index {} is out of range",
                        object.index
                    )));
                }
            }
        }
        // Groups must name spec parameters.
        for (key, ids) in [
            ("eye_blink", &self.groups.eye_blink),
            ("lip_sync", &self.groups.lip_sync),
        ] {
            for id in ids {
                if !self.parameters.iter().any(|parameter| &parameter.id == id) {
                    return Err(malformed(format!(
                        "spec groups {key} names '{id}', which is not a spec parameter"
                    )));
                }
            }
        }
        // Companions.
        if let Some(physics) = &self.physics
            && !physics.is_object()
        {
            return Err(malformed("spec physics must be a physics3 JSON object"));
        }
        for (what, companions) in [
            ("motions", &self.motions),
            ("expressions", &self.expressions),
        ] {
            for (index, companion) in companions.iter().enumerate() {
                let item = format!("spec {what}[{index}]");
                check_file_name(&companion.file, &format!("{item} file"))?;
                if !companion.document.is_object() {
                    return Err(malformed(format!("{item} document must be a JSON object")));
                }
            }
        }
        Ok(())
    }
}

/// Extracts the spec form from a loaded flat model set.
/// Refused by name when the model is not flat: a drawable
/// parented by a deformer, or a binding whose target is
/// not a drawable whose keyform grid the bindings
/// reconcile. Keys come from the binary when it carries
/// them; a keyless binary extracts on evenly spaced keys
/// (the named convention in the crate docs).
pub fn spec_from_model(set: &ModelSet) -> Live2dResult<Spec> {
    let moc = &set.moc;
    for (index, drawable) in moc.drawables.iter().enumerate() {
        if drawable.parent_deformer >= 0 {
            let deformer = moc
                .deformers
                .get(drawable.parent_deformer as usize)
                .map(|row| row.id.as_str())
                .unwrap_or("?");
            return Err(unsupported(format!(
                "spec extraction refuses drawable {} ('{}'): it is parented by deformer \
                 {deformer}, and deformer posing is outside the flat envelope",
                index, drawable.id
            )));
        }
    }
    let mut bindings = Vec::with_capacity(moc.bindings.len());
    for binding in &moc.bindings {
        if binding.target < 0 || binding.target as usize >= moc.drawables.len() {
            return Err(unsupported(format!(
                "spec extraction refuses a binding for parameter '{}': its target {} is \
                 not a drawable index in the flat convention",
                moc.parameters[binding.parameter].id, binding.target
            )));
        }
        let parameter = &moc.parameters[binding.parameter];
        let keys = if binding.keys.is_empty() {
            even_keys(
                parameter.min,
                parameter.max,
                parameter.default,
                binding.key_count,
            )
        } else {
            binding.keys.clone()
        };
        bindings.push(BindingSpec {
            parameter: binding.parameter as i32,
            drawable: binding.target,
            keys,
        });
    }
    for (index, drawable) in moc.drawables.iter().enumerate() {
        let expected: usize = bindings
            .iter()
            .filter(|binding| binding.drawable == index as i32)
            .map(|binding| binding.keys.len())
            .product::<usize>()
            .max(1);
        if drawable.keyforms.len() != expected {
            return Err(unsupported(format!(
                "spec extraction refuses drawable '{0}': it stores {1} keyforms but its \
                 bindings require {expected} (the product of their key counts)",
                drawable.id,
                drawable.keyforms.len()
            )));
        }
    }
    let name = set
        .moc_file
        .strip_suffix(".moc3")
        .unwrap_or(&set.moc_file)
        .to_string();
    let (mut eye_blink, mut lip_sync) = (Vec::new(), Vec::new());
    for (group, ids) in &set.groups {
        match group.as_str() {
            "EyeBlink" => eye_blink = ids.clone(),
            "LipSync" => lip_sync = ids.clone(),
            _ => {}
        }
    }
    let spec = Spec {
        name,
        canvas: CanvasSpec {
            pixels_per_unit: moc.canvas.pixels_per_unit,
            width: moc.canvas.width,
            height: moc.canvas.height,
        },
        textures: set.textures.clone(),
        parts: moc
            .parts
            .iter()
            .map(|part| PartSpec {
                id: part.id.clone(),
                parent: part.parent,
            })
            .collect(),
        parameters: moc
            .parameters
            .iter()
            .map(|parameter| ParameterSpec {
                id: parameter.id.clone(),
                min: parameter.min,
                max: parameter.max,
                default: parameter.default,
            })
            .collect(),
        drawables: moc
            .drawables
            .iter()
            .map(|drawable| DrawableSpec {
                id: drawable.id.clone(),
                part: drawable.parent_part,
                texture: drawable.texture,
                flags: i32::from(drawable.flags),
                uvs: drawable.uvs.clone(),
                indices: drawable
                    .indices
                    .iter()
                    .map(|index| i32::from(*index))
                    .collect(),
                masks: drawable.masks.clone(),
                keyforms: drawable
                    .keyforms
                    .iter()
                    .map(|keyform| KeyformSpec {
                        positions: keyform.positions.clone(),
                        opacity: keyform.opacity,
                        draw_order: keyform.draw_order,
                    })
                    .collect(),
            })
            .collect(),
        bindings,
        draw_order_groups: moc
            .draw_order_groups
            .iter()
            .map(|group| DrawOrderGroupSpec {
                min: group.minimum,
                max: group.maximum,
                objects: group
                    .objects
                    .iter()
                    .map(|(kind, index)| DrawOrderObjectSpec {
                        kind: if *kind == 0 { "drawable" } else { "part" }.to_string(),
                        index: *index,
                    })
                    .collect(),
            })
            .collect(),
        groups: GroupsSpec {
            eye_blink,
            lip_sync,
        },
        physics: set.physics.as_ref().map(|(_, document)| document.clone()),
        motions: set
            .motions
            .iter()
            .map(|motion| CompanionSpec {
                group: Some(motion.group.clone()),
                name: motion
                    .file
                    .strip_suffix(".motion3.json")
                    .unwrap_or(&motion.file)
                    .to_string(),
                file: motion.file.clone(),
                document: motion.document.clone(),
            })
            .collect(),
        expressions: set
            .expressions
            .iter()
            .map(|expression| CompanionSpec {
                group: None,
                name: expression.name.clone(),
                file: expression.file.clone(),
                document: expression.document.clone(),
            })
            .collect(),
        deformers: None,
    };
    spec.validate()?;
    Ok(spec)
}
