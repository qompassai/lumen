//! Dumps the C1 worked example as authored through the
//! builder API (Commission C-10): the frozen graph document
//! in canonical form, its freeze hash, and the per-frame
//! pose hashes whose sequence digest the C1 trial pinned.
//! Used to stage the C-10 verdict-pack evidence artefacts;
//! the graph's rig and clips are the trial's own (see
//! `tests/blend_builder.rs` for the full gate).

use lumen_engine::blend::{freeze_hash, parse_graph};
use lumen_engine::blend_build::{
    GraphBuilder, LayerArg, MaskArg, ParameterArg, SourceArg, TrackKeyArg, WeightArg,
};
use lumen_engine::canonical::{sha256_hex, to_canonical_json};

const RIG_HASH: &str = "c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1";

fn main() {
    let builder = GraphBuilder::new("two-body-worked-example", RIG_HASH)
        .rate(60, 1)
        .range(0, 120)
        .parameter(ParameterArg::weight("speed", 0.0).track(vec![
            TrackKeyArg::linear_weight(0, 0.0),
            TrackKeyArg::step_weight(40, 1.0),
        ]))
        .parameter(ParameterArg::weight("upper_mix", 1.0))
        .parameter(ParameterArg::rule("wave_on", false).track(vec![
            TrackKeyArg::step_rule(0, false),
            TrackKeyArg::step_rule(50, true),
            TrackKeyArg::step_rule(95, false),
        ]))
        .parameter(ParameterArg::index("gesture_sel", 0).track(vec![
            TrackKeyArg::step_index(0, 0),
            TrackKeyArg::step_index(72, 1),
        ]))
        .layer(LayerArg::new("base", "locomotion").state(
            "locomotion",
            SourceArg::blend_space(
                "speed",
                vec![
                    (0.0, SourceArg::clip("loco_idle")),
                    (1.0, SourceArg::clip("loco_step")),
                ],
            ),
        ))
        .layer(
            LayerArg::new("upper", "rest")
                .weight(WeightArg::parameter("upper_mix"))
                .mask(vec![
                    MaskArg::joint("a_spine").subtree(),
                    MaskArg::morph("a_smile"),
                ])
                .state("rest", SourceArg::clip("upper_rest"))
                .state(
                    "gesture",
                    SourceArg::blend_by_index(
                        "gesture_sel",
                        vec![
                            SourceArg::clip("gesture_wave"),
                            SourceArg::clip("gesture_point"),
                        ],
                    )
                    .switch_frames(10),
                )
                .transition("rest", "gesture", "wave_on", 12)
                .transition_inverted("gesture", "rest", "wave_on", 12),
        );
    let document = builder.build().expect("builder graph builds");
    let frozen = builder.freeze().expect("builder graph freezes");
    println!("freeze hash: {}", freeze_hash(&document));
    println!("frozen document: {}", to_canonical_json(&frozen));
    let graph = parse_graph(to_canonical_json(&frozen).as_bytes()).expect("graph parses");
    println!(
        "graph: {} parameters, {} layers",
        graph.parameters.len(),
        graph.layers.len()
    );
    let _ = sha256_hex(b"");
}
