//! The flat-rig evaluator: parameter state, keyform
//! interpolation, and the companion evaluations (motion3,
//! exp3, physics3).
//!
//! Evaluation order for a fully driven pose: parameter
//! defaults → motion → expression → physics outputs →
//! keyform interpolation. Each stage is a separate public
//! function; the caller composes them.
//!
//! The flat envelope, named again where it bites:
//! drawables are posed by the bindings whose target index
//! equals the drawable index (the estate writer
//! convention); a drawable whose keyform count is not the
//! product of its bound bindings' key counts — the shipped
//! models' shape, whose grids mirror their deformer chains
//! — poses at keyform 0, its stored grid origin. Deformers
//! themselves are never posed.

use serde_json::Value;

use crate::moc3::{Binding, Moc3Model};
use crate::spec::even_keys;
use crate::{Live2dResult, malformed};

/// Parameter values for one model, in parameter order.
#[derive(Debug, Clone, PartialEq)]
pub struct ParamState {
    values: Vec<f32>,
}

impl ParamState {
    /// The rest state: every parameter at its default,
    /// clamped into its range.
    pub fn defaults(model: &Moc3Model) -> ParamState {
        ParamState {
            values: model
                .parameters
                .iter()
                .map(|parameter| parameter.default.clamp(parameter.min, parameter.max))
                .collect(),
        }
    }

    /// All values, in parameter order.
    pub fn values(&self) -> &[f32] {
        &self.values
    }

    /// One parameter's value, by ID.
    pub fn get(&self, model: &Moc3Model, id: &str) -> Live2dResult<f32> {
        let index = model
            .parameter_index(id)
            .ok_or_else(|| malformed(format!("unknown parameter '{id}'")))?;
        Ok(self.values[index])
    }

    /// Sets one parameter's value, clamped to its range.
    pub fn set(&mut self, model: &Moc3Model, id: &str, value: f32) -> Live2dResult<()> {
        let index = model
            .parameter_index(id)
            .ok_or_else(|| malformed(format!("unknown parameter '{id}'")))?;
        let parameter = &model.parameters[index];
        self.values[index] = value.clamp(parameter.min, parameter.max);
        Ok(())
    }

    fn set_index(&mut self, model: &Moc3Model, index: usize, value: f32) {
        let parameter = &model.parameters[index];
        self.values[index] = value.clamp(parameter.min, parameter.max);
    }
}

/// One posed drawable: interpolated vertex positions,
/// opacity, and draw order.
#[derive(Debug, Clone, PartialEq)]
pub struct PosedDrawable {
    /// The drawable's index in the model.
    pub drawable: usize,
    /// Posed vertex positions, (x, y) pairs in the
    /// drawable's vertex order.
    pub positions: Vec<f32>,
    /// The posed opacity.
    pub opacity: f32,
    /// The posed draw order.
    pub draw_order: f32,
}

/// The keys a binding evaluates on: the recovered values
/// when the binary carries them, else evenly spaced keys
/// (the named keyless convention).
fn binding_keys(model: &Moc3Model, binding: &Binding) -> Vec<f32> {
    if !binding.keys.is_empty() {
        return binding.keys.clone();
    }
    let parameter = &model.parameters[binding.parameter];
    even_keys(
        parameter.min,
        parameter.max,
        parameter.default,
        binding.key_count,
    )
}

/// The bracketing key index and fraction for a value on a
/// key set: (lo, frac) with the blend between keys[lo] and
/// keys[lo + 1].
fn bracket(keys: &[f32], value: f32) -> (usize, f32) {
    if keys.len() <= 1 {
        return (0, 0.0);
    }
    if value <= keys[0] {
        return (0, 0.0);
    }
    if value >= keys[keys.len() - 1] {
        return (keys.len() - 2, 1.0);
    }
    let mut lo = 0;
    while lo + 1 < keys.len() - 1 && value > keys[lo + 1] {
        lo += 1;
    }
    let span = keys[lo + 1] - keys[lo];
    let frac = if span > 0.0 {
        ((value - keys[lo]) / span).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (lo, frac)
}

/// Evaluates every drawable's pose under a parameter state.
/// Drawables are returned in model order; rendering sorts
/// them by draw order (`render`).
pub fn evaluate(model: &Moc3Model, state: &ParamState) -> Vec<PosedDrawable> {
    model
        .drawables
        .iter()
        .enumerate()
        .map(|(index, drawable)| {
            let rest = PosedDrawable {
                drawable: index,
                positions: drawable.keyforms[0].positions.clone(),
                opacity: drawable.keyforms[0].opacity,
                draw_order: drawable.keyforms[0].draw_order,
            };
            let bindings = model.bindings_for_drawable(index);
            if bindings.is_empty() {
                return rest;
            }
            let product: usize = bindings.iter().map(|binding| binding.key_count).product();
            if product != drawable.keyforms.len() {
                // Not flat-evaluable (the shipped shape):
                // pose at the stored grid origin.
                return rest;
            }
            // Per-axis brackets and strides (the first
            // binding's key index varies slowest).
            let axes: Vec<(Vec<f32>, usize, f32)> = bindings
                .iter()
                .map(|binding| {
                    let keys = binding_keys(model, binding);
                    let value = state.values[binding.parameter];
                    let (lo, frac) = bracket(&keys, value);
                    (keys, lo, frac)
                })
                .collect();
            let mut strides = vec![1_usize; axes.len()];
            for axis in (0..axes.len().saturating_sub(1)).rev() {
                strides[axis] = strides[axis + 1] * axes[axis + 1].0.len();
            }
            let vertex_values = drawable.keyforms[0].positions.len();
            let mut positions = vec![0.0_f32; vertex_values];
            let mut opacity = 0.0_f32;
            let mut draw_order = 0.0_f32;
            // The blend runs over the 2^axes corner keyforms
            // around the state's cell; every other keyform
            // carries weight 0 by construction.
            for corner in 0..(1_usize << axes.len()) {
                let mut weight = 1.0_f32;
                let mut keyform_index = 0_usize;
                for (axis, (keys, lo, frac)) in axes.iter().enumerate() {
                    let upper = (corner >> axis) & 1 == 1;
                    let key_index = if upper {
                        (*lo + 1).min(keys.len() - 1)
                    } else {
                        *lo
                    };
                    weight *= if upper { *frac } else { 1.0 - frac };
                    keyform_index += key_index * strides[axis];
                }
                if weight == 0.0 {
                    continue;
                }
                let keyform = &drawable.keyforms[keyform_index];
                for (out, value) in positions.iter_mut().zip(keyform.positions.iter()) {
                    *out += weight * value;
                }
                opacity += weight * keyform.opacity;
                draw_order += weight * keyform.draw_order;
            }
            PosedDrawable {
                drawable: index,
                positions,
                opacity,
                draw_order,
            }
        })
        .collect()
}

/// The render order for a pose: drawable indices sorted by
/// (draw order, drawable index) — painter's order, back to
/// front.
pub fn render_order(posed: &[PosedDrawable]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..posed.len()).collect();
    order.sort_by(|a, b| {
        posed[*a]
            .draw_order
            .partial_cmp(&posed[*b].draw_order)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.cmp(b))
    });
    order
}

// ----------------------------------------------------------------
// motion3
// ----------------------------------------------------------------

/// One motion curve's value at a time, from its Segments
/// array (the recovered wire format: a first point, then
/// per segment a type — 0 linear, 1 bezier (3 points),
/// 2 stepped, 3 inverse-stepped — and its points).
fn curve_value_at(segments: &[f64], time: f32) -> Option<f32> {
    if segments.len() < 2 {
        return None;
    }
    let time = f64::from(time);
    let (mut t_prev, mut v_prev) = (segments[0], segments[1]);
    if time <= t_prev {
        return Some(v_prev as f32);
    }
    let mut at = 2_usize;
    while at < segments.len() {
        let kind = segments[at];
        let points = match kind {
            0.0 | 2.0 | 3.0 => 1_usize,
            1.0 => 3_usize,
            _ => return None,
        };
        let end = at + 1 + 2 * points;
        if end > segments.len() {
            return None;
        }
        let (t_end, v_end) = (segments[end - 2], segments[end - 1]);
        if time < t_end {
            let value = match kind {
                0.0 => {
                    let span = t_end - t_prev;
                    if span <= 0.0 {
                        v_end
                    } else {
                        v_prev + (v_end - v_prev) * (time - t_prev) / span
                    }
                }
                1.0 => {
                    let (c1, c2) = (
                        (segments[at + 1], segments[at + 2]),
                        (segments[at + 3], segments[at + 4]),
                    );
                    bezier_value((t_prev, v_prev), c1, c2, (t_end, v_end), time)
                }
                2.0 => v_prev,
                _ => v_end, // 3.0 inverse-stepped
            };
            return Some(value as f32);
        }
        t_prev = t_end;
        v_prev = v_end;
        at = end;
    }
    Some(v_prev as f32)
}

/// A cubic bezier segment's value at a time: solves the
/// x(u) = time by bisection (the x curve is monotonic for
/// authored control points), then reads y(u).
fn bezier_value(p0: (f64, f64), p1: (f64, f64), p2: (f64, f64), p3: (f64, f64), time: f64) -> f64 {
    let cubic = |u: f64, a: f64, b: f64, c: f64, d: f64| {
        let w = 1.0 - u;
        w * w * w * a + 3.0 * w * w * u * b + 3.0 * w * u * u * c + u * u * u * d
    };
    let (mut lo, mut hi) = (0.0_f64, 1.0_f64);
    for _ in 0..40 {
        let mid = (lo + hi) / 2.0;
        if cubic(mid, p0.0, p1.0, p2.0, p3.0) < time {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let u = (lo + hi) / 2.0;
    cubic(u, p0.1, p1.1, p2.1, p3.1)
}

/// Applies one motion3 document to a parameter state at a
/// time: every Parameter curve sets its parameter (clamped
/// to range). Loop and Duration come from Meta; fade times
/// are not applied in v1. A curve naming another target
/// kind, an unknown parameter, or a malformed segment list
/// is refused by name.
pub fn apply_motion(
    model: &Moc3Model,
    state: &mut ParamState,
    document: &Value,
    time: f32,
) -> Live2dResult<()> {
    let meta = document.get("Meta");
    let duration = meta
        .and_then(|meta| meta.get("Duration"))
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let looping = meta
        .and_then(|meta| meta.get("Loop"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let time = if looping && duration > 0.0 {
        (f64::from(time)).rem_euclid(duration) as f32
    } else if duration > 0.0 {
        time.clamp(0.0, duration as f32)
    } else {
        time.max(0.0)
    };
    let curves = document
        .get("Curves")
        .and_then(Value::as_array)
        .ok_or_else(|| malformed("motion document carries no Curves array"))?;
    for (index, curve) in curves.iter().enumerate() {
        let target = curve.get("Target").and_then(Value::as_str).unwrap_or("");
        if target != "Parameter" {
            return Err(malformed(format!(
                "motion curve {index} targets '{target}'; only Parameter curves are evaluated in v1"
            )));
        }
        let id = curve
            .get("Id")
            .and_then(Value::as_str)
            .ok_or_else(|| malformed(format!("motion curve {index} carries no Id")))?;
        let parameter = model
            .parameter_index(id)
            .ok_or_else(|| malformed(format!("motion curve names unknown parameter '{id}'")))?;
        let segments: Vec<f64> = curve
            .get("Segments")
            .and_then(Value::as_array)
            .and_then(|items| items.iter().map(Value::as_f64).collect::<Option<Vec<_>>>())
            .ok_or_else(|| {
                malformed(format!(
                    "motion curve for '{id}' has a malformed Segments array"
                ))
            })?;
        let value = curve_value_at(&segments, time).ok_or_else(|| {
            malformed(format!(
                "motion curve for '{id}' has an unreadable segment list"
            ))
        })?;
        state.set_index(model, parameter, value);
    }
    Ok(())
}

// ----------------------------------------------------------------
// exp3
// ----------------------------------------------------------------

/// Applies one exp3 expression document to a parameter
/// state: each entry blends its value into the named
/// parameter (Add by default, Multiply, Overwrite), clamped
/// to range. Unknown parameters, unknown blend modes, and
/// malformed entries are refused by name.
pub fn apply_expression(
    model: &Moc3Model,
    state: &mut ParamState,
    document: &Value,
) -> Live2dResult<()> {
    let entries = document
        .get("Parameters")
        .and_then(Value::as_array)
        .ok_or_else(|| malformed("expression document carries no Parameters array"))?;
    for (index, entry) in entries.iter().enumerate() {
        let id = entry
            .get("Id")
            .and_then(Value::as_str)
            .ok_or_else(|| malformed(format!("expression entry {index} carries no Id")))?;
        let parameter = model
            .parameter_index(id)
            .ok_or_else(|| malformed(format!("expression names unknown parameter '{id}'")))?;
        let value = entry
            .get("Value")
            .and_then(Value::as_f64)
            .ok_or_else(|| malformed(format!("expression entry for '{id}' carries no Value")))?
            as f32;
        let blend = entry.get("Blend").and_then(Value::as_str).unwrap_or("Add");
        let current = state.values[parameter];
        let next = match blend {
            "Add" => current + value,
            "Multiply" => current * value,
            "Overwrite" => value,
            other => {
                return Err(malformed(format!(
                    "expression entry for '{id}' names unknown blend '{other}'"
                )));
            }
        };
        state.set_index(model, parameter, next);
    }
    Ok(())
}

// ----------------------------------------------------------------
// physics3
// ----------------------------------------------------------------

/// The running state of a physics evaluation: per setting,
/// each particle's current and previous positions.
/// Deterministic for a fixed step sequence.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PhysicsState {
    settings: Vec<Vec<Particle>>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Particle {
    pos: [f32; 2],
    prev: [f32; 2],
}

impl PhysicsState {
    /// A fresh state (particles initialize from the
    /// document's Vertices on the first step).
    pub fn new() -> PhysicsState {
        PhysicsState::default()
    }

    /// The current particle positions of one setting, for
    /// inspection and gates.
    pub fn positions(&self, setting: usize) -> Vec<[f32; 2]> {
        self.settings
            .get(setting)
            .map(|particles| particles.iter().map(|particle| particle.pos).collect())
            .unwrap_or_default()
    }
}

/// A physics normalization tuplet.
#[derive(Debug, Clone, Copy)]
struct Tuplet {
    minimum: f32,
    default: f32,
    maximum: f32,
}

impl Tuplet {
    fn parse(document: &Value, key: &str) -> Live2dResult<Tuplet> {
        let read = |name: &str| -> Live2dResult<f32> {
            document
                .get(key)
                .and_then(|tuplet| tuplet.get(name))
                .and_then(Value::as_f64)
                .map(|value| value as f32)
                .ok_or_else(|| malformed(format!("physics Normalization.{key}.{name} is missing")))
        };
        Ok(Tuplet {
            minimum: read("Minimum")?,
            default: read("Default")?,
            maximum: read("Maximum")?,
        })
    }

    /// Maps a parameter-space value to a normalized value
    /// around the default (0 at the default).
    fn normalize(&self, value: f32) -> f32 {
        if value >= self.default {
            let span = self.maximum - self.default;
            if span != 0.0 {
                (value - self.default) / span
            } else {
                0.0
            }
        } else {
            let span = self.default - self.minimum;
            if span != 0.0 {
                (value - self.default) / span
            } else {
                0.0
            }
        }
    }

    /// The inverse of `normalize`.
    fn denormalize(&self, normalized: f32) -> f32 {
        if normalized >= 0.0 {
            self.default + normalized * (self.maximum - self.default)
        } else {
            self.default + normalized * (self.default - self.minimum)
        }
    }
}

fn physics_f32(document: &Value, key: &str, what: &str) -> Live2dResult<f32> {
    document
        .get(key)
        .and_then(Value::as_f64)
        .map(|value| value as f32)
        .ok_or_else(|| malformed(format!("physics {what} is missing '{key}'")))
}

/// Steps every physics setting of a physics3 document by
/// `dt` seconds and writes the settings' outputs into the
/// parameter state. The integrator is the verlet pendulum
/// the schema describes: inputs (normalized by the
/// setting's Normalization) translate and rotate the strand
/// root; free particles integrate under gravity along the
/// rotated down direction with Delay as velocity retention
/// and Mobility scaling the displacement; link lengths
/// (Radius) are restored by relaxation; outputs read a
/// particle's X / Y / link Angle back through the
/// Normalization, scaled, with Reflect and Weight applied.
/// A negative dt is refused by name; dt = 0 is a no-op.
pub fn step_physics(
    model: &Moc3Model,
    state: &mut ParamState,
    document: &Value,
    dt: f32,
    physics: &mut PhysicsState,
) -> Live2dResult<()> {
    if dt < 0.0 || !dt.is_finite() {
        return Err(malformed(format!(
            "physics dt {dt} is not a finite non-negative step"
        )));
    }
    if dt == 0.0 {
        return Ok(());
    }
    let settings = document
        .get("PhysicsSettings")
        .and_then(Value::as_array)
        .ok_or_else(|| malformed("physics document carries no PhysicsSettings array"))?;
    if physics.settings.len() != settings.len() {
        physics.settings = vec![Vec::new(); settings.len()];
    }
    for (setting_index, setting) in settings.iter().enumerate() {
        step_setting(model, state, setting, setting_index, dt, physics)?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn step_setting(
    model: &Moc3Model,
    state: &mut ParamState,
    setting: &Value,
    setting_index: usize,
    dt: f32,
    physics: &mut PhysicsState,
) -> Live2dResult<()> {
    let normalization = setting
        .get("Normalization")
        .ok_or_else(|| malformed("physics setting carries no Normalization"))?;
    let position_tuplet = Tuplet::parse(normalization, "Position")?;
    let angle_tuplet = Tuplet::parse(normalization, "Angle")?;
    let vertices = setting
        .get("Vertices")
        .and_then(Value::as_array)
        .ok_or_else(|| malformed("physics setting carries no Vertices array"))?;
    if vertices.is_empty() {
        return Err(malformed("physics setting carries no Vertices"));
    }
    let mut base: Vec<[f32; 2]> = Vec::with_capacity(vertices.len());
    let mut mobility: Vec<f32> = Vec::with_capacity(vertices.len());
    let mut delay: Vec<f32> = Vec::with_capacity(vertices.len());
    let mut acceleration: Vec<f32> = Vec::with_capacity(vertices.len());
    let mut radius: Vec<f32> = Vec::with_capacity(vertices.len());
    for (index, vertex) in vertices.iter().enumerate() {
        let what = format!("vertex {index}");
        let position = vertex
            .get("Position")
            .ok_or_else(|| malformed(format!("physics {what} carries no Position")))?;
        base.push([
            physics_f32(position, "X", &what)?,
            physics_f32(position, "Y", &what)?,
        ]);
        mobility.push(physics_f32(vertex, "Mobility", &what)?);
        delay.push(physics_f32(vertex, "Delay", &what)?);
        acceleration.push(physics_f32(vertex, "Acceleration", &what)?);
        radius.push(physics_f32(vertex, "Radius", &what)?);
    }
    // Initialize (or re-initialize on shape change).
    if physics.settings[setting_index].len() != vertices.len() {
        physics.settings[setting_index] = base
            .iter()
            .map(|pos| Particle {
                pos: *pos,
                prev: *pos,
            })
            .collect();
    }
    // Inputs: normalized parameter values translate and
    // rotate the root.
    let mut translation = [0.0_f32; 2];
    let mut angle_degrees = 0.0_f32;
    if let Some(inputs) = setting.get("Input").and_then(Value::as_array) {
        for input in inputs {
            let source = input
                .get("Source")
                .ok_or_else(|| malformed("physics input carries no Source"))?;
            if source.get("Target").and_then(Value::as_str) != Some("Parameter") {
                return Err(malformed(
                    "physics input Source.Target is not 'Parameter'; only Parameter inputs are evaluated in v1",
                ));
            }
            let id = source
                .get("Id")
                .and_then(Value::as_str)
                .ok_or_else(|| malformed("physics input Source carries no Id"))?;
            let value = state.get(model, id)?;
            let kind = input.get("Type").and_then(Value::as_str).unwrap_or("");
            let weight = physics_f32(input, "Weight", "input")? / 100.0;
            let reflect = input
                .get("Reflect")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let tuplet = if kind == "Angle" {
                &angle_tuplet
            } else {
                &position_tuplet
            };
            let mut normalized = tuplet.normalize(value) * weight;
            if reflect {
                normalized = -normalized;
            }
            match kind {
                "X" => translation[0] += normalized,
                "Y" => translation[1] += normalized,
                "Angle" => angle_degrees += tuplet.denormalize(normalized),
                other => {
                    return Err(malformed(format!(
                        "physics input names unknown Type '{other}'"
                    )));
                }
            }
        }
    }
    let theta = angle_degrees.to_radians();
    let gravity = [theta.sin(), theta.cos()]; // y-down space: 0 = straight down
    let particles = &mut physics.settings[setting_index];
    // The root is pinned at its base plus the input
    // translation.
    particles[0].pos = [base[0][0] + translation[0], base[0][1] + translation[1]];
    particles[0].prev = particles[0].pos;
    // Verlet integration for the free particles.
    for index in 1..particles.len() {
        let particle = particles[index];
        let velocity = [
            (particle.pos[0] - particle.prev[0]) * delay[index],
            (particle.pos[1] - particle.prev[1]) * delay[index],
        ];
        let displacement = [
            (velocity[0] + gravity[0] * acceleration[index] * dt * dt) * mobility[index],
            (velocity[1] + gravity[1] * acceleration[index] * dt * dt) * mobility[index],
        ];
        particles[index] = Particle {
            pos: [
                particle.pos[0] + displacement[0],
                particle.pos[1] + displacement[1],
            ],
            prev: particle.pos,
        };
    }
    // Link-length relaxation (two passes).
    for _ in 0..2 {
        for index in 1..particles.len() {
            let parent = particles[index - 1].pos;
            let current = particles[index].pos;
            let delta = [current[0] - parent[0], current[1] - parent[1]];
            let distance = (delta[0] * delta[0] + delta[1] * delta[1]).sqrt();
            if distance > 0.0 && radius[index] > 0.0 {
                let scale = radius[index] / distance;
                particles[index].pos = [parent[0] + delta[0] * scale, parent[1] + delta[1] * scale];
            }
        }
    }
    // Outputs: read particles back into parameters.
    if let Some(outputs) = setting.get("Output").and_then(Value::as_array) {
        for output in outputs {
            let destination = output
                .get("Destination")
                .ok_or_else(|| malformed("physics output carries no Destination"))?;
            if destination.get("Target").and_then(Value::as_str) != Some("Parameter") {
                return Err(malformed(
                    "physics output Destination.Target is not 'Parameter'; only Parameter outputs are evaluated in v1",
                ));
            }
            let id = destination
                .get("Id")
                .and_then(Value::as_str)
                .ok_or_else(|| malformed("physics output Destination carries no Id"))?;
            let parameter = model.parameter_index(id).ok_or_else(|| {
                malformed(format!("physics output names unknown parameter '{id}'"))
            })?;
            let vertex_index = output
                .get("VertexIndex")
                .and_then(Value::as_u64)
                .ok_or_else(|| malformed("physics output carries no VertexIndex"))?
                as usize;
            if vertex_index >= particles.len() {
                return Err(malformed(format!(
                    "physics output VertexIndex {vertex_index} is outside the setting's {} vertices",
                    particles.len()
                )));
            }
            let kind = output.get("Type").and_then(Value::as_str).unwrap_or("");
            let raw = match kind {
                "X" => particles[vertex_index].pos[0],
                "Y" => particles[vertex_index].pos[1],
                "Angle" => {
                    if vertex_index == 0 {
                        return Err(malformed(
                            "physics output Type 'Angle' needs a VertexIndex above 0 (a link, not the root)",
                        ));
                    }
                    let parent = particles[vertex_index - 1].pos;
                    let current = particles[vertex_index].pos;
                    let link = [current[0] - parent[0], current[1] - parent[1]];
                    link[0].atan2(link[1]).to_degrees()
                }
                other => {
                    return Err(malformed(format!(
                        "physics output names unknown Type '{other}'"
                    )));
                }
            };
            let tuplet = if kind == "Angle" {
                &angle_tuplet
            } else {
                &position_tuplet
            };
            let mut normalized = tuplet.normalize(raw);
            if output
                .get("Reflect")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                normalized = -normalized;
            }
            let scale = physics_f32(output, "Scale", "output")?;
            let weight = physics_f32(output, "Weight", "output")? / 100.0;
            let computed = tuplet.denormalize(normalized) * scale;
            let current = state.values[parameter];
            state.set_index(
                model,
                parameter,
                current * (1.0 - weight) + computed * weight,
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bracket_hits_keys_and_midpoints() {
        let keys = [-30.0, 0.0, 30.0];
        assert_eq!(bracket(&keys, -30.0), (0, 0.0));
        assert_eq!(bracket(&keys, 0.0), (0, 1.0)); // == key 1 fully, via the lower cell
        assert_eq!(bracket(&keys, 15.0), (1, 0.5));
        assert_eq!(bracket(&keys, 30.0), (1, 1.0));
        assert_eq!(bracket(&keys, -45.0), (0, 0.0));
    }

    #[test]
    fn curve_segments_evaluate() {
        // linear 0 -> (1, 30); then stepped hold to (2, 30->5 at end)
        let segments = [0.0, 0.0, 0.0, 1.0, 30.0, 2.0, 2.0, 5.0];
        assert_eq!(curve_value_at(&segments, 0.5), Some(15.0));
        assert_eq!(curve_value_at(&segments, 1.5), Some(30.0));
        assert_eq!(curve_value_at(&segments, 2.0), Some(5.0));
        assert_eq!(curve_value_at(&segments, 3.0), Some(5.0));
        // bezier with control points at thirds == linear
        let bezier = [0.0, 0.0, 1.0, 1.0 / 3.0, 10.0, 2.0 / 3.0, 20.0, 1.0, 30.0];
        let value = curve_value_at(&bezier, 0.5).unwrap();
        assert!((value - 15.0).abs() < 0.01, "{value}");
    }
}
