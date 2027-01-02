// pressure.glsl — GPU mirror of the ONE pressure home in
// pressure.rs. The constants below are asserted equal to the Rust
// constants by test; the formula must not drift from SPEC.md.
const float BUMP_HW_BEFORE = 1.2;
const float BUMP_HW_AFTER = 0.8;

float bumpPressure(float d, float total, float peak, float exponent, float minV, float maxV) {
    if (total <= 0.0) {
        return maxV;
    }
    float pd = peak * total;
    float hw = total * 0.5;
    float x;
    if (d < pd) {
        x = (d - pd) / (hw * BUMP_HW_BEFORE);
    } else {
        x = (d - pd) / (hw * BUMP_HW_AFTER);
    }
    return minV + (maxV - minV) / (1.0 + pow(abs(x), exponent));
}

// Custom pressure: a 257-entry table texture sampled at t * 256.
float customPressure(sampler2D table, float d, float total) {
    float t = total > 0.0 ? clamp(d / total, 0.0, 1.0) : 0.0;
    return texture(table, vec2(t, 0.5)).r;
}

float linearPressure(float d, float total, float minV, float maxV) {
    float t = total > 0.0 ? clamp(d / total, 0.0, 1.0) : 0.0;
    return minV + (maxV - minV) * t;
}
