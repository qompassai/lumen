//! Shader texts as crate data assets, in both dialects: Vulkan GLSL
//! under `assets/glsl/` and WGSL under `assets/wgsl/`. The CPU
//! rasteriser in `render.rs` is the gate implementation; these texts
//! are the GPU forms of the same mechanism, and the pressure
//! constants they carry are asserted equal to the Rust home
//! (`pressure.rs`) by test.

pub const DOTS_VERT_GLSL: &str = include_str!("../assets/glsl/dots.vert");
pub const DOTS_FRAG_GLSL: &str = include_str!("../assets/glsl/dots.frag");
pub const STAMPS_VERT_GLSL: &str = include_str!("../assets/glsl/stamps.vert");
pub const STAMPS_FRAG_GLSL: &str = include_str!("../assets/glsl/stamps.frag");
pub const PATH_GLSL: &str = include_str!("../assets/glsl/path.glsl");
pub const PRESSURE_GLSL: &str = include_str!("../assets/glsl/pressure.glsl");

pub const DOTS_WGSL: &str = include_str!("../assets/wgsl/dots.wgsl");
pub const STAMPS_WGSL: &str = include_str!("../assets/wgsl/stamps.wgsl");
pub const PATH_WGSL: &str = include_str!("../assets/wgsl/path.wgsl");
pub const PRESSURE_WGSL: &str = include_str!("../assets/wgsl/pressure.wgsl");

/// Extract a `NAME ... = <number>;` constant from a shader text
/// (handles both GLSL `const float NAME = 1.2;` and WGSL
/// `const NAME: f32 = 1.2;` declarations).
pub fn shader_const(text: &str, name: &str) -> Option<f64> {
    for line in text.lines() {
        let line = line.trim();
        if !line.contains(name) {
            continue;
        }
        let eq = line.find('=');
        if let Some(eq) = eq {
            let num: String = line[eq + 1..]
                .trim()
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
                .collect();
            if let Ok(v) = num.parse::<f64>() {
                return Some(v);
            }
        }
    }
    None
}
