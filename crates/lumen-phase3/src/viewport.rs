//! Step 4 (SPEC SS1/SS3.1/SS9 step 4): the rasterised
//! viewport + pointer stroke path — the GUI face's enabling
//! cure, stated as a capability: a rasterised viewport that
//! renders the edited mesh, and a pointer input path that
//! turns pointer motion over that viewport into stroke
//! samples on the command stack. Nothing more: no gizmo
//! drag, no node canvas, no timeline surface.
//!
//! Rasterisation is lumen's own minimal honest route: the
//! software rasteriser already in this tree
//! (`fixtures::render_still_bmp` — orthographic front view,
//! z-buffered, flat-shaded, BMP out). The viewport renders
//! the CURRENT document state on every call — it holds no
//! model of its own, so execute/undo/redo are reflected by
//! construction.
//!
//! Pointer capture (SS3.1): a pointer position in viewport
//! pixels is unprojected at capture time onto the mesh's
//! view sphere — the sphere centred on the document frame
//! centre with radius max(rad.x, rad.y) (the screen-plane
//! extents of the frame the rasteriser projects with) —
//! or, when the ray falls outside that sphere, onto the
//! view plane through the centre perpendicular to the view
//! direction (+Z). The recorded samples ARE the command
//! data; replay never re-reads a pointer.
//!
//! Capture contract (adversarial, SS11.5): a non-finite
//! coordinate is refused `PointerNonFiniteCoordinate`; a
//! coordinate outside the viewport rectangle is refused
//! `PointerOutOfViewport`; an empty pointer stream is
//! refused `PointerEmptyStroke`. A refusal never mutates
//! the document and never panics. The captured stroke is
//! issued as the ordinary sculpt command for its tool —
//! the identical command path as headless/TUI/MCP issuance;
//! the pointer never mutates the mesh directly.

use sha2::{Digest, Sha256};

use crate::fixtures::{head_frame, render_still_bmp};
use crate::mesh::{MeshDoc, Stroke, StrokeSample, Tool};

/// Fixed script-face viewport size (the gate-(d) faces all
/// capture and render at this size, so a pointer stream
/// means the same samples on every face).
pub const VIEW_W: usize = 320;
pub const VIEW_H: usize = 320;

/// The viewport frame over a document: centre + per-axis
/// radii, exactly the frame `render_still_bmp` projects
/// with (centre/radii from `fixtures::head_frame`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Viewport {
    pub width: usize,
    pub height: usize,
    pub center: [f32; 3],
    pub radii: [f32; 3],
}

impl Viewport {
    pub fn for_doc(doc: &MeshDoc, width: usize, height: usize) -> Self {
        let (center, radii) = head_frame(doc);
        Viewport { width, height, center, radii }
    }
    /// View-sphere radius: the screen-plane extents.
    pub fn sphere_radius(&self) -> f32 {
        self.radii[0].max(self.radii[1])
    }
    /// Inverse of the rasteriser's projection: pixel ->
    /// (centre-relative x, y) in world units.
    fn unproject_xy(&self, px: f32, py: f32) -> (f32, f32) {
        let sx = ((px / self.width as f32) - 0.5) / 0.45;
        let sy = (0.5 - (py / self.height as f32)) / 0.45;
        (
            self.center[0] + sx * self.radii[0].max(1e-6),
            self.center[1] + sy * self.radii[1].max(1e-6),
        )
    }
    /// Unproject one pointer position onto the view sphere
    /// (front hemisphere) or, outside it, the view plane
    /// through the centre (z = centre z). Pure function of
    /// (viewport, pixel) — capture-time data only.
    pub fn unproject(&self, px: f32, py: f32) -> [f32; 3] {
        let (x, y) = self.unproject_xy(px, py);
        let dx = x - self.center[0];
        let dy = y - self.center[1];
        let r = self.sphere_radius();
        let d2 = dx * dx + dy * dy;
        if r > 0.0 && d2 < r * r {
            [x, y, self.center[2] + (r * r - d2).sqrt()]
        } else {
            [x, y, self.center[2]]
        }
    }
}

/// Capture a pointer stream as a Stroke (SS3.1 data). The
/// stroke's level is the document's active level at capture
/// time; radius/strength are the capture-time brush
/// parameters recorded per sample. Refusals by name per the
/// module contract; on refusal no stroke exists and nothing
/// has been issued.
pub fn capture_pointer_stroke(
    doc: &MeshDoc,
    vp: &Viewport,
    tool: Tool,
    points: &[(f32, f32)],
    radius: f32,
    strength: f32,
) -> Result<Stroke, String> {
    if points.is_empty() {
        return Err("PointerEmptyStroke: pointer stream has 0 samples".into());
    }
    if !radius.is_finite() || !strength.is_finite() {
        return Err("PointerNonFiniteParameter: radius/strength must be finite".into());
    }
    let mut samples = Vec::with_capacity(points.len());
    for (i, &(px, py)) in points.iter().enumerate() {
        if !px.is_finite() || !py.is_finite() {
            return Err(format!(
                "PointerNonFiniteCoordinate: sample {i} ({px}, {py})"
            ));
        }
        if px < 0.0 || py < 0.0 || px >= vp.width as f32 || py >= vp.height as f32 {
            return Err(format!(
                "PointerOutOfViewport: sample {i} ({px}, {py}) outside {}x{} viewport",
                vp.width, vp.height
            ));
        }
        samples.push(StrokeSample {
            pos: vp.unproject(px, py),
            radius,
            strength,
        });
    }
    let mut s = Stroke::simple(tool, samples);
    s.level = doc.active_level as u8;
    if tool == Tool::Mask {
        s.mask_target = 1.0;
    }
    Ok(s)
}

/// Render the current document state to a BMP frame
/// (fixture-class evidence). Deterministic: same document
/// state -> same bytes, on every face.
pub fn render_frame(doc: &MeshDoc, width: usize, height: usize) -> Vec<u8> {
    render_still_bmp(doc, width, height)
}

/// sha256 hex of a frame's bytes.
pub fn frame_hash(frame: &[u8]) -> String {
    format!("{:x}", Sha256::digest(frame))
}

/// Covered (non-background) pixel count of a frame produced
/// by `render_frame`: the BMP background triple as stored
/// (B,G,R) is (28,24,24). An independent readback leg: a
/// frame that claims to show a mesh but covers 0 pixels is
/// the wrong-state failure this count exists to catch.
pub fn covered_pixels(frame: &[u8]) -> usize {
    if frame.len() < 54 || &frame[0..2] != b"BM" {
        return 0;
    }
    let w = i32::from_le_bytes(frame[18..22].try_into().unwrap()) as usize;
    let h = i32::from_le_bytes(frame[22..26].try_into().unwrap()) as usize;
    let row = (w * 3 + 3) & !3;
    let mut n = 0usize;
    for y in 0..h {
        for x in 0..w {
            let off = 54 + y * row + x * 3;
            if off + 2 >= frame.len() {
                return n;
            }
            if frame[off] != 28 || frame[off + 1] != 24 || frame[off + 2] != 24 {
                n += 1;
            }
        }
    }
    n
}
