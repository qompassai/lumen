//! lumen-cel — the SK-0702 cel law as a deterministic CPU
//! capability in lumen's own tree.
//!
//! Cel shading is a quantisation discipline: a posed mesh
//! under a single key light resolves into a small number of
//! flat value bands separated by hard terminators, carries a
//! graphic inverted-hull outline, and proves itself by the
//! section-9 value census over the delivered frame. This
//! crate is lumen's native route for that law (SK-0702
//! section 0.1): the frozen spec, the shading functions, a
//! deterministic software rasterizer, and the census gate.
//! It is an independent implementation in lumen's idioms —
//! plain data documents with format tags, typed errors with
//! stable codes, plain `f32` arithmetic in a fixed order —
//! and shares no code with any other engine's cel chapter.
//!
//! # The law (SK-0702, measured — not textbook)
//!
//! - Banded toon shading, 2/3/4 steps per material, CONSTANT
//!   interpolation: thresholds in normalised post-gain space
//!   are 2-step {0.18}, 3-step {0.12, 0.30} (default), 4-step
//!   {0.12, 0.22, 0.38}. Band colours derive from the base
//!   by value ratio, hue held (optional 5–10° rotation
//!   toward blue/violet in the shadow bands only): lit 1.00,
//!   mid 0.78, shadow 0.58, deep 0.36.
//! - HARD terminators: zero intermediate values. A lobe may
//!   exist as an intermediate *term* (specular, fresnel)
//!   only where a step function makes its output hard.
//! - Gain discipline: `G = 0.85 / (measured sub-light
//!   maximum)`; thresholds live in the normalised space the
//!   gain creates. Validation pins gain to the stated raw
//!   maximum, and the renderer refuses a spec whose stated
//!   raw maximum disagrees with the scene's measured vertex
//!   maximum — an unmeasured ramp collapses to one band.
//! - Single key light; the ambient is a floor on the raw
//!   term (0.05–0.20), never a second light. No GI wash, no
//!   AO as the shadow mechanism, SSS = 0 (there is no SSS
//!   term anywhere in this crate).
//! - Specular: killed, or ONE banded hard shape. Rim: ONE
//!   flat band of fixed derived colour. Where both are
//!   enabled, the spec band takes precedence over the rim
//!   band; both take precedence over the diffuse band.
//! - Outline: inverted hull, thickness 0.4–1.0 % of the
//!   subject height, ink a darkened base hue. The hull never
//!   enters the light-depth (shadow) pass: a hull that
//!   shadows its own asset is the named trap of this
//!   renderer, designed against here and tested on
//!   delivered pixels (see [`render::RenderOptions`]).
//! - Cast shadows: a shadowed texel falls to the deep band
//!   by hard step — never an intermediate factor.
//!
//! # Determinism
//!
//! Rendering is a pure function of (scene, spec, options).
//! All arithmetic is plain `f32` in a fixed order, with no
//! transcendental library calls on the shading path (the
//! specular power is repeated squaring), so two renders of
//! the same inputs produce byte-identical frames. There is
//! NO display transform on this route: the frame bytes are
//! the band colours, which is what makes the census an
//! exact-byte comparison. The frame hash is the lowercase
//! hex SHA-256 of the final RGBA8 bytes, row-major, no
//! padding (the `lumen-render` convention).
//!
//! # Dual usability
//!
//! Through code: this crate's API ([`spec::CelSpec`],
//! [`scene::CelScene`], [`render::render`],
//! [`census::census_frame`]). By hand: the spec and scene
//! are named-field JSON documents a human edits in a file,
//! judged by the same `validate()`, and the
//! `lumen-cel-still` binary renders them and writes the
//! census report. Neither surface is a stub: the proof
//! fixture under `tests/fixtures/` is authored as those
//! documents and consumed by both.
//!
//! Source home: `vendor/lumen-cel/src/` — the single
//! source of truth, compiled standalone as the
//! `lumen-cel` workspace crate and into the root package
//! as its `cel_core` module on the estate's vendoring
//! terms. Every cross-module path in these sources is a
//! submodule path, which is what lets the one text serve
//! both compilations.

pub mod cel_error;
pub mod census;
pub mod law;
pub mod render;
pub mod scene;
pub mod spec;

pub use cel_error::{CelError, CelResult};
