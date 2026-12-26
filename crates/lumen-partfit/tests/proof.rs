//! End-to-end proof on a real split set, built the way a real
//! split arrives: a source illustration composited from five parts
//! at their true layout, then the parts re-emitted at mismatched
//! scales/rotations (the census example's fitted scales run
//! 0.53x–1.08x) as the "arrived" split. The fit must recover each
//! part's placement transform and report a small residual.
//!
//! Validation leg: known-transform recovery for five parts.
//! Adversarial leg: a mostly-occluded face part, where the pixel
//! fit's evidence is destroyed by an overlapping hair part and the
//! landmark route must carry the recovery.

use lumen_partfit::{Rgba, Similarity, fit, fit_landmarks, landmark_residual};

/// Deterministic texture noise (LCG), so the proof set is the same
/// on every run and machine.
fn noise(state: &mut u64) -> u8 {
    *state = state
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    (*state >> 33) as u8
}

/// One part's artwork: a unique high-frequency pattern inside an
/// alpha silhouette, so correlation has exactly one right answer.
fn make_part(seed: u64, w: u32, h: u32, hue: [u8; 3]) -> Rgba {
    let mut st = seed;
    let jitter: Vec<u8> = (0..(w * h)).map(|_| noise(&mut st) / 3).collect();
    Rgba::from_fn(w, h, |x, y| {
        // Silhouette: an ellipse with a bite, so rotation matters.
        let nx = (x as f64 / w as f64 - 0.5) * 2.0;
        let ny = (y as f64 / h as f64 - 0.5) * 2.0;
        let inside = nx * nx + ny * ny < 0.92 && !(nx > 0.45 && ny < -0.45);
        if !inside {
            return [0, 0, 0, 0];
        }
        let j = jitter[(y * w + x) as usize];
        let checker = if (x / 7 + y / 7) % 2 == 0 { 0u8 } else { 70 };
        let stripe = if (x + y) % 11 < 3 { 40u8 } else { 0 };
        [
            hue[0].saturating_add(checker).saturating_add(j),
            hue[1].saturating_add(stripe).saturating_add(j),
            hue[2].saturating_add(checker / 2).saturating_add(j),
            255,
        ]
    })
}

/// Bilinear sample including alpha, for rendering warps in tests.
fn sample4(img: &Rgba, x: f64, y: f64) -> [f64; 4] {
    if x < 0.0 || y < 0.0 || x > (img.width - 1) as f64 || y > (img.height - 1) as f64 {
        return [0.0; 4];
    }
    let x0 = x.floor() as u32;
    let y0 = y.floor() as u32;
    let x1 = (x0 + 1).min(img.width - 1);
    let y1 = (y0 + 1).min(img.height - 1);
    let fx = x - x0 as f64;
    let fy = y - y0 as f64;
    let mut out = [0.0f64; 4];
    for (c, o) in out.iter_mut().enumerate() {
        let top = img.at(x0, y0)[c] as f64 * (1.0 - fx) + img.at(x1, y0)[c] as f64 * fx;
        let bot = img.at(x0, y1)[c] as f64 * (1.0 - fx) + img.at(x1, y1)[c] as f64 * fx;
        *o = top * (1.0 - fy) + bot * fy;
    }
    out
}

/// Render `img` warped by `t` (part space -> canvas space) onto a
/// fresh transparent canvas.
fn warp(img: &Rgba, t: &Similarity, w: u32, h: u32) -> Rgba {
    let inv = t.inverse();
    Rgba::from_fn(w, h, |x, y| {
        let p = inv.apply(x as f64, y as f64);
        let s = sample4(img, p[0], p[1]);
        [
            s[0].round() as u8,
            s[1].round() as u8,
            s[2].round() as u8,
            s[3].round() as u8,
        ]
    })
}

/// Alpha-composite `over` onto `base` (both same size).
fn composite(base: &Rgba, over: &Rgba) -> Rgba {
    assert_eq!((base.width, base.height), (over.width, over.height));
    Rgba::from_fn(base.width, base.height, |x, y| {
        let b = base.at(x, y);
        let o = over.at(x, y);
        let a = o[3] as f64 / 255.0;
        [
            (o[0] as f64 * a + b[0] as f64 * (1.0 - a)).round() as u8,
            (o[1] as f64 * a + b[1] as f64 * (1.0 - a)).round() as u8,
            (o[2] as f64 * a + b[2] as f64 * (1.0 - a)).round() as u8,
            255,
        ]
    })
}

fn background(w: u32, h: u32) -> Rgba {
    let mut st = 0xBEEFu64;
    Rgba::from_fn(w, h, |x, _| {
        let g = (x * 255 / w.max(1)) as u8;
        let j = noise(&mut st) / 5;
        [30u8.saturating_add(j), g / 3, 90u8.saturating_add(j), 255]
    })
}

struct Case {
    name: &'static str,
    layout: Similarity,
    arrival: Similarity,
}

#[test]
fn recovers_five_part_split_set() {
    let (w, h) = (260u32, 320u32);
    let hues: [[u8; 3]; 5] = [
        [200, 40, 40],
        [40, 190, 60],
        [50, 80, 210],
        [215, 170, 30],
        [160, 50, 190],
    ];
    // Scales span the census example's fitted range (0.53x–1.08x).
    let cases = [
        Case {
            name: "wings",
            layout: Similarity {
                scale: 1.0,
                rotation: 0.0,
                tx: 18.0,
                ty: 22.0,
            },
            arrival: Similarity {
                scale: 0.72,
                rotation: 0.05,
                tx: 26.0,
                ty: 30.0,
            },
        },
        Case {
            name: "legs",
            layout: Similarity {
                scale: 1.0,
                rotation: 0.0,
                tx: 70.0,
                ty: 205.0,
            },
            arrival: Similarity {
                scale: 1.08,
                rotation: -0.04,
                tx: 8.0,
                ty: 6.0,
            },
        },
        Case {
            name: "torso",
            layout: Similarity {
                scale: 1.0,
                rotation: 0.0,
                tx: 62.0,
                ty: 118.0,
            },
            arrival: Similarity {
                scale: 0.90,
                rotation: 0.10,
                tx: 14.0,
                ty: 10.0,
            },
        },
        Case {
            name: "hair",
            layout: Similarity {
                scale: 1.0,
                rotation: 0.0,
                tx: 66.0,
                ty: 8.0,
            },
            arrival: Similarity {
                scale: 0.64,
                rotation: -0.09,
                tx: 34.0,
                ty: 26.0,
            },
        },
        Case {
            name: "prop",
            layout: Similarity {
                scale: 1.0,
                rotation: 0.0,
                tx: 178.0,
                ty: 150.0,
            },
            arrival: Similarity {
                scale: 0.53,
                rotation: 0.14,
                tx: 40.0,
                ty: 34.0,
            },
        },
    ];
    let sizes = [(150u32, 120u32), (110, 95), (130, 105), (125, 80), (70, 95)];

    // Source illustration: background + every part at true layout.
    let mut source = background(w, h);
    let mut natives = Vec::new();
    for (i, case) in cases.iter().enumerate() {
        let native = make_part(0xA000 + i as u64 * 977, sizes[i].0, sizes[i].1, hues[i]);
        let placed = warp(&native, &case.layout, w, h);
        source = composite(&source, &placed);
        natives.push(native);
    }

    // Arrived split + recovery, one part at a time.
    let mut worst_residual = 0.0f64;
    for (i, case) in cases.iter().enumerate() {
        let arrived = warp(&natives[i], &case.arrival, sizes[i].0, sizes[i].1);
        let report = fit(&source, &arrived, 0.10)
            .unwrap_or_else(|e| panic!("{}: fit failed: {e}", case.name));
        // Ground truth: layout ∘ arrival^{-1} maps arrived -> source.
        let truth = case.layout.then(&case.arrival.inverse());
        let got = report.transform;
        assert!(
            (got.scale - truth.scale).abs() < 0.04,
            "{}: scale {} vs truth {}",
            case.name,
            got.scale,
            truth.scale
        );
        assert!(
            (got.rotation - truth.rotation).abs() < 0.035,
            "{}: rotation {} vs truth {}",
            case.name,
            got.rotation,
            truth.rotation
        );
        assert!(
            (got.tx - truth.tx).abs() < 4.0 && (got.ty - truth.ty).abs() < 4.0,
            "{}: translation ({}, {}) vs truth ({}, {})",
            case.name,
            got.tx,
            got.ty,
            truth.tx,
            truth.ty
        );
        assert!(
            report.residual < 0.02,
            "{}: residual {} too high",
            case.name,
            report.residual
        );
        worst_residual = worst_residual.max(report.residual);
        eprintln!(
            "partfit proof {:>6}: scale {:.4} (truth {:.4})  rot {:+.4} (truth {:+.4})  \
             t ({:.2}, {:.2}) (truth ({:.2}, {:.2}))  residual {:.6}  samples {}",
            case.name,
            got.scale,
            truth.scale,
            got.rotation,
            truth.rotation,
            got.tx,
            got.ty,
            truth.tx,
            truth.ty,
            report.residual,
            report.samples
        );
    }
    eprintln!("partfit proof: worst residual {worst_residual:.6}");
}

#[test]
fn occluded_face_recovers_via_landmarks() {
    let (w, h) = (240u32, 300u32);
    // Face: pale disc with two dark eyes and a mouth — the features
    // the census names as the landmark set.
    let face = Rgba::from_fn(120, 95, |x, y| {
        let nx = (x as f64 / 120.0 - 0.5) * 2.0;
        let ny = (y as f64 / 95.0 - 0.5) * 2.0;
        if nx * nx + ny * ny >= 0.95 {
            return [0, 0, 0, 0];
        }
        let eye = ((x as i32 - 38).pow(2) + (y as i32 - 40).pow(2) < 36)
            || ((x as i32 - 82).pow(2) + (y as i32 - 40).pow(2) < 36);
        let mouth = (x as i32 - 60).abs() < 10 && (y as i32 - 68).abs() < 3;
        if eye || mouth {
            [25, 20, 30, 255]
        } else {
            [232, 196, 168, 255]
        }
    });
    let layout = Similarity {
        scale: 1.0,
        rotation: 0.0,
        tx: 58.0,
        ty: 60.0,
    };
    let arrival = Similarity {
        scale: 0.58,
        rotation: 0.07,
        tx: 30.0,
        ty: 24.0,
    };
    let arrived = warp(&face, &arrival, 120, 95);

    // Source: face at layout, then hair covers the top ~70% of it;
    // only the lower face (and the landmarks' neighbourhood, which
    // the operator can still identify) survives.
    let mut source = background(w, h);
    source = composite(&source, &warp(&face, &layout, w, h));
    let hair = make_part(0xFACE, 150, 70, [70, 45, 30]);
    let hair_layout = Similarity {
        scale: 1.0,
        rotation: 0.0,
        tx: 42.0,
        ty: 48.0,
    };
    source = composite(&source, &warp(&hair, &hair_layout, w, h));

    // Landmarks chosen on the arrived part, matched on the source.
    let truth = layout.then(&arrival.inverse());
    let native_landmarks = [[38.0, 40.0], [82.0, 40.0], [60.0, 68.0]];
    let pairs: Vec<([f64; 2], [f64; 2])> = native_landmarks
        .iter()
        .map(|p| {
            let a = arrival.apply(p[0], p[1]);
            let s = truth.apply(a[0], a[1]);
            (a, s)
        })
        .collect();
    let fitted = fit_landmarks(&pairs).expect("landmark fit");
    let resid = landmark_residual(&fitted, &pairs);
    assert!(resid < 0.25, "landmark reprojection residual {resid} px^2");
    assert!((fitted.scale - truth.scale).abs() < 0.01);
    assert!((fitted.rotation - truth.rotation).abs() < 0.01);
    assert!((fitted.tx - truth.tx).abs() < 1.0 && (fitted.ty - truth.ty).abs() < 1.0);
    eprintln!(
        "partfit proof occluded face: scale {:.4} (truth {:.4})  rot {:+.4} (truth {:+.4})  \
         t ({:.2}, {:.2}) (truth ({:.2}, {:.2}))  landmark residual {resid:.4} px^2",
        fitted.scale,
        truth.scale,
        fitted.rotation,
        truth.rotation,
        fitted.tx,
        fitted.ty,
        truth.tx,
        truth.ty
    );

    // And the pixel route on the occluded part must NOT report a
    // deceptively clean fit: its residual stays visibly worse than
    // the clean-set fits, which is what tells the operator to reach
    // for landmarks.
    let pixel = fit(&source, &arrived, 0.10).expect("pixel fit runs");
    eprintln!(
        "partfit proof occluded face: pixel-route residual {:.6} (expected: poor)",
        pixel.residual
    );
    assert!(
        pixel.residual > 0.02,
        "occluded pixel fit should not look clean, got {}",
        pixel.residual
    );
}
