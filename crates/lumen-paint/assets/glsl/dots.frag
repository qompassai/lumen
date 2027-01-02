#version 450
// dots.frag — soft procedural dot; for markers a stadium-SDF flat
// nib. Accumulates into the brush mask (alpha-over in the mask is
// done by blending: src alpha, one-minus-src-alpha).
layout(location = 0) in float vAlpha;
layout(location = 1) in float vRadius;
layout(location = 2) in float vHeading;

layout(location = 0) out vec4 outMask;

layout(push_constant) uniform Push {
    vec2 canvasSize;
    float sharpness;
    float grain;
    float markerTip; // >= 0 selects the marker nib; thickness fraction
    float seed;
} push;

float hash12(vec2 p) {
    vec3 p3 = fract(vec3(p.xyx) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

void main() {
    vec2 pc = gl_PointCoord * 2.0 - 1.0; // -1..1 across the point
    float a;
    if (push.markerTip >= 0.0) {
        // Stadium SDF: axis perpendicular to travel in point space.
        float halfLen = 1.0 - push.markerTip;
        float capR = max(push.markerTip, 0.05);
        float du = max(abs(pc.y) - halfLen, 0.0);
        float sdf = length(vec2(du, pc.x)) - capR;
        float feather = (1.0 - push.sharpness) + 0.1;
        a = 1.0 - smoothstep(0.0, feather, sdf);
    } else {
        float q = length(pc);
        a = 1.0 - smoothstep(push.sharpness, 1.0, q);
    }
    // Paper specks: hashed sparse pits soak up ink.
    float speck = hash12(floor(gl_FragCoord.xy) + push.seed);
    a *= 1.0 - push.grain * speck;
    outMask = vec4(vec3(1.0), a * vAlpha);
}
