//! `lumen-layerdecomp-tui` — the hand surface: a line-driven
//! step-through over the same command core as the CLI bin (the
//! tree's `*-tui` idiom: header line, one command per stdin line,
//! `REFUSED <name>` on error).
//!
//! Commands are the CLI verbs (`inspect`, `compile`, `verify`,
//! `plan-completion`, `ingest-completion`, `export`,
//! `import-layersplit`, `validate`, `init`) plus:
//!   layers <spec.json>     list layers in draw order, one per line
//!   layer <spec.json> <id> show one layer's spec detail
//!   quit                   leave
//!
//! The validator, not this surface, enforces the identity rules:
//! stepping through a spec can inspect and compile, never weaken
//! a refusal.

use std::io::{BufRead, Write};
use std::path::Path;

use lumen_layerdecomp::spec::Spec;

fn main() {
    let stdin = std::io::stdin();
    let mut lines = stdin.lock().lines();
    let mut out = std::io::stdout().lock();
    let _ = writeln!(
        out,
        "lumen-layerdecomp-tui — one command per line, `quit` to leave"
    );
    loop {
        let _ = write!(out, "layerdecomp> ");
        let _ = out.flush();
        let Some(Ok(line)) = lines.next() else { break };
        let args: Vec<String> = line.split_whitespace().map(|s| s.to_string()).collect();
        if args.is_empty() {
            continue;
        }
        match args[0].as_str() {
            "quit" | "exit" => break,
            "layers" if args.len() == 2 => {
                step_layers(&args[1], None, &mut out);
            }
            "layer" if args.len() == 3 => {
                step_layers(&args[1], Some(&args[2]), &mut out);
            }
            _ => {
                let code = lumen_layerdecomp::cmd::run(&args, &mut out);
                if code != 0 {
                    let _ = writeln!(out, "(exit {code})");
                }
            }
        }
    }
}

fn step_layers(spec_path: &str, only: Option<&str>, out: &mut dyn Write) {
    match Spec::load(Path::new(spec_path)) {
        Ok((spec, _)) => {
            for (i, l) in spec.layers.iter().enumerate() {
                if let Some(id) = only
                    && l.id != id
                {
                    continue;
                }
                let _ = writeln!(
                    out,
                    "draw {} id={} group={} class={} completion={} cell_px={} pivot={:?} swap_set={}",
                    i,
                    l.id,
                    l.group,
                    match l.class {
                        lumen_layerdecomp::spec::LayerClass::Identity => "identity",
                        lumen_layerdecomp::spec::LayerClass::Standard => "standard",
                        lumen_layerdecomp::spec::LayerClass::Plate => "plate",
                    },
                    match l.completion {
                        lumen_layerdecomp::spec::Completion::None => "none",
                        lumen_layerdecomp::spec::Completion::Routed => "routed",
                        lumen_layerdecomp::spec::Completion::Extend => "extend",
                    },
                    l.mesh.cell_px,
                    l.mesh.pivot,
                    l.swap_set.as_deref().unwrap_or("-")
                );
            }
        }
        Err(e) => {
            let _ = writeln!(out, "REFUSED {}: {e}", e.name());
        }
    }
}
