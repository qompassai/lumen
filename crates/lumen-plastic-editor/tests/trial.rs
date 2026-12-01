//! The doctrine trial: one paint-document character given a
//! breathing + sway loop through the Plastic route, authored
//! twice — once as exact data through `lumen-plastic` (the code
//! surface) and once by hand through the editor's command path
//! (the same public execute path the Slint surface calls). The
//! two paths must produce the same frozen document,
//! byte-identical — and the frozen loop must actually move.

use lumen_plastic::{
    AngleKey, Animation, Bone, BoneTrack, Mesh, Puppet, RootKey, SourceBinding, VertexWeights,
    WeightEntry, grid_mesh,
};
use lumen_plastic_editor::{
    Command, Editor, cmd_generate_grid, cmd_paint_rigidity, cmd_paint_weight, cmd_set_angle_key,
    cmd_set_root_key,
};

const FRAMES: i64 = 48;

fn source() -> SourceBinding {
    SourceBinding {
        asset_id: "trial/breather".to_string(),
        sha256: "a".repeat(64),
        width: 240,
        height: 240,
    }
}

fn bones() -> Vec<Bone> {
    let up = -std::f64::consts::FRAC_PI_2;
    vec![
        Bone {
            id: "hips".to_string(),
            parent: None,
            rest_head: [120.0, 180.0],
            rest_angle: up,
            length: 40.0,
            angle_min: -0.06,
            angle_max: 0.06,
        },
        Bone {
            id: "chest".to_string(),
            parent: Some(0),
            rest_head: [120.0, 140.0],
            rest_angle: up,
            length: 40.0,
            angle_min: -0.08,
            angle_max: 0.08,
        },
        Bone {
            id: "head".to_string(),
            parent: Some(1),
            rest_head: [120.0, 100.0],
            rest_angle: up,
            length: 30.0,
            angle_min: -0.05,
            angle_max: 0.05,
        },
    ]
}

/// Weight assignment by vertex row (the grid is 4 cols x 5 rows
/// over the body rect, so rows sit at y = 40, 72, 104, 136, 168,
/// 200): head rows to the head bone, a blended chest row, hips
/// at the base.
fn weights_for(vertex: usize, mesh: &Mesh) -> VertexWeights {
    let y = mesh.vertices[vertex][1];
    let entries: Vec<(u32, f64)> = if y <= 88.0 {
        vec![(2, 1.0)]
    } else if y <= 120.0 {
        vec![(1, 0.5), (2, 0.5)]
    } else if y <= 152.0 {
        vec![(1, 1.0)]
    } else if y <= 184.0 {
        vec![(0, 0.5), (1, 0.5)]
    } else {
        vec![(0, 1.0)]
    };
    VertexWeights {
        entries: entries
            .into_iter()
            .map(|(bone, weight)| WeightEntry { bone, weight })
            .collect(),
    }
}

fn rigidity_for(vertex: usize, mesh: &Mesh) -> f64 {
    let y = mesh.vertices[vertex][1];
    if y >= 200.0 {
        0.6 // planted base
    } else if y <= 40.0 {
        0.2 // crown of the head, steadier
    } else {
        0.0
    }
}

fn animation() -> Animation {
    Animation {
        bone_tracks: vec![
            BoneTrack {
                bone: 0, // hips sway
                keys: vec![
                    AngleKey {
                        frame: 0,
                        offset: -0.03,
                    },
                    AngleKey {
                        frame: 24,
                        offset: 0.03,
                    },
                    AngleKey {
                        frame: 48,
                        offset: -0.03,
                    },
                ],
            },
            BoneTrack {
                bone: 1, // chest breath
                keys: vec![
                    AngleKey {
                        frame: 0,
                        offset: 0.0,
                    },
                    AngleKey {
                        frame: 16,
                        offset: 0.045,
                    },
                    AngleKey {
                        frame: 40,
                        offset: 0.0,
                    },
                    AngleKey {
                        frame: 48,
                        offset: 0.0,
                    },
                ],
            },
        ],
        root_keys: vec![
            RootKey {
                frame: 0,
                offset: [0.0, 0.0],
            },
            RootKey {
                frame: 16,
                offset: [0.0, -1.5],
            },
            RootKey {
                frame: 40,
                offset: [0.0, 0.0],
            },
            RootKey {
                frame: 48,
                offset: [0.0, 0.0],
            },
        ],
    }
}

/// Path A: authored as data, directly against the model.
fn author_as_data() -> Puppet {
    let mesh = grid_mesh(60.0, 40.0, 120.0, 160.0, 4, 5);
    let weights = (0..mesh.vertices.len())
        .map(|v| weights_for(v, &mesh))
        .collect();
    let rigidity = (0..mesh.vertices.len())
        .map(|v| rigidity_for(v, &mesh))
        .collect();
    let mut puppet = Puppet {
        format: lumen_plastic::PLASTIC_FORMAT.to_string(),
        name: "breather".to_string(),
        source: source(),
        mesh,
        bones: bones(),
        weights,
        rigidity,
        animation: animation(),
        freeze: None,
    };
    puppet.freeze().unwrap();
    puppet
}

/// Path B: authored by hand, through the command stack — the
/// identical public path the Slint surface's gestures take.
fn author_by_hand() -> Puppet {
    let mut ed = Editor::new(Puppet::blank("breather", source()));
    ed.execute(cmd_generate_grid(
        ed.document(),
        60.0,
        40.0,
        120.0,
        160.0,
        4,
        5,
    ))
    .unwrap();
    for bone in bones() {
        ed.execute(Command::AddBone { bone }).unwrap();
    }
    let mesh = ed.document().mesh.clone();
    for v in 0..mesh.vertices.len() {
        let target = weights_for(v, &mesh);
        if target.entries.len() == 1 && target.entries[0].weight == 1.0 {
            // Single-bone vertices go through the paint helper.
            ed.execute(
                cmd_paint_weight(ed.document(), v as u32, target.entries[0].bone, 1.0).unwrap(),
            )
            .unwrap();
        } else {
            ed.execute(Command::SetVertexWeights {
                vertex: v as u32,
                before: ed.document().weights[v].clone(),
                after: target,
            })
            .unwrap();
        }
        let rigidity = rigidity_for(v, &mesh);
        if rigidity != 0.0 {
            ed.execute(cmd_paint_rigidity(ed.document(), v as u32, rigidity))
                .unwrap();
        }
    }
    let anim = animation();
    for track in &anim.bone_tracks {
        for key in &track.keys {
            ed.execute(cmd_set_angle_key(
                ed.document(),
                track.bone,
                key.frame,
                Some(key.offset),
            ))
            .unwrap();
        }
    }
    for key in &anim.root_keys {
        ed.execute(cmd_set_root_key(ed.document(), key.frame, Some(key.offset)))
            .unwrap();
    }
    ed.freeze().unwrap();
    ed.document().clone()
}

#[test]
fn hand_and_code_paths_freeze_byte_identically() {
    let data = author_as_data();
    let hand = author_by_hand();
    assert_eq!(
        data, hand,
        "the two authoring paths must build the same document"
    );
    assert_eq!(
        data.to_canonical_bytes(),
        hand.to_canonical_bytes(),
        "and freeze byte-identically"
    );
    data.verify_freeze().unwrap();
    hand.verify_freeze().unwrap();
}

#[test]
fn the_loop_moves_and_stays_within_limits() {
    let puppet = author_as_data();
    let rest = puppet.evaluate(0);
    let mut max_displacement = 0.0f64;
    for frame in 0..FRAMES {
        let eval = puppet.evaluate(frame);
        assert!(
            eval.limit_events.is_empty(),
            "frame {frame} tripped a limit: {:?}",
            eval.limit_events
        );
        for (posed, rest_v) in eval.vertices.iter().zip(&puppet.mesh.vertices) {
            let d = ((posed[0] - rest_v[0]).powi(2) + (posed[1] - rest_v[1]).powi(2)).sqrt();
            max_displacement = max_displacement.max(d);
        }
    }
    assert!(
        max_displacement > 0.5,
        "the breathing + sway loop must actually move the mesh (max {max_displacement})"
    );
    // The loop closes: frame 48 poses identically to frame 0.
    let closed = puppet.evaluate(FRAMES);
    for (a, b) in closed.vertices.iter().zip(&rest.vertices) {
        assert!((a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9);
    }
    // Twin-run: the whole loop renders identically twice.
    let render = |p: &Puppet| -> String {
        let mut out = String::new();
        for frame in 0..=FRAMES {
            for v in &p.evaluate(frame).vertices {
                out.push_str(&lumen_plastic::canonical::fmt_f64(v[0]));
                out.push(',');
                out.push_str(&lumen_plastic::canonical::fmt_f64(v[1]));
                out.push(';');
            }
        }
        out
    };
    assert_eq!(render(&puppet), render(&puppet));
}
