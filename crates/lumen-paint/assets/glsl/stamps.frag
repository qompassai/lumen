#version 450
// stamps.frag — sample the tip texture; its alpha is the ink
// density, its RGB is forced white at upload time.
layout(location = 0) in vec2 vUv;
layout(location = 1) in float vAlpha;

layout(location = 0) out vec4 outMask;

layout(set = 0, binding = 0) uniform sampler2D tipTexture;

void main() {
    float density = texture(tipTexture, vUv).a;
    outMask = vec4(vec3(1.0), density * vAlpha);
}
