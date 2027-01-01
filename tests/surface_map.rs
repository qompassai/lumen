//! Surface-map census: the generated tables in
//! `docs/SURFACE-MAP.md` must equal a fresh mechanical extraction
//! from the three registries (MCP `#[tool]` fns in `src/main.rs`,
//! the clap enums in `src/main.rs`, the A2A `SKILLS` registry in
//! `src/a2a/registry.rs`) plus the standalone CLI binaries
//! (`lumen-garment-build` subcommands, `lumen-factory` bins).
//!
//! When this test fails, a registry changed without the map
//! changing: regenerate with `python3 scripts/surface_map.py
//! --write`, review the diff, and give any new verb its posture
//! classification in both generators (this file and the script)
//! in the same change. A verb with no classification fails here
//! by construction (see `reason`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

const BEGIN: &str =
    "<!-- BEGIN GENERATED SURFACE TABLES (scripts/surface_map.py; do not hand-edit) -->";
const END: &str = "<!-- END GENERATED SURFACE TABLES -->";

const DUAL: &str = "ruled dual-face (rewrite #5, shared face function)";
const STATEFUL: &str = "ruled single-face (stateful): a session id names state inside one server process; a CLI invocation is a fresh process per command (LUMEN-PARITY-RECORD)";
const PHASE_STACK: &str = "ruled single-face (stateful command-stack fold-in, 2026-12-25): the Phase 1/2/3 command stacks' state lives inside one server process; the stacks' by-hand faces are their own CLI/TUI/GUI binaries in their crates (LUMEN-PARITY-RECORD)";
const A2A_DUAL: &str = "ruled A2A-dual (2026-10-18 decision); no CLI face";
const CLI_LEGACY: &str = "CLI-pipeline legacy: pre-parity CLI-first command; no MCP face; sprite-op cousins live on A2A -- ruled by this map (T4)";
const COMMISSIONED: &str =
    "face commissioned under the 2026-12-01 build-out (F7), not present at this ref";

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read(rel: &str) -> String {
    let path = root().join(rel);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

fn kebab(pascal: &str) -> String {
    let mut out = String::new();
    for (i, ch) in pascal.chars().enumerate() {
        if ch.is_ascii_uppercase() && i > 0 {
            out.push('-');
        }
        out.push(ch.to_ascii_lowercase());
    }
    out
}

fn enum_variants(text: &str, enum_name: &str) -> Vec<String> {
    let start = text
        .find(&format!("enum {enum_name} {{"))
        .unwrap_or_else(|| panic!("enum {enum_name} not found"));
    let body_start = start + format!("enum {enum_name} {{").len();
    let body_end = text[body_start..]
        .find("\n}")
        .map(|i| body_start + i)
        .expect("enum closing brace");
    let body = &text[body_start..body_end];
    let mut out = Vec::new();
    for line in body.lines() {
        if let Some(rest) = line.strip_prefix("    ")
            && let Some(first) = rest.chars().next()
            && first.is_ascii_uppercase()
        {
            let name: String = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric())
                .collect();
            let next = rest.chars().nth(name.len());
            if matches!(next, Some(' ') | Some('{') | Some(',')) && !name.is_empty() {
                out.push(name);
            }
        }
    }
    out
}

fn mcp_to_cli(verb: &str) -> Option<&'static str> {
    Some(match verb {
        "cel_census" => "cel census",
        "cel_render" => "cel render",
        "canon_resolve" => "canon resolve",
        "canon_gate" => "canon gate",
        "canon_generate" => "canon generate",
        "canon_convert" => "canon convert",
        "lumen_ingest_clip" => "ingest clip",
        "run_wave_declare_config" => "run-wave declare-config",
        "run_wave_declare_wave_table" => "run-wave declare-wave-table",
        "run_wave_declare_card_offer" => "run-wave declare-card-offer",
        "shot_timing_check" => "shot-timing check",
        "shot_timing_preset" => "shot-timing preset",
        "shot_execute" => "shot-execute run",
        "lumen_status" => "gen status",
        "lumen_models" => "gen models",
        "lumen_txt2img" => "gen txt2-img",
        "lumen_img2img" => "gen img2-img",
        "bevy_discover" => "discover",
        "engine_session_replay" => "engine replay",
        "sprite_matte" => "forge matte",
        "sprite_grid_recover" => "forge grid-recover",
        "sprite_hibit_finish" => "forge hibit-finish",
        "palette_convert" => "forge palette-convert",
        "palette_lock_to_master" => "forge palette-lock",
        "sprite_register_clip" => "forge register-clip",
        "sprite_loop_select" => "forge loop-select",
        "qa_sheet_generation" => "forge sheet-qc",
        "qa_edit_locality" => "forge edit-locality",
        "export_godot_spriteframes" => "forge spriteframes",
        "sprite_info" => "sprite info",
        "sprite_motion_run" => "sprite-motion run",
        "validate_atlas" => "atlas validate",
        "hf_dataset_upload" => "hf upload",
        _ => return None,
    })
}

fn a2a_only_reason(cap: &str) -> String {
    let kind = match cap {
        "SpriteCore" => "sprite-op",
        "LightshowPipeline" => "pipeline",
        "Fidelity" => "fidelity",
        "DreamAutomation" => "dream-automation",
        "ExportBackends" => "export",
        "BevyBridge" => "Bevy-bridge",
        "Styles" => "style",
        "Vrm" => "VRM",
        other => panic!("unclassified A2A capability: {other}"),
    };
    format!("A2A-only {kind} verb: no MCP counterpart -- ruled by this map (T4)")
}

fn reason(
    verb: &str,
    mcp: &BTreeSet<String>,
    cli_path: Option<&str>,
    a2a_cap: Option<&str>,
) -> String {
    if verb.starts_with("lumen-garment-build ") {
        return "standalone CLI binary `lumen-garment-build` (separate crate); no MCP or A2A face -- CLI-only by construction (G-W1 landing)".to_string();
    }
    if matches!(
        verb,
        "gltf_ingest" | "gltf_rig" | "pmx_census" | "pmx_convert"
    ) {
        return "standalone CLI binary in `crates/lumen-factory` (own workspace); no MCP or A2A face -- CLI-only by construction".to_string();
    }
    let has_mcp = mcp.contains(verb);
    if has_mcp && cli_path.is_some() {
        if a2a_cap.is_some() {
            return format!("triple-face: {DUAL}; also A2A-registered");
        }
        if verb == "canon_generate" {
            return format!(
                "{DUAL}; field-set identical, representation differs (MCP nested required params object vs CLI flat optional flags; typed arrays vs JSON-text/@path)"
            );
        }
        if verb == "lumen_ingest_clip" {
            return format!(
                "{DUAL}; deliberate representation divergence: MCP takes the four documents as raw JSON text, CLI takes file paths"
            );
        }
        return DUAL.to_string();
    }
    if has_mcp && a2a_cap.is_some() {
        if matches!(verb, "sprite_info" | "validate_atlas") {
            return format!("A2A-dual; no CLI face at this ref -- CLI {COMMISSIONED} (T3)");
        }
        return A2A_DUAL.to_string();
    }
    if has_mcp {
        if verb == "engine_session_replay" {
            return format!(
                "MCP-only at this ref; the stateful ruling's cause does not cover it (stateless, read-only) -- CLI {COMMISSIONED} (T2)"
            );
        }
        if verb == "hf_dataset_upload" {
            return format!("MCP-only at this ref; previously unruled -- CLI {COMMISSIONED} (T3)");
        }
        if verb.starts_with("engine_") {
            return STATEFUL.to_string();
        }
        if matches!(verb, "phase1_call" | "editor_call" | "mesh_call") {
            return PHASE_STACK.to_string();
        }
        if verb.starts_with("lumen_rig_") {
            return "ruled single-face (MCP): the estate-rig/1 surface is a stateless document surface whose by-hand face is the lumen-rig crate API; no CLI face at this ref (VTuber grill item 7, 2026-12-28)".to_string();
        }
        panic!("unclassified MCP-only verb: {verb}");
    }
    if cli_path.is_some() {
        if verb == "web build" {
            return "CLI-only by construction: the web-bundle packager hook (estate-web-bundle/1) over the in-tree web/kit -- a build step over files, no server state; no MCP or A2A face (G-T10; the kit folded in-tree 2026-12-27)".to_string();
        }
        return CLI_LEGACY.to_string();
    }
    if let Some(cap) = a2a_cap {
        return a2a_only_reason(cap);
    }
    panic!("unclassified verb: {verb}");
}

fn render() -> String {
    let main = read("src/main.rs");
    let router = main
        .split("#[tool_router]")
        .nth(1)
        .expect("tool_router")
        .split("#[tool_handler]")
        .next()
        .expect("tool_handler");
    let mut mcp = BTreeSet::new();
    let mut rest = router;
    while let Some(idx) = rest.find("fn ") {
        rest = &rest[idx + 3..];
        let name: String = rest
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        let sig = &rest[name.len()..];
        if sig.starts_with('(')
            && sig[1..].trim_start().starts_with("&self")
            && name.starts_with(|c: char| c.is_ascii_lowercase())
        {
            mcp.insert(name);
        }
    }

    let containers: [(&str, &str, &str); 10] = [
        ("Forge", "ForgeAction", "forge"),
        ("Policy", "PolicyAction", "policy"),
        ("Canon", "CanonAction", "canon"),
        ("Cel", "CelAction", "cel"),
        ("Ingest", "IngestAction", "ingest"),
        ("Gen", "GenAction", "gen"),
        ("RunWave", "RunWaveAction", "run-wave"),
        ("ShotTiming", "ShotTimingAction", "shot-timing"),
        ("ShotExecute", "ShotExecuteAction", "shot-execute"),
        ("Web", "WebAction", "web"),
    ];
    let mut cli_leaves = BTreeSet::new();
    for variant in enum_variants(&main, "Command") {
        if let Some((_, sub_enum, prefix)) = containers.iter().find(|(v, _, _)| *v == variant) {
            for sub in enum_variants(&main, sub_enum) {
                cli_leaves.insert(format!("{prefix} {}", kebab(&sub)));
            }
        } else {
            cli_leaves.insert(kebab(&variant));
        }
    }

    let a2a_text = read("src/a2a/registry.rs");
    let mut a2a: BTreeMap<String, String> = BTreeMap::new();
    let mut rest = a2a_text.as_str();
    while let Some(idx) = rest.find("skill!(") {
        rest = &rest[idx + 7..];
        let q1 = rest.find('"').expect("skill name open quote");
        let q2 = rest[q1 + 1..]
            .find('"')
            .map(|i| q1 + 1 + i)
            .expect("skill name close quote");
        let name = rest[q1 + 1..q2].to_string();
        let after = rest[q2 + 1..].trim_start_matches([',', ' ', '\n', '\t', '\r']);
        let comma = after.find(',').expect("capability comma");
        let cap = after[..comma].trim().to_string();
        a2a.insert(name, cap);
    }

    let garment = read("crates/lumen-garment-build/src/main.rs");
    let mut garment_verbs = BTreeSet::new();
    let mut grest = garment.as_str();
    while let Some(idx) = grest.find("\" => cmd_") {
        // The pattern starts at the closing quote of `"<verb>"`, so
        // the verb is the alphanumeric suffix of the preceding text.
        let before = &grest[..idx];
        let name: String = before
            .chars()
            .rev()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect::<String>()
            .chars()
            .rev()
            .collect();
        assert!(!name.is_empty(), "garment subcommand name");
        garment_verbs.insert(name);
        grest = &grest[idx + 1..];
    }
    // The garment CLI is clap-derived (F9): its subcommands are
    // the variants of its `Command` enum, kebab-cased by clap.
    // Union them with any legacy match-arm verbs extracted above.
    for variant in enum_variants(&garment, "Command") {
        garment_verbs.insert(kebab(&variant));
    }
    let mut factory_bins = BTreeSet::new();
    let bin_dir = root().join("crates/lumen-factory/src/bin");
    for entry in std::fs::read_dir(&bin_dir).expect("factory bin dir") {
        let path = entry.expect("bin entry").path();
        if path.extension().is_some_and(|e| e == "rs") {
            factory_bins.insert(path.file_stem().unwrap().to_string_lossy().into_owned());
        }
    }

    // Unified rows: verb -> (mcp, cli, a2a)
    let mut rows: BTreeMap<String, (String, String, String)> = BTreeMap::new();
    for verb in &mcp {
        rows.insert(
            verb.clone(),
            (
                "yes".to_string(),
                mcp_to_cli(verb).unwrap_or("--").to_string(),
                if a2a.contains_key(verb) { "yes" } else { "--" }.to_string(),
            ),
        );
    }
    let mapped_cli: BTreeSet<String> = rows.values().map(|r| r.1.clone()).collect();
    for leaf in &cli_leaves {
        if !mapped_cli.contains(leaf.as_str()) {
            rows.insert(leaf.clone(), ("--".into(), leaf.clone(), "--".into()));
        }
    }
    for name in a2a.keys() {
        if !rows.contains_key(name) {
            rows.insert(name.clone(), ("--".into(), "--".into(), "yes".into()));
        }
    }
    for verb in &garment_verbs {
        let label = format!("lumen-garment-build {verb}");
        rows.insert(label.clone(), ("--".into(), label, "--".into()));
    }
    for b in &factory_bins {
        rows.insert(b.clone(), ("--".into(), b.clone(), "--".into()));
    }

    let mut lines = vec![BEGIN.to_string(), String::new()];
    lines.push(format!(
        "Counts: MCP tools {}; CLI leaf faces of the `lumen` binary {}; standalone CLI verbs {}; A2A skills {}; distinct verbs in this map {}.",
        mcp.len(),
        cli_leaves.len(),
        garment_verbs.len() + factory_bins.len(),
        a2a.len(),
        rows.len()
    ));
    lines.push(String::new());
    lines.push("| Verb | MCP | CLI | A2A | Posture -- reason |".to_string());
    lines.push("|---|---|---|---|---|".to_string());
    for (verb, (m, c, a)) in &rows {
        let cli_path = if c == "--" { None } else { Some(c.as_str()) };
        let r = reason(verb, &mcp, cli_path, a2a.get(verb).map(|s| s.as_str()));
        let cli_cell = if c == "--" {
            "--".to_string()
        } else {
            format!("`{c}`")
        };
        lines.push(format!("| `{verb}` | {m} | {cli_cell} | {a} | {r} |"));
    }
    lines.push(String::new());
    lines.push(END.to_string());
    lines.join("\n") + "\n"
}

#[test]
fn surface_map_matches_live_registries() {
    let map = read("docs/SURFACE-MAP.md");
    let start = map
        .find(BEGIN)
        .expect("generated block BEGIN marker in map");
    let stop = map.find(END).expect("generated block END marker in map") + END.len();
    let in_map = &map[start..stop];
    let fresh = render();
    let fresh_block = fresh.trim_end_matches('\n');
    assert_eq!(
        in_map, fresh_block,
        "\ndocs/SURFACE-MAP.md generated tables are stale.\nRegenerate: python3 scripts/surface_map.py --write\nThen review the diff and classify any new verb's posture in scripts/surface_map.py and tests/surface_map.rs together.\n"
    );
}
