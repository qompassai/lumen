//! lumen-matslots CLI — the hand-usable surface for the crate:
//!
//!   lumen-matslots bake    <in.glb> <out.glb> [--size N]
//!   lumen-matslots recolor <in.glb> <out.glb> <slot=#RRGGBB>...
//!   lumen-matslots slots   <in.glb>
//!
//! `bake` derives slots from `mat_*` material names. `recolor` is
//! non-destructive: the input file is never written.

use std::collections::BTreeMap;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("lumen-matslots: {msg}");
            ExitCode::FAILURE
        }
    }
}

fn usage() -> String {
    "usage: lumen-matslots <bake <in.glb> <out.glb> [--size N] | \
     recolor <in.glb> <out.glb> <slot=#RRGGBB>... | slots <in.glb>>"
        .into()
}

fn read(path: &str) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|e| format!("read {path}: {e}"))
}

fn write(path: &str, bytes: &[u8]) -> Result<(), String> {
    std::fs::write(path, bytes).map_err(|e| format!("write {path}: {e}"))
}

fn parse_hex_colour(text: &str) -> Result<[u8; 3], String> {
    let hex = text.strip_prefix('#').unwrap_or(text);
    if hex.len() != 6 {
        return Err(format!("colour {text:?} is not #RRGGBB"));
    }
    let byte = |i: usize| {
        u8::from_str_radix(&hex[i..i + 2], 16)
            .map_err(|_| format!("colour {text:?} is not #RRGGBB"))
    };
    Ok([byte(0)?, byte(2)?, byte(4)?])
}

fn run(args: &[String]) -> Result<(), String> {
    let err = |e: lumen_matslots::MatError| e.to_string();
    match args.first().map(String::as_str) {
        Some("bake") => {
            let (input, output) = (
                args.get(1).ok_or_else(usage)?,
                args.get(2).ok_or_else(usage)?,
            );
            let mut size = lumen_matslots::DEFAULT_MASK_SIZE;
            let mut rest = args.iter().skip(3);
            while let Some(flag) = rest.next() {
                if flag == "--size" {
                    size = rest
                        .next()
                        .and_then(|v| v.parse().ok())
                        .ok_or_else(|| "--size needs a number".to_string())?;
                } else {
                    return Err(usage());
                }
            }
            let bytes = read(input)?;
            let (out, table) =
                lumen_matslots::bake_with_options(&bytes, None, size).map_err(err)?;
            write(output, &out)?;
            println!(
                "baked {} slot(s), mask {}x{} (texture {}, image {}) -> {output}",
                table.slots.len(),
                table.mask_width,
                table.mask_height,
                table.mask_texture,
                table.mask_image
            );
            for slot in &table.slots {
                println!(
                    "  {} material={} id={:?}",
                    slot.name, slot.material, slot.id
                );
            }
            Ok(())
        }
        Some("recolor") => {
            let (input, output) = (
                args.get(1).ok_or_else(usage)?,
                args.get(2).ok_or_else(usage)?,
            );
            let mut map: BTreeMap<String, [u8; 3]> = BTreeMap::new();
            for pair in args.iter().skip(3) {
                let (name, colour) = pair
                    .split_once('=')
                    .ok_or_else(|| format!("expected slot=#RRGGBB, got {pair:?}"))?;
                map.insert(name.to_string(), parse_hex_colour(colour)?);
            }
            if map.is_empty() {
                return Err(usage());
            }
            let bytes = read(input)?;
            let (out, report) = lumen_matslots::recolor(&bytes, &map).map_err(err)?;
            write(output, &out)?;
            for (slot, n) in &report.texels_changed {
                println!("  {slot}: {n} texel(s) tinted via base-colour texture");
            }
            for slot in &report.factor_tinted {
                println!("  {slot}: baseColorFactor tinted (no base-colour texture)");
            }
            println!("recolored -> {output}");
            Ok(())
        }
        Some("slots") => {
            let input = args.get(1).ok_or_else(usage)?;
            let bytes = read(input)?;
            let table = lumen_matslots::read_slot_table(&bytes).map_err(err)?;
            println!(
                "mask {}x{} (texture {}, image {})",
                table.mask_width, table.mask_height, table.mask_texture, table.mask_image
            );
            for slot in &table.slots {
                println!(
                    "  {} material={} id={:?}",
                    slot.name, slot.material, slot.id
                );
            }
            Ok(())
        }
        _ => Err(usage()),
    }
}
