#version 450
// stamps.vert — one textured quad (two triangles) per walked step,
// generated from the corner index; the step record carries centre,
// radius, alpha and rotation. Tip texture alpha is the ink density.
layout(location = 0) in vec2 inPos;
layout(location = 1) in float inRadius;
layout(location = 2) in float inAlpha;
layout(location = 3) in float inRotation;

layout(location = 0) out vec2 vUv;
layout(location = 1) out float vAlpha;

layout(push_constant) uniform Push {
    vec2 canvasSize;
} push;

void main() {
    // Corner from gl_VertexIndex: 0..5 over two triangles.
    vec2 corner = vec2(float((gl_VertexIndex << 1) & 2), float(gl_VertexIndex & 2)) - 1.0;
    float c = cos(inRotation);
    float s = sin(inRotation);
    vec2 local = vec2(corner.x * c - corner.y * s, corner.x * s + corner.y * c);
    vec2 pos = inPos + local * inRadius;
    vec2 ndc = (pos / push.canvasSize) * 2.0 - 1.0;
    gl_Position = vec4(ndc.x, -ndc.y, 0.0, 1.0);
    vUv = corner * 0.5 + 0.5;
    vAlpha = inAlpha;
}
