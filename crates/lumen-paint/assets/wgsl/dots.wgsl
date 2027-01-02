// dots.wgsl — WebGPU has no point sprites, so dots are instanced
// quads: 6 vertices per instance generated from the vertex index,
// one instance per walked step.
struct Step {
    pos: vec2<f32>,
    radius: f32,
    alpha: f32,
    heading: f32,
    marker_tip: f32, // >= 0 selects the marker nib
}

@group(0) @binding(0) var<storage, read> steps: array<Step>;

struct Uniforms {
    canvas_size: vec2<f32>,
    sharpness: f32,
    grain: f32,
    seed: f32,
}

@group(0) @binding(1) var<uniform> uniforms: Uniforms;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) alpha: f32,
    @location(2) marker_tip: f32,
    @location(3) heading: f32,
}

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32, @builtin(instance_index) instance_index: u32) -> VsOut {
    let step = steps[instance_index];
    // Quad corner from the vertex index (two triangles, 6 vertices).
    let cx = f32((vertex_index << 1u) & 2u) - 1.0;
    let cy = f32(vertex_index & 2u) - 1.0;
    let corner = vec2<f32>(cx, cy);
    let pos = step.pos + corner * step.radius;
    let ndc = (pos / uniforms.canvas_size) * 2.0 - 1.0;
    var out: VsOut;
    out.clip = vec4<f32>(ndc.x, -ndc.y, 0.0, 1.0);
    out.local = corner;
    out.alpha = step.alpha;
    out.marker_tip = step.marker_tip;
    out.heading = step.heading;
    return out;
}

fn hash12(p: vec2<f32>) -> f32 {
    var p3 = fract(vec3<f32>(p.x, p.y, p.x) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    var a: f32;
    if (in.marker_tip >= 0.0) {
        let half_len = 1.0 - in.marker_tip;
        let cap_r = max(in.marker_tip, 0.05);
        let du = max(abs(in.local.y) - half_len, 0.0);
        let sdf = length(vec2<f32>(du, in.local.x)) - cap_r;
        let feather = (1.0 - uniforms.sharpness) + 0.1;
        a = 1.0 - smoothstep(0.0, feather, sdf);
    } else {
        let q = length(in.local);
        a = 1.0 - smoothstep(uniforms.sharpness, 1.0, q);
    }
    let speck = hash12(floor(in.clip.xy) + uniforms.seed);
    a *= 1.0 - uniforms.grain * speck;
    return vec4<f32>(1.0, 1.0, 1.0, a * in.alpha);
}
