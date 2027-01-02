// pressure.wgsl — WGSL mirror of the ONE pressure home in
// pressure.rs. Constants asserted equal to the Rust home by test.
const BUMP_HW_BEFORE: f32 = 1.2;
const BUMP_HW_AFTER: f32 = 0.8;

fn bump_pressure(d: f32, total: f32, peak: f32, exponent: f32, min_v: f32, max_v: f32) -> f32 {
    if (total <= 0.0) {
        return max_v;
    }
    let pd = peak * total;
    let hw = total * 0.5;
    var x: f32;
    if (d < pd) {
        x = (d - pd) / (hw * BUMP_HW_BEFORE);
    } else {
        x = (d - pd) / (hw * BUMP_HW_AFTER);
    }
    return min_v + (max_v - min_v) / (1.0 + pow(abs(x), exponent));
}

fn linear_pressure(d: f32, total: f32, min_v: f32, max_v: f32) -> f32 {
    let t = select(0.0, clamp(d / total, 0.0, 1.0), total > 0.0);
    return min_v + (max_v - min_v) * t;
}
