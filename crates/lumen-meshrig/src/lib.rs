//! lumen-meshrig — the analytic single-image mesh rig:
//! mesh-avatar-studio's `rig.json` format (MIT) re-derived
//! natively for this tree.
//!
//! One uncut front-facing illustration plus a `rig.json` of
//! analytic geometry (influence ellipses, fade bands, sampled
//! eyelid curves, a mouth line model, hair-strand springs,
//! two-bone hanging accessories) becomes a layered mesh whose
//! vertices deform in closed form under the estate's standard
//! parameter set (`estate-faceparams/1`). There is no learned
//! inference in the rig or the evaluator: rigs are authored from
//! landmarks (see [`estimate`], which takes MediaPipe-class
//! landmarks as data) and every deformation is a documented
//! formula, checkable against hand-computed geometry.
//!
//! `rig.json` is the companion rig format beside `estate-rig/1`
//! (the `.iki`-contract format): the two share the standard
//! parameter vocabulary, and [`iki`] converts parameter blocks
//! between them losslessly. [`params`] carries the mapping
//! between mesh-avatar-studio's own runtime parameter names and
//! the estate ids.
//!
//! Named residuals: the pixel-cutting layer builder (inpainted
//! base, per-eye PNG layers) is a separate stage not in this
//! crate — the mesh decomposition here is geometric; the
//! experimental `cloth` / `legs` / `arms` groups are preserved
//! verbatim on round-trip but not evaluated; strand springs are
//! independent per-node springs (the upstream
//! distance-constraint chain is not reproduced); the hand rig's
//! band model is reduced to head-following. This crate is a
//! library: wiring it into the tree's MCP surface is a follow-on,
//! and it does not replace the tree's production Live2D runtime.

pub mod error;
pub mod estimate;
pub mod eval;
pub mod iki;
pub mod mesh;
pub mod params;
pub mod rig;

pub use error::RigError;
pub use eval::{Frame, Params, StrandSim, evaluate};
pub use mesh::LayeredMesh;
pub use rig::{Completeness, Rig};
