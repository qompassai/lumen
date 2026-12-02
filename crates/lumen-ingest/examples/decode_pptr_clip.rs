//! decode_pptr_clip — decode one `unity-streamed-clip/1`
//! document (a Unity AnimationClip's serialized binding /
//! streamed / dense containers, extracted mechanically from a
//! bundle) into its sprite-swap staging form and print it as
//! JSON. Usage: decode_pptr_clip <document.json>
//!
//! Refusals are typed and named on stderr with exit 1 — a
//! dense-float clip refuses as its own storage class here,
//! exactly as it does in the library.

use std::process::ExitCode;

use lumen_ingest::pptr_clip::decode_sprite_swap_clip;
use serde_json::json;

fn main() -> ExitCode {
    let path = match std::env::args().nth(1) {
        Some(p) => p,
        None => {
            eprintln!("usage: decode_pptr_clip <document.json>");
            return ExitCode::from(2);
        }
    };
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("read {path}: {e}");
            return ExitCode::from(1);
        }
    };
    let doc: serde_json::Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("parse {path}: {e}");
            return ExitCode::from(1);
        }
    };
    match decode_sprite_swap_clip(&doc) {
        Ok(clip) => {
            let out = json!({
                "name": clip.name,
                "sample_rate": clip.sample_rate,
                "begin_time": clip.begin_time,
                "frame_count": clip.frame_count,
                "binding": {
                    "index": clip.binding.index,
                    "type_id": clip.binding.type_id,
                    "path": clip.binding.path,
                    "attribute": clip.binding.attribute
                },
                "sprite_table": clip.sprite_table,
                "keys": clip.keys.iter().map(|k| json!({
                    "time": k.time,
                    "mapping_index": k.mapping_index,
                    "sprite": k.sprite_name
                })).collect::<Vec<_>>(),
                "sprite_sequence": clip.sprite_sequence()
            });
            println!(
                "{}",
                serde_json::to_string_pretty(&out).expect("serialize decode")
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("refused: {e}");
            ExitCode::from(1)
        }
    }
}
