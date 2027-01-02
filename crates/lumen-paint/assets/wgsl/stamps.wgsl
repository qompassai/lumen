// stamps.wgsl — one textured quad per walked step (instanced);
// the tip texture's alpha is the ink density.
struct StampStep {
    pos: vec2<f32>,
    radius: f32,
    alpha: f32,
    rotation: f32,
}

@group(0) @binding(0) var<storage, read> steps: array<StampStep>;
@group(0) @binding(1) var tip_texture: texture_2d<f32>;
@group(0) @binding(2) var tip_sampler: sampler;

struct Uniforms {
    canvas_size: vec2<f32>,
}

@group(0) @binding(3) var<uniform> uniforms: Uniforms;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) alpha: f32,
}

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32, @builtin(instance_index) instance_index: u32) -> VsOut {
    let step = steps[instance_index];
    let cx = f32((vertex_index << 1u) & 2u) - 1.0;
    let cy = f32(vertex_index & 2u) - 1.0;
    let corner = vec2<f32>(cx, cy);
    let c = cos(step.rotation);
    let s = sin(step.rotation);
    let local = vec2<f32>(corner.x * c - corner.y * s, corner.x * s + corner.y * c);
    let pos = step.pos + local * step.radius;
    let ndc = (pos / uniforms.canvas_size) * 2.0 - 1.0;
    var out: VsOut;
    out.clip = vec4<f32>(ndc.x, -ndc.y, 0.0, 1.0);
    out.uv = corner * 0.5 + 0.5;
    out.alpha = step.alpha;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let density = textureSample(tip_texture, tip_sampler, in.uv).a;
    return vec4<f32>(1.0, 1.0, 1.0, density * in.alpha);
}
