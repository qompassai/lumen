// path.wgsl — path-piece evaluation: straight runs and arcs with a
// turn rate, addressed by arc-length distance along the piece.
struct PiecePoint {
    pos: vec2<f32>,
    heading: f32,
}

fn line_point(from: vec2<f32>, to: vec2<f32>, s: f32) -> PiecePoint {
    let len = length(to - from);
    let t = select(0.0, clamp(s / len, 0.0, 1.0), len > 0.0);
    return PiecePoint(mix(from, to, t), atan2(to.y - from.y, to.x - from.x));
}

fn arc_point(center: vec2<f32>, radius: f32, start: f32, sweep: f32, s: f32) -> PiecePoint {
    let len = abs(sweep) * radius;
    let t = select(0.0, clamp(s / len, 0.0, 1.0), len > 0.0);
    let ang = start + sweep * t;
    let heading = select(ang - 1.5707963267948966, ang + 1.5707963267948966, sweep >= 0.0);
    return PiecePoint(center + radius * vec2<f32>(cos(ang), sin(ang)), heading);
}
