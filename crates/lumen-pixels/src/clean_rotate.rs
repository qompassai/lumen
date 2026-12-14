//! CleanEdge cluster-preserving rotation — the Clean Rotate port.
//!
//! A Rust re-authoring of the rotation mechanism in Cody Claus
//! (Astropulse), "Clean Rotate for Aseprite" v1.0.0 (RUN2-31): a
//! single `extension.lua` (31,902 B, sha256 `4c70dedc…`) whose core,
//! `rotateAndExpandImage`, is the CleanEdge algorithm. The Lua is
//! the behavioural spec only — read, never shipped; this module is
//! an original implementation of the same mechanism, structured to
//! mirror the spec's own decomposition so the parity battery can be
//! audited case by case. The Aseprite dialog/selection shell around
//! the core is not ported: the operation here is the pure image
//! function the shell calls.
//!
//! # The mechanism
//!
//! The output raster is the rotated image's bounding box. Each
//! output pixel is inverse-mapped into source space; around the
//! mapped point a directed 21-texel neighbourhood is gathered
//! (the direction flips with the sub-texel fraction, so the stencil
//! always leans the way the sample leans). The pixel starts as the
//! centre texel's colour, then three directed "slice" tests — the
//! (1,1), (−1,1), and (1,−1) frames, applied in that order, each
//! threading the running colour in as its centre — may replace it
//! with a neighbouring texel's colour when a cluster edge slices
//! across the sample point. Slice decisions compare colour-cluster
//! geometry (squared/actual RGBA distances, a similarity predicate,
//! and a "higher colour" ordering) and measure the sample point
//! against candidate edge lines whose width is the line-width
//! parameter. Because a slice only ever substitutes one existing
//! texel colour for another, the output palette is always a subset
//! of the input palette — the cluster-preservation invariant the
//! battery asserts.
//!
//! # Fidelity contract
//!
//! All arithmetic is `f64`, in the spec's operation order, so the
//! port is bit-faithful to the original on the parity fixtures:
//! outputs match the Lua oracle pixel-exactly (see `tests/parity`).
//! One deliberate tightening: a non-finite angle is a typed error
//! here; the original would silently produce NaN geometry.
//! Parameters mirror the spec's file-scope constants at their
//! shipped values by default ([`CleanRotateParams::default`]).

use crate::{IMAGE_PIXEL_COUNT_MAX, PixelsError, Rgba, RgbaImage, TRANSPARENT};

/// Parameters of the rotation, mirroring the spec's file-scope
/// constants. [`CleanRotateParams::default`] reproduces the shipped
/// values exactly (white highest colour, zero similarity threshold,
/// line width 1.0, slope and cleanup passes enabled); the parity
/// battery runs on the defaults.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CleanRotateParams {
    /// The colour the "higher colour" ordering measures closeness
    /// to when two colours share an alpha (RGB, each in `[0, 1]`).
    /// Shipped value: white, `[1.0, 1.0, 1.0]`.
    pub highest_color: [f64; 3],
    /// Similarity threshold on the RGBA distance: two colours are
    /// "similar" when their squared distance is at most the square
    /// of this value (or both are fully transparent). Shipped
    /// value: `0.0` — similarity is exact equality.
    pub similar_threshold: f64,
    /// Width of the edge lines the slice tests measure against,
    /// clamped per call to `[0.45, 1.142]` with the slope pass on
    /// and `[0.0, 1.4]` with it off, as in the spec. Shipped
    /// value: `1.0`.
    pub line_width: f64,
    /// Enables the slope slice cases (the spec's `SLOPE`).
    pub slope: bool,
    /// Enables the cleanup refinements inside the slice cases
    /// (the spec's `CLEANUP`).
    pub cleanup: bool,
}

impl Default for CleanRotateParams {
    fn default() -> Self {
        Self {
            highest_color: [1.0, 1.0, 1.0],
            similar_threshold: 0.0,
            line_width: 1.0,
            slope: true,
            cleanup: true,
        }
    }
}

impl CleanRotateParams {
    /// The line width after the spec's clamp: the clamp range
    /// itself depends on whether the slope pass is enabled.
    fn line_width_clamped(&self) -> f64 {
        let (min_w, max_w) = if self.slope {
            (0.45, 1.142)
        } else {
            (0.0, 1.4)
        };
        self.line_width.clamp(min_w, max_w)
    }
}

/// The result of a rotation: the expanded raster plus the offset
/// of its top-left corner in the source's rotated frame (the
/// spec's `minx`/`miny` return values, which the Aseprite shell
/// used for placement).
#[derive(Clone, Debug, PartialEq)]
pub struct RotatedImage {
    /// The rotated raster, sized to the rotated bounding box.
    pub image: RgbaImage,
    /// X offset of the raster's top-left corner (source pixels).
    pub offset_x: f64,
    /// Y offset of the raster's top-left corner (source pixels).
    pub offset_y: f64,
}

/// A colour in the algorithm's working space: RGBA channels as
/// `f64` in `[0, 1]` (the spec's `channel / 255` values).
type Colour = [f64; 4];

/// Squared RGBA distance (the spec's `distanceRGBA2`).
fn distance2(a: Colour, b: Colour) -> f64 {
    let dr = a[0] - b[0];
    let dg = a[1] - b[1];
    let db = a[2] - b[2];
    let da = a[3] - b[3];
    dr * dr + dg * dg + db * db + da * da
}

/// Euclidean RGBA distance (the spec's `distanceRGBA`).
fn distance(a: Colour, b: Colour) -> f64 {
    distance2(a, b).sqrt()
}

/// The spec's similarity predicate: two fully transparent colours
/// are always similar; otherwise the squared distance must fit the
/// threshold.
fn similar(params: &CleanRotateParams, a: Colour, b: Colour) -> bool {
    if a[3] == 0.0 && b[3] == 0.0 {
        return true;
    }
    distance2(a, b) <= params.similar_threshold * params.similar_threshold
}

/// The spec's "higher colour" ordering: similar colours are never
/// higher; at equal alpha the colour closer to the highest colour
/// (RGB distance only) is higher; otherwise the more opaque colour
/// is higher.
fn higher(params: &CleanRotateParams, a: Colour, b: Colour) -> bool {
    if similar(params, a, b) {
        return false;
    }
    if (a[3] - b[3]).abs() < 1e-9 {
        let h = params.highest_color;
        let d1 = (a[0] - h[0]).powi(2) + (a[1] - h[1]).powi(2) + (a[2] - h[2]).powi(2);
        let d2 = (b[0] - h[0]).powi(2) + (b[1] - h[1]).powi(2) + (b[2] - h[2]).powi(2);
        d1 < d2
    } else {
        a[3] > b[3]
    }
}

/// Signed distance from a test point to the line through `p1` and
/// `p2`, signed by the side the direction vector faces (the spec's
/// `distToLine`, verbatim arithmetic).
fn dist_to_line(test: [f64; 2], p1: [f64; 2], p2: [f64; 2], dir: [f64; 2]) -> f64 {
    let line_d = [p2[0] - p1[0], p2[1] - p1[1]];
    let perp = [line_d[1], -line_d[0]];
    let dot_p = perp[0] * dir[0] + perp[1] * dir[1];
    let sign = if dot_p > 0.0 { 1.0 } else { -1.0 };
    let d = [p1[0] - test[0], p1[1] - test[1]];
    let mag = (perp[0] * perp[0] + perp[1] * perp[1]).sqrt();
    if mag < 1e-9 {
        return 0.0;
    }
    let n = [perp[0] / mag, perp[1] / mag];
    sign * (n[0] * d[0] + n[1] * d[1])
}

/// The 21-texel directed neighbourhood gathered around a sample
/// point. Field names are the spec's: rows are `u` (up), centre,
/// `d` (down); columns run `b` (back), centre, `f` (forward), with
/// the two-step extensions (`bb`, `ff`, `uub`…) the mirrored slice
/// frames draw on.
#[derive(Clone, Copy)]
struct Gathered {
    uub: Colour,
    uu: Colour,
    uuf: Colour,
    ubb: Colour,
    ub: Colour,
    u: Colour,
    uf: Colour,
    uff: Colour,
    bb: Colour,
    b: Colour,
    c: Colour,
    f: Colour,
    ff: Colour,
    dbb: Colour,
    db: Colour,
    d: Colour,
    df: Colour,
    dff: Colour,
    ddb: Colour,
    dd: Colour,
    ddf: Colour,
}

/// The 15-texel stencil one slice test sees: the gathered
/// neighbourhood re-framed per direction, with the running colour
/// threaded in as `c`.
#[derive(Clone, Copy)]
struct Slice {
    ub: Colour,
    u: Colour,
    uf: Colour,
    uff: Colour,
    b: Colour,
    c: Colour,
    f: Colour,
    ff: Colour,
    db: Colour,
    d: Colour,
    df: Colour,
    dff: Colour,
    ddb: Colour,
    dd: Colour,
    ddf: Colour,
}

/// A slice case's verdict: the outer `Option` says whether the
/// case's guard matched at all; the inner value is the case's
/// decision — a replacement colour, or `None` for the spec's
/// sentinel ("slice considered, no colour"), which ends the slice
/// test just as a colour does.
type CaseOutcome = Option<Option<Colour>>;

/// Whichever of `first`/`second` is closer (squared distance) to
/// `reference`; ties go to `first`, as in the spec.
fn pick_closer(reference: Colour, first: Colour, second: Colour) -> Colour {
    if distance2(reference, first) <= distance2(reference, second) {
        first
    } else {
        second
    }
}

/// A matched slice case's ending: once the edge line's signed
/// distance (less half the line width) reaches the sample point,
/// the closer candidate colour wins; otherwise the sentinel.
fn finish_slice(
    dist_f: f64,
    line_width: f64,
    reference: Colour,
    first: Colour,
    second: Colour,
) -> Option<Colour> {
    if dist_f - line_width * 0.5 <= 0.0 {
        Some(pick_closer(reference, first, second))
    } else {
        None
    }
}

/// The slice gate (the spec's `shouldSlice` plus its checkerboard
/// guard): the weighted pull of the neighbourhood toward the
/// forward-down diagonal must beat the pull against it, and a
/// perfect checkerboard neighbourhood never slices.
fn should_slice(params: &CleanRotateParams, s: &Slice) -> bool {
    let dist_against = 4.0 * distance(s.f, s.d)
        + distance(s.uf, s.c)
        + distance(s.c, s.db)
        + distance(s.ff, s.df)
        + distance(s.df, s.dd);
    let dist_towards = 4.0 * distance(s.c, s.df)
        + distance(s.u, s.f)
        + distance(s.f, s.dff)
        + distance(s.b, s.d)
        + distance(s.d, s.ddf);
    let mut slice = (dist_against < dist_towards)
        || ((dist_against < dist_towards + 0.001) && !higher(params, s.c, s.f));
    let checkerboard = similar(params, s.f, s.d)
        && similar(params, s.b, s.u)
        && !similar(params, s.c, s.f)
        && similar(params, s.uf, s.df)
        && similar(params, s.df, s.db)
        && similar(params, s.db, s.ub);
    if checkerboard {
        slice = false;
    }
    slice
}

/// Slope case A: the `f`/`d` colour continues two steps down-back
/// (`f ~ d ~ db`) without continuing to `b` and without `uf`
/// matching `db` — a shallow edge entering from the forward side.
fn case_a(params: &CleanRotateParams, point: [f64; 2], dir: [f64; 2], s: &Slice) -> CaseOutcome {
    if !params.slope {
        return None;
    }
    let sim_f_d = similar(params, s.f, s.d);
    let sim_f_d_db = sim_f_d && similar(params, s.d, s.db);
    let sim_f_d_b = sim_f_d && similar(params, s.d, s.b);
    if !(sim_f_d_db && !sim_f_d_b && !similar(params, s.uf, s.db)) {
        return None;
    }
    let sim_c_df = similar(params, s.c, s.df);
    let hi_c_f = higher(params, s.c, s.f);
    let mut flip = false;
    if !(sim_c_df && hi_c_f) {
        if hi_c_f {
            flip = true;
        }
        if similar(params, s.u, s.f) && !sim_c_df && !higher(params, s.c, s.u) {
            flip = true;
        }
    }
    let (pdx, pdy) = (dir[0], dir[1]);
    let line_width = params.line_width_clamped();
    let mut dist_f = if flip {
        line_width
            - dist_to_line(
                point,
                [0.5 + 1.5 * pdx, 0.5 - 1.0 * pdy],
                [0.5 - 0.5 * pdx, 0.5],
                [-pdx, -pdy],
            )
    } else {
        dist_to_line(
            point,
            [0.5 + 1.5 * pdx, 0.5],
            [0.5 - 0.5 * pdx, 0.5 + 1.0 * pdy],
            dir,
        )
    };
    if params.cleanup && !flip && similar(params, s.c, s.uf) {
        let sim_c_uf_uff = similar(params, s.uf, s.uff);
        let sim_c_uf_ff = similar(params, s.uf, s.ff);
        let sim_d_uff = similar(params, s.d, s.uff);
        if !(sim_c_uf_uff && !sim_c_uf_ff && !sim_d_uff) {
            let dist2 = dist_to_line(
                point,
                [0.5 + 2.0 * pdx, 0.5 - 1.0 * pdy],
                [0.5, 0.5 + 1.0 * pdy],
                dir,
            );
            if dist2 < dist_f {
                dist_f = dist2;
            }
        }
    }
    Some(finish_slice(dist_f, line_width, s.c, s.f, s.d))
}

/// Slope case B: the `f`/`d` colour reaches the centre from the
/// up-forward diagonal (`uf ~ f ~ d`) without the straight-up path
/// matching (`u ~ f ~ d` fails) — a steep edge entering from above.
fn case_b(params: &CleanRotateParams, point: [f64; 2], dir: [f64; 2], s: &Slice) -> CaseOutcome {
    if !params.slope {
        return None;
    }
    let sim_uf_f_d = similar(params, s.uf, s.f) && similar(params, s.f, s.d);
    let sim_u_f_d = similar(params, s.u, s.f) && similar(params, s.f, s.d);
    if !(sim_uf_f_d && !sim_u_f_d && !similar(params, s.uf, s.db)) {
        return None;
    }
    let sim_c_df = similar(params, s.c, s.df);
    let hi_c_d = higher(params, s.c, s.d);
    let mut flip = false;
    if !(sim_c_df && hi_c_d) {
        if hi_c_d {
            flip = true;
        }
        if similar(params, s.b, s.d) && !sim_c_df && !hi_c_d {
            flip = true;
        }
    }
    let (pdx, pdy) = (dir[0], dir[1]);
    let line_width = params.line_width_clamped();
    let mut dist_f = if flip {
        line_width
            - dist_to_line(
                point,
                [0.5, 0.5 - 0.5 * pdy],
                [0.5 - 1.0 * pdx, 0.5 + 1.5 * pdy],
                [-pdx, -pdy],
            )
    } else {
        dist_to_line(
            point,
            [0.5 + 1.0 * pdx, 0.5 - 0.5 * pdy],
            [0.5, 0.5 + 1.5 * pdy],
            dir,
        )
    };
    if params.cleanup && !flip && similar(params, s.c, s.db) {
        let sim_c_db_ddb = similar(params, s.db, s.ddb);
        let sim_c_db_dd = similar(params, s.db, s.dd);
        let sim_f_ddb = similar(params, s.f, s.ddb);
        if !(sim_c_db_ddb && !sim_c_db_dd && !sim_f_ddb) {
            let dist2 = dist_to_line(
                point,
                [0.5 + 1.0 * pdx, 0.5],
                [0.5 - 1.0 * pdx, 0.5 + 2.0 * pdy],
                dir,
            );
            if dist2 < dist_f {
                dist_f = dist2;
            }
        }
    }
    Some(finish_slice(dist_f, line_width, s.c, s.f, s.d))
}

/// The 45-degree case (not slope-gated in the spec): `f` and `d`
/// share a colour, so a diagonal edge may cut the texel; the flip
/// rules decide which side of the diagonal the centre belongs to,
/// and the cleanup pass widens the line on shallow/steep runs.
fn case_45(params: &CleanRotateParams, point: [f64; 2], dir: [f64; 2], s: &Slice) -> CaseOutcome {
    if !similar(params, s.f, s.d) {
        return None;
    }
    let sim_c_df = similar(params, s.c, s.df);
    let hi_c_f = higher(params, s.c, s.f);
    let mut flip = false;
    if sim_c_df && hi_c_f {
        // Single-pixel diagonal: flip only when neither straight
        // continuation of the centre colour is present.
        if !similar(params, s.c, s.dd) && !similar(params, s.c, s.ff) {
            flip = true;
        }
    } else {
        if hi_c_f {
            flip = true;
        }
        let flanked =
            !similar(params, s.c, s.b) && similar(params, s.b, s.f) && similar(params, s.d, s.u);
        if flanked {
            flip = true;
        }
    }
    let bridged = (similar(params, s.f, s.db)
        && similar(params, s.u, s.f)
        && similar(params, s.f, s.df))
        || (similar(params, s.uf, s.d) && similar(params, s.b, s.d) && similar(params, s.d, s.df));
    if bridged && !sim_c_df {
        flip = true;
    }
    let (pdx, pdy) = (dir[0], dir[1]);
    let line_width = params.line_width_clamped();
    let mut dist_f = if flip {
        line_width
            - dist_to_line(
                point,
                [0.5 + 1.0 * pdx, 0.5 - 1.0 * pdy],
                [0.5 - 1.0 * pdx, 0.5 + 1.0 * pdy],
                [-pdx, -pdy],
            )
    } else {
        dist_to_line(point, [0.5 + 1.0 * pdx, 0.5], [0.5, 0.5 + 1.0 * pdy], dir)
    };
    if params.slope && params.cleanup && !flip {
        let shallow = similar(params, s.c, s.uf)
            && similar(params, s.uf, s.uff)
            && !(similar(params, s.c, s.uf) && similar(params, s.uf, s.ff))
            && !similar(params, s.d, s.uff);
        if shallow {
            let dist2 = dist_to_line(
                point,
                [0.5 + 1.5 * pdx, 0.5],
                [0.5 - 0.5 * pdx, 0.5 + 1.0 * pdy],
                dir,
            );
            if dist2 > dist_f {
                dist_f = dist2;
            }
        }
        let steep = similar(params, s.ddb, s.db)
            && similar(params, s.db, s.c)
            && !(similar(params, s.dd, s.db) && similar(params, s.db, s.c))
            && !similar(params, s.ddb, s.f);
        if steep {
            let dist2 = dist_to_line(
                point,
                [0.5 + 1.0 * pdx, 0.5 - 0.5 * pdy],
                [0.5, 0.5 + 1.5 * pdy],
                dir,
            );
            if dist2 > dist_f {
                dist_f = dist2;
            }
        }
    }
    Some(finish_slice(dist_f, line_width, s.c, s.f, s.d))
}

/// Slope case X: a horizontal run two steps forward (`ff ~ df ~
/// d`) that the centre does not join — the edge passes below the
/// forward texels; the winner is whichever of `ff`/`df` sits
/// closer to `f`.
fn case_x(params: &CleanRotateParams, point: [f64; 2], dir: [f64; 2], s: &Slice) -> CaseOutcome {
    if !params.slope {
        return None;
    }
    let sim_ff_df_d = similar(params, s.ff, s.df) && similar(params, s.df, s.d);
    let sim_ff_df_c = similar(params, s.ff, s.df) && similar(params, s.df, s.c);
    if !(sim_ff_df_d && !sim_ff_df_c && !similar(params, s.uff, s.d)) {
        return None;
    }
    let sim_f_dff = similar(params, s.f, s.dff);
    let hi_f_ff = higher(params, s.f, s.ff);
    let mut flip = false;
    if !(sim_f_dff && hi_f_ff) {
        if hi_f_ff {
            flip = true;
        }
        if similar(params, s.uf, s.ff) && !sim_f_dff && !higher(params, s.f, s.uf) {
            flip = true;
        }
    }
    let (pdx, pdy) = (dir[0], dir[1]);
    let line_width = params.line_width_clamped();
    let dist_f = if flip {
        line_width
            - dist_to_line(
                point,
                [0.5 + 2.5 * pdx, 0.5 - 1.0 * pdy],
                [0.5 + 0.5 * pdx, 0.5],
                [-pdx, -pdy],
            )
    } else {
        dist_to_line(
            point,
            [0.5 + 2.5 * pdx, 0.5],
            [0.5 + 0.5 * pdx, 0.5 + 1.0 * pdy],
            dir,
        )
    };
    Some(finish_slice(dist_f, line_width, s.f, s.ff, s.df))
}

/// Slope case Y: a vertical run two steps down (`f ~ df ~ dd`)
/// that the centre does not join — the edge passes beside the
/// down texels; the winner is whichever of `df`/`dd` sits closer
/// to `d`.
fn case_y(params: &CleanRotateParams, point: [f64; 2], dir: [f64; 2], s: &Slice) -> CaseOutcome {
    if !params.slope {
        return None;
    }
    let sim_f_df_dd = similar(params, s.f, s.df) && similar(params, s.df, s.dd);
    let sim_c_df_dd = similar(params, s.c, s.df) && similar(params, s.df, s.dd);
    if !(sim_f_df_dd && !sim_c_df_dd && !similar(params, s.f, s.ddb)) {
        return None;
    }
    let sim_d_ddf = similar(params, s.d, s.ddf);
    let hi_d_dd = higher(params, s.d, s.dd);
    let mut flip = false;
    if !(sim_d_ddf && hi_d_dd) {
        if hi_d_dd {
            flip = true;
        }
        if similar(params, s.db, s.dd) && !sim_d_ddf && !hi_d_dd {
            flip = true;
        }
    }
    let (pdx, pdy) = (dir[0], dir[1]);
    let line_width = params.line_width_clamped();
    let dist_f = if flip {
        line_width
            - dist_to_line(
                point,
                [0.5, 0.5 + 0.5 * pdy],
                [0.5 - 1.0 * pdx, 0.5 + 2.5 * pdy],
                [-pdx, -pdy],
            )
    } else {
        dist_to_line(
            point,
            [0.5 + 1.0 * pdx, 0.5 + 0.5 * pdy],
            [0.5, 0.5 + 2.5 * pdy],
            dir,
        )
    };
    Some(finish_slice(dist_f, line_width, s.d, s.df, s.dd))
}

/// One directed slice test (the spec's `sliceDist`): the gate,
/// then the cases in the spec's order — A, B, the 45-degree case,
/// X, Y. The first case whose guard matches decides, whether it
/// decides a colour or the sentinel.
fn slice_dist(
    params: &CleanRotateParams,
    point: [f64; 2],
    main_dir: [f64; 2],
    point_dir: [f64; 2],
    s: &Slice,
) -> Option<Colour> {
    if !should_slice(params, s) {
        return None;
    }
    // The spec recentres the sample point into the main direction's
    // frame before the cases measure it against their edge lines.
    let centred = [
        main_dir[0] * (point[0] - 0.5) + 0.5,
        main_dir[1] * (point[1] - 0.5) + 0.5,
    ];
    if let Some(decided) = case_a(params, centred, point_dir, s) {
        return decided;
    }
    if let Some(decided) = case_b(params, centred, point_dir, s) {
        return decided;
    }
    if let Some(decided) = case_45(params, centred, point_dir, s) {
        return decided;
    }
    if let Some(decided) = case_x(params, centred, point_dir, s) {
        return decided;
    }
    if let Some(decided) = case_y(params, centred, point_dir, s) {
        return decided;
    }
    None
}

/// Samples the source at the fractional position the spec's
/// `getPixelFrac` computes: the position is scaled to texel space
/// and rounded to the nearest texel; out-of-bounds reads are fully
/// transparent.
fn sample_frac(src: &RgbaImage, frac_x: f64, frac_y: f64) -> Colour {
    let w = i64::from(src.width());
    let h = i64::from(src.height());
    let ix = (frac_x * f64::from(src.width()) + 0.5).floor() as i64;
    let iy = (frac_y * f64::from(src.height()) + 0.5).floor() as i64;
    if ix < 0 || ix >= w || iy < 0 || iy >= h {
        return [0.0; 4];
    }
    let px = src.pixel(
        u32::try_from(ix).unwrap_or(0),
        u32::try_from(iy).unwrap_or(0),
    );
    [
        f64::from(px[0]) / 255.0,
        f64::from(px[1]) / 255.0,
        f64::from(px[2]) / 255.0,
        f64::from(px[3]) / 255.0,
    ]
}

/// Gathers the directed 21-texel neighbourhood around the texel
/// anchor `(i_fx, i_fy)`, leaning by `(pdir_x, pdir_y)` — the
/// spec's `texOffset` stencil, verbatim.
fn gather_neighbours(
    src: &RgbaImage,
    anchor: (i64, i64),
    pdir: (i64, i64),
    fudge: (f64, f64),
) -> Gathered {
    let tex = |dx: i64, dy: i64| -> Colour {
        let o_x = anchor.0 + dx * pdir.0;
        let o_y = anchor.1 + dy * pdir.1;
        sample_frac(src, o_x as f64 / fudge.0, o_y as f64 / fudge.1)
    };
    Gathered {
        uub: tex(-1, -2),
        uu: tex(0, -2),
        uuf: tex(1, -2),
        ubb: tex(-2, -2),
        ub: tex(-1, -1),
        u: tex(0, -1),
        uf: tex(1, -1),
        uff: tex(2, -1),
        bb: tex(-2, 0),
        b: tex(-1, 0),
        c: tex(0, 0),
        f: tex(1, 0),
        ff: tex(2, 0),
        dbb: tex(-2, 1),
        db: tex(-1, 1),
        d: tex(0, 1),
        df: tex(1, 1),
        dff: tex(2, 1),
        ddb: tex(-1, 2),
        dd: tex(0, 2),
        ddf: tex(1, 2),
    }
}

/// Decides one output pixel's colour: the centre texel, then the
/// three directed slice tests in the spec's order — centre frame,
/// back frame (x-mirrored), up frame (y-mirrored) — each threading
/// the running colour in as its centre.
fn decide_pixel(
    src: &RgbaImage,
    params: &CleanRotateParams,
    out_pos: (u32, u32),
    frame: &RotationFrame,
) -> Colour {
    let dx = (f64::from(out_pos.0) + frame.min_x) - frame.centre_x;
    let dy = (f64::from(out_pos.1) + frame.min_y) - frame.centre_y;
    let rx = frame.cos_a * dx + frame.sin_a * dy + frame.centre_x;
    let ry = -frame.sin_a * dx + frame.cos_a * dy + frame.centre_y;
    let f_x = (rx / frame.width) * frame.fudge.0;
    let f_y = (ry / frame.height) * frame.fudge.1;
    let frac = [f_x - f_x.floor(), f_y - f_y.floor()];
    let anchor = (f_x.ceil() as i64, f_y.ceil() as i64);
    let pdir = (
        (frac[0] + 0.5).floor() as i64 * 2 - 1,
        (frac[1] + 0.5).floor() as i64 * 2 - 1,
    );
    let g = gather_neighbours(src, anchor, pdir, frame.fudge);
    let point_dir = [pdir.0 as f64, pdir.1 as f64];
    let mut colour = g.c;
    let centre_frame = Slice {
        ub: g.ub,
        u: g.u,
        uf: g.uf,
        uff: g.uff,
        b: g.b,
        c: g.c,
        f: g.f,
        ff: g.ff,
        db: g.db,
        d: g.d,
        df: g.df,
        dff: g.dff,
        ddb: g.ddb,
        dd: g.dd,
        ddf: g.ddf,
    };
    if let Some(decided) = slice_dist(params, frac, [1.0, 1.0], point_dir, &centre_frame) {
        colour = decided;
    }
    let back_frame = Slice {
        ub: g.uf,
        u: g.u,
        uf: g.ub,
        uff: g.ubb,
        b: g.f,
        c: colour,
        f: g.b,
        ff: g.bb,
        db: g.df,
        d: g.d,
        df: g.db,
        dff: g.dbb,
        ddb: g.ddf,
        dd: g.dd,
        ddf: g.ddb,
    };
    if let Some(decided) = slice_dist(params, frac, [-1.0, 1.0], point_dir, &back_frame) {
        colour = decided;
    }
    let up_frame = Slice {
        ub: g.db,
        u: g.d,
        uf: g.df,
        uff: g.dff,
        b: g.b,
        c: colour,
        f: g.f,
        ff: g.ff,
        db: g.ub,
        d: g.u,
        df: g.uf,
        dff: g.uff,
        ddb: g.uub,
        dd: g.uu,
        ddf: g.uuf,
    };
    if let Some(decided) = slice_dist(params, frac, [1.0, -1.0], point_dir, &up_frame) {
        colour = decided;
    }
    colour
}

/// The rotation's fixed geometry: source dimensions, centre, the
/// angle's cosine/sine, the rotated frame's origin, and the
/// spec's `+0.0001` sampling fudge.
struct RotationFrame {
    width: f64,
    height: f64,
    centre_x: f64,
    centre_y: f64,
    cos_a: f64,
    sin_a: f64,
    min_x: f64,
    min_y: f64,
    fudge: (f64, f64),
}

/// Quantises a working colour back to bytes with the spec's
/// rounding (`floor(channel * 255 + 0.5)`).
fn quantise(colour: Colour) -> Rgba {
    let mut out = TRANSPARENT;
    for (slot, channel) in out.iter_mut().zip(colour.iter()) {
        let q = (channel * 255.0 + 0.5).floor();
        debug_assert!(
            (0.0..=255.0).contains(&q),
            "quantised channel in byte range"
        );
        *slot = q as u8;
    }
    out
}

/// Rotates `src` by `angle_deg` degrees with the CleanEdge
/// cluster-preserving mechanism (see the module docs).
///
/// The output raster is sized to the rotated image's bounding box
/// (`ceil` of the rotated corner extents, at least 1×1), and the
/// returned offsets place it in the source's rotated frame.
/// Deterministic: the same image, angle, and parameters always
/// produce a byte-identical result.
///
/// # Errors
///
/// Returns [`PixelsError::NonFiniteAngle`] for a NaN or infinite
/// angle, and [`PixelsError::PixelBudgetExceeded`] if the rotated
/// bounding box would exceed [`IMAGE_PIXEL_COUNT_MAX`] pixels.
pub fn clean_rotate(
    src: &RgbaImage,
    angle_deg: f64,
    params: &CleanRotateParams,
) -> Result<RotatedImage, PixelsError> {
    if !angle_deg.is_finite() {
        return Err(PixelsError::NonFiniteAngle { angle_deg });
    }
    let width = f64::from(src.width());
    let height = f64::from(src.height());
    let (centre_x, centre_y) = (width * 0.5, height * 0.5);
    let rad = angle_deg.to_radians();
    let (cos_a, sin_a) = (rad.cos(), rad.sin());
    let corners = [
        [-centre_x, -centre_y],
        [width - centre_x, -centre_y],
        [-centre_x, height - centre_y],
        [width - centre_x, height - centre_y],
    ];
    let (mut min_x, mut min_y) = (f64::INFINITY, f64::INFINITY);
    let (mut max_x, mut max_y) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
    for corner in corners {
        let rx = cos_a * corner[0] + sin_a * corner[1] + centre_x;
        let ry = -sin_a * corner[0] + cos_a * corner[1] + centre_y;
        min_x = min_x.min(rx);
        min_y = min_y.min(ry);
        max_x = max_x.max(rx);
        max_y = max_y.max(ry);
    }
    let out_w = (max_x - min_x).ceil().max(1.0);
    let out_h = (max_y - min_y).ceil().max(1.0);
    let out_pixels = out_w * out_h;
    if out_pixels > IMAGE_PIXEL_COUNT_MAX as f64 {
        return Err(PixelsError::PixelBudgetExceeded {
            pixels: out_pixels as usize,
            max: IMAGE_PIXEL_COUNT_MAX,
        });
    }
    let frame = RotationFrame {
        width,
        height,
        centre_x,
        centre_y,
        cos_a,
        sin_a,
        min_x,
        min_y,
        fudge: (width + 0.0001, height + 0.0001),
    };
    let (out_w, out_h) = (out_w as u32, out_h as u32);
    let mut pixels = Vec::with_capacity(out_pixels as usize);
    for out_y in 0..out_h {
        for out_x in 0..out_w {
            let colour = decide_pixel(src, params, (out_x, out_y), &frame);
            pixels.push(quantise(colour));
        }
    }
    Ok(RotatedImage {
        image: RgbaImage::new(out_w, out_h, pixels)?,
        offset_x: min_x,
        offset_y: min_y,
    })
}
