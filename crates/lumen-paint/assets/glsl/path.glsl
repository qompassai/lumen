// path.glsl — path-piece evaluation shared by the dot and stamp
// paths: a piece is a straight run or an arc with a turn rate, and a
// step is addressed by arc-length distance along the piece.

// Straight piece: point and heading at distance s (clamped).
vec2 linePoint(vec2 from, vec2 to, float s, out float heading) {
    float len = length(to - from);
    float t = len > 0.0 ? clamp(s / len, 0.0, 1.0) : 0.0;
    heading = atan(to.y - from.y, to.x - from.x);
    return mix(from, to, t);
}

// Arc piece: centre, radius, start angle, sweep (radians).
vec2 arcPoint(vec2 center, float radius, float start, float sweep, float s, out float heading) {
    float len = abs(sweep) * radius;
    float t = len > 0.0 ? clamp(s / len, 0.0, 1.0) : 0.0;
    float ang = start + sweep * t;
    heading = sweep >= 0.0 ? ang + 1.5707963267948966 : ang - 1.5707963267948966;
    return center + radius * vec2(cos(ang), sin(ang));
}
