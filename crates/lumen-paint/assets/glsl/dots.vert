#version 450
// dots.vert — one point per walked step. The step record carries
// centre, radius, alpha, heading and the marker nib parameters;
// pressure has already been folded into radius/alpha on the CPU
// record queue (pressure.glsl is the shared formula home).
layout(location = 0) in vec2 inPos;
layout(location = 1) in float inRadius;
layout(location = 2) in float inAlpha;
layout(location = 3) in float inHeading;

layout(location = 0) out float vAlpha;
layout(location = 1) out float vRadius;
layout(location = 2) out float vHeading;

layout(push_constant) uniform Push {
    vec2 canvasSize;
} push;

void main() {
    vec2 ndc = (inPos / push.canvasSize) * 2.0 - 1.0;
    gl_Position = vec4(ndc.x, -ndc.y, 0.0, 1.0);
    gl_PointSize = inRadius * 2.0;
    vAlpha = inAlpha;
    vRadius = inRadius;
    vHeading = inHeading;
}
