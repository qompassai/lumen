// WGSL of record for the estate WebGPU kit.
// Authoring form follows the estate WGSL Tiger Style
// (dev-wgsl-tiger-style-apply-tiger-style). Every kernel's dispatch
// contract is stated above it, per references/contracts.md §2.

// ------------------------------------------------------------------
// Shared shape constants. The CPU twins in demo.js import these same
// values — one source of truth for both sides of the proof.
export const SPRING = {
  count: 256,          // particles (16 x 16 rest grid)
  cols: 16,
  spacing: 0.055,      // rest-grid spacing, NDC units
  dt: 0.008,           // fixed timestep, seconds — never wall-clock
  steps: 120,          // fixed step count per proof run
  stiffness: 90.0,     // spring constant k
  damping: 6.0,        // velocity damping c
  tolerance: 0.002,    // CPU-twin tolerance, absolute, NDC units
};

export const MATMUL = { m: 128, n: 128, k: 128, tolerance: 0.01 };

export const INSTANCES = { count: 64 };

// ------------------------------------------------------------------
// SPRING — animation surface: independent spring particles.
// Contract: problem domain = particles; workgroup 256x1x1 (one
// invocation per particle, <= the 256-invocation floor every adapter
// guarantees); dispatch = 1 workgroup; buffers: stateIn/stateOut are
// vec4 arrays (pos.xy, vel.xy) ping-ponged by the host; determinism:
// element i depends only on element i and the uniforms —
// order-independent by construction; no atomics.
// Integration: semi-implicit Euler (velocity first, then position),
// identical order in the CPU twin.
export const SPRING_WGSL = /* wgsl */`
struct Params {
  dt : f32,
  stiffness : f32,
  damping : f32,
  count : u32,
};
@group(0) @binding(0) var<uniform> params : Params;
@group(0) @binding(1) var<storage, read> stateIn : array<vec4f>;
@group(0) @binding(2) var<storage, read_write> stateOut : array<vec4f>;

fn restPos(i : u32) -> vec2f {
  let cols = ${SPRING.cols}u;
  let spacing = ${SPRING.spacing};
  let cx = f32(i % cols) - f32(cols - 1u) * 0.5;
  let cy = f32(i / cols) - f32(${SPRING.count / SPRING.cols - 1}) * 0.5;
  return vec2f(cx * spacing, cy * spacing);
}

@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid : vec3u) {
  let i = gid.x;
  if (i >= params.count) { return; }
  let s = stateIn[i];
  let rest = restPos(i);
  let acc = -params.stiffness * (s.xy - rest) - params.damping * s.zw;
  let vel = s.zw + acc * params.dt;
  let pos = s.xy + vel * params.dt;
  stateOut[i] = vec4f(pos, vel);
}
`;

// ------------------------------------------------------------------
// MATMUL — AI surface: one dense layer, C = A x B (row-major).
// Contract: problem domain = output elements (M x N); workgroup
// 8x8x1 (64 invocations); dispatch = (N/8, M/8); buffers: A (M x K),
// B (K x N), C (M x N), all f32 storage; accumulation is a fixed
// ascending-k loop — fixed order, no atomics; tolerance vs the CPU
// twin is an f32 rounding tolerance, never a byte claim.
export const MATMUL_WGSL = /* wgsl */`
struct Dims { m : u32, n : u32, k : u32, pad : u32 };
@group(0) @binding(0) var<uniform> dims : Dims;
@group(0) @binding(1) var<storage, read> a : array<f32>;
@group(0) @binding(2) var<storage, read> b : array<f32>;
@group(0) @binding(3) var<storage, read_write> c : array<f32>;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) gid : vec3u) {
  let row = gid.y;
  let col = gid.x;
  if (row >= dims.m || col >= dims.n) { return; }
  var acc = 0.0;
  for (var kk = 0u; kk < dims.k; kk++) {
    acc += a[row * dims.k + kk] * b[kk * dims.n + col];
  }
  c[row * dims.n + col] = acc;
}
`;

// ------------------------------------------------------------------
// ORBIT — game surface, compute half: writes per-instance data
// (xy = NDC offset, z = hue 0..1, w = scale) for the render pipeline.
// Contract: problem domain = instances; workgroup 64x1x1; dispatch 1;
// element-independent; no atomics.
export const ORBIT_WGSL = /* wgsl */`
struct Frame { time : f32, count : u32, pad0 : u32, pad1 : u32 };
@group(0) @binding(0) var<uniform> frame : Frame;
@group(0) @binding(1) var<storage, read_write> instances : array<vec4f>;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid : vec3u) {
  let i = gid.x;
  if (i >= frame.count) { return; }
  let fi = f32(i);
  let angle = fi * 2.399963 + frame.time * (0.25 + 0.011 * fi);
  let radius = 0.18 + 0.011 * fi;
  let pos = vec2f(cos(angle) * radius, sin(angle) * radius * 0.72);
  instances[i] = vec4f(pos, fract(fi * 0.618034), 0.028 + 0.0016 * fi);
}
`;

// ------------------------------------------------------------------
// QUAD — game surface, render half: instanced quads placed by the
// ORBIT buffer. Vertex positions are generated from vertex_index
// (two triangles, six vertices); no vertex buffers. Colour is an
// HSL ramp computed from the instance hue so the readback population
// check sees saturated, non-background pixels.
export const QUAD_WGSL = /* wgsl */`
@group(0) @binding(0) var<storage, read> instances : array<vec4f>;

struct VsOut {
  @builtin(position) clip : vec4f,
  @location(0) color : vec3f,
};

fn hsl(h : f32) -> vec3f {
  let c = vec3f(fract(h), fract(h + 0.333333), fract(h + 0.666667));
  return clamp(abs(c * 6.0 - 3.0) - 1.0, vec3f(0.0), vec3f(1.0)) * 0.75 + 0.25;
}

@vertex
fn vs(@builtin(vertex_index) vi : u32, @builtin(instance_index) ii : u32) -> VsOut {
  let inst = instances[ii];
  var corner = vec2f(0.0);
  switch (vi % 6u) {
    case 0u: { corner = vec2f(-1.0, -1.0); }
    case 1u: { corner = vec2f( 1.0, -1.0); }
    case 2u: { corner = vec2f(-1.0,  1.0); }
    case 3u: { corner = vec2f(-1.0,  1.0); }
    case 4u: { corner = vec2f( 1.0, -1.0); }
    default: { corner = vec2f( 1.0,  1.0); }
  }
  var out : VsOut;
  out.clip = vec4f(inst.xy + corner * inst.w, 0.0, 1.0);
  out.color = hsl(inst.z);
  return out;
}

@fragment
fn fs(in : VsOut) -> @location(0) vec4f {
  return vec4f(in.color, 1.0);
}
`;
