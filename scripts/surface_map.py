#!/usr/bin/env python3
"""Generate the lumen surface-map tables (docs/SURFACE-MAP.md).

Mechanical extraction only -- no hand-typed verb lists:

* MCP tools: `fn <name>(&self` inside the `#[tool_router]` impl
  in `src/main.rs`.
* CLI leaf faces of the `lumen` binary: the clap enums `Command`,
  `PolicyAction`, `CanonAction`, `IngestAction`, `GenAction` in
  `src/main.rs` (PascalCase variants -> kebab-case leaf paths).
* A2A skills: `skill!("<name>", <Capability>, ...)` entries in
  `src/a2a/registry.rs`.
* Standalone CLI verbs: the subcommands of
  `lumen-garment-build` -- the variants of its clap `Command`
  enum in `crates/lumen-garment-build/src/main.rs` (PascalCase
  variants -> kebab-case), unioned with any legacy
  `"<cmd>" => cmd_*` match arms still present there -- and the
  binary stems in `crates/lumen-factory/src/bin/`.

Usage:
    python3 scripts/surface_map.py           # print generated block
    python3 scripts/surface_map.py --write   # rewrite docs/SURFACE-MAP.md block

The companion census test `tests/surface_map.rs` implements the
same extraction and rendering in Rust and fails when a registry
changes without the map changing.
"""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BEGIN = "<!-- BEGIN GENERATED SURFACE TABLES (scripts/surface_map.py; do not hand-edit) -->"
END = "<!-- END GENERATED SURFACE TABLES -->"

# MCP verb -> CLI leaf path, for the ruled dual faces (rewrite #5).
MCP_TO_CLI = {
    "cel_census": "cel census",
    "cel_render": "cel render",
    "canon_resolve": "canon resolve",
    "canon_gate": "canon gate",
    "canon_generate": "canon generate",
    "canon_convert": "canon convert",
    "lumen_ingest_clip": "ingest clip",
    "run_wave_declare_config": "run-wave declare-config",
    "run_wave_declare_wave_table": "run-wave declare-wave-table",
    "run_wave_declare_card_offer": "run-wave declare-card-offer",
    "shot_timing_check": "shot-timing check",
    "shot_timing_preset": "shot-timing preset",
    "shot_execute": "shot-execute run",
    "lumen_status": "gen status",
    "lumen_models": "gen models",
    "lumen_txt2img": "gen txt2-img",
    "lumen_img2img": "gen img2-img",
    "bevy_discover": "discover",
    "engine_session_replay": "engine replay",
    "sprite_matte": "forge matte",
    "sprite_grid_recover": "forge grid-recover",
    "sprite_hibit_finish": "forge hibit-finish",
    "palette_convert": "forge palette-convert",
    "palette_lock_to_master": "forge palette-lock",
    "sprite_register_clip": "forge register-clip",
    "sprite_loop_select": "forge loop-select",
    "qa_sheet_generation": "forge sheet-qc",
    "qa_edit_locality": "forge edit-locality",
    "export_godot_spriteframes": "forge spriteframes",
    "sprite_info": "sprite info",
    "sprite_motion_run": "sprite-motion run",
    "validate_atlas": "atlas validate",
    "hf_dataset_upload": "hf upload",
}

DUAL = "ruled dual-face (rewrite #5, shared face function)"
STATEFUL = (
    "ruled single-face (stateful): a session id names state inside one "
    "server process; a CLI invocation is a fresh process per command "
    "(LUMEN-PARITY-RECORD)"
)
PHASE_STACK = (
    "ruled single-face (stateful command-stack fold-in, 2026-12-25): the "
    "Phase 1/2/3 command stacks' state lives inside one server process; "
    "the stacks' by-hand faces are their own CLI/TUI/GUI binaries in "
    "their crates (LUMEN-PARITY-RECORD)"
)
A2A_DUAL = "ruled A2A-dual (2026-10-18 decision); no CLI face"
CLI_LEGACY = (
    "CLI-pipeline legacy: pre-parity CLI-first command; no MCP face; "
    "sprite-op cousins live on A2A -- ruled by this map (T4)"
)
COMMISSIONED = "face commissioned under the 2026-12-01 build-out (F7), not present at this ref"

A2A_ONLY_REASON = {
    "SpriteCore": "A2A-only sprite-op verb: no MCP counterpart -- ruled by this map (T4)",
    "LightshowPipeline": "A2A-only pipeline verb: no MCP counterpart -- ruled by this map (T4)",
    "Fidelity": "A2A-only fidelity verb: no MCP counterpart -- ruled by this map (T4)",
    "DreamAutomation": "A2A-only dream-automation verb: no MCP counterpart -- ruled by this map (T4)",
    "ExportBackends": "A2A-only export verb: no MCP counterpart -- ruled by this map (T4)",
    "BevyBridge": "A2A-only Bevy-bridge verb: no MCP counterpart -- ruled by this map (T4)",
    "Styles": "A2A-only style verb: no MCP counterpart -- ruled by this map (T4)",
    "Vrm": "A2A-only VRM verb: no MCP counterpart -- ruled by this map (T4)",
}


def kebab(pascal: str) -> str:
    out = []
    for i, ch in enumerate(pascal):
        if ch.isupper() and i > 0:
            out.append("-")
        out.append(ch.lower())
    return "".join(out)


def enum_variants(text: str, enum_name: str) -> list:
    m = re.search(r"enum %s \{(.*?)\n\}" % enum_name, text, re.S)
    body = m.group(1)
    return re.findall(r"\n    ([A-Z][A-Za-z0-9]*)[ \{,]", body)


def extract(root: Path):
    main = (root / "src/main.rs").read_text()
    router = main.split("#[tool_router]")[1].split("#[tool_handler]")[0]
    mcp = sorted(set(re.findall(r"fn ([a-z][a-z0-9_]*)\(\s*&self", router)))

    cli_leaves = []
    containers = {
        "Forge": ("ForgeAction", "forge"),
        "Policy": ("PolicyAction", "policy"),
        "Canon": ("CanonAction", "canon"),
        "Cel": ("CelAction", "cel"),
        "Ingest": ("IngestAction", "ingest"),
        "Gen": ("GenAction", "gen"),
        "RunWave": ("RunWaveAction", "run-wave"),
        "ShotTiming": ("ShotTimingAction", "shot-timing"),
        "ShotExecute": ("ShotExecuteAction", "shot-execute"),
        "Web": ("WebAction", "web"),
    }
    for variant in enum_variants(main, "Command"):
        if variant in containers:
            sub_enum, prefix = containers[variant]
            for sub in enum_variants(main, sub_enum):
                cli_leaves.append(f"{prefix} {kebab(sub)}")
        else:
            cli_leaves.append(kebab(variant))
    cli_leaves = sorted(set(cli_leaves))

    a2a_text = (root / "src/a2a/registry.rs").read_text()
    a2a = {}
    for name, cap in re.findall(r'skill!\(\s*"([^"]+)",\s*(\w+),', a2a_text):
        a2a[name] = cap
    a2a_names = sorted(a2a)

    garment = (root / "crates/lumen-garment-build/src/main.rs").read_text()
    garment_verbs = sorted(
        set(re.findall(r'"([a-z]+)" => cmd_', garment))
        | {kebab(v) for v in enum_variants(garment, "Command")}
    )
    factory_dir = root / "crates/lumen-factory/src/bin"
    factory_bins = sorted(p.stem for p in factory_dir.glob("*.rs"))
    return mcp, cli_leaves, a2a, a2a_names, garment_verbs, factory_bins


def reason(verb, mcp_set, cli_path, a2a_cap):
    if verb.startswith("lumen-garment-build "):
        return (
            "standalone CLI binary `lumen-garment-build` (separate crate); "
            "no MCP or A2A face -- CLI-only by construction (G-W1 landing)"
        )
    if verb in ("gltf_ingest", "gltf_rig", "pmx_census", "pmx_convert"):
        return (
            "standalone CLI binary in `crates/lumen-factory` (own workspace); "
            "no MCP or A2A face -- CLI-only by construction"
        )
    has_mcp = verb in mcp_set
    if has_mcp and cli_path and a2a_cap:
        return f"triple-face: {DUAL}; also A2A-registered"
    if has_mcp and cli_path:
        if verb == "canon_generate":
            return (
                f"{DUAL}; field-set identical, representation differs "
                "(MCP nested required params object vs CLI flat optional "
                "flags; typed arrays vs JSON-text/@path)"
            )
        if verb == "lumen_ingest_clip":
            return (
                f"{DUAL}; deliberate representation divergence: MCP takes "
                "the four documents as raw JSON text, CLI takes file paths"
            )
        return DUAL
    if has_mcp and a2a_cap:
        if verb in ("sprite_info", "validate_atlas"):
            return f"A2A-dual; no CLI face at this ref -- CLI {COMMISSIONED} (T3)"
        return A2A_DUAL
    if has_mcp:
        if verb == "engine_session_replay":
            return (
                "MCP-only at this ref; the stateful ruling's cause does not "
                f"cover it (stateless, read-only) -- CLI {COMMISSIONED} (T2)"
            )
        if verb == "hf_dataset_upload":
            return f"MCP-only at this ref; previously unruled -- CLI {COMMISSIONED} (T3)"
        if verb.startswith("engine_"):
            return STATEFUL
        if verb in ("phase1_call", "editor_call", "mesh_call"):
            return PHASE_STACK
        if verb.startswith("lumen_rig_"):
            return (
                "ruled single-face (MCP): the estate-rig/1 surface is a "
                "stateless document surface whose by-hand face is the "
                "lumen-rig crate API; no CLI face at this ref (VTuber "
                "grill item 7, 2026-12-28)"
            )
        raise AssertionError(f"unclassified MCP-only verb: {verb}")
    if cli_path:
        if verb == "web build":
            return (
                "CLI-only by construction: the web-bundle packager hook "
                "(estate-web-bundle/1) over the in-tree web/kit -- a build "
                "step over files, no server state; no MCP or A2A face "
                "(G-T10; the kit folded in-tree 2026-12-27)"
            )
        return CLI_LEGACY
    if a2a_cap:
        return A2A_ONLY_REASON[a2a_cap]
    raise AssertionError(f"unclassified verb: {verb}")


def render(root: Path) -> str:
    mcp, cli_leaves, a2a, a2a_names, garment_verbs, factory_bins = extract(root)
    mcp_set = set(mcp)
    cli_by_verb = {}
    for verb, path in MCP_TO_CLI.items():
        cli_by_verb[verb] = path
    mapped_cli = set(MCP_TO_CLI.values())
    rows = {}
    for verb in mcp:
        rows[verb] = (verb, "yes", cli_by_verb.get(verb, "--"), "yes" if verb in a2a else "--")
    for leaf in cli_leaves:
        if leaf not in mapped_cli:
            rows[leaf] = (leaf, "--", leaf, "--")
    for name in a2a_names:
        if name not in rows:
            rows[name] = (name, "--", "--", "yes")
    for verb in garment_verbs:
        label = f"lumen-garment-build {verb}"
        rows[label] = (label, "--", label, "--")
    for b in factory_bins:
        rows[b] = (b, "--", b, "--")

    lines = [BEGIN, ""]
    lines.append(
        f"Counts: MCP tools {len(mcp)}; CLI leaf faces of the `lumen` binary "
        f"{len(cli_leaves)}; standalone CLI verbs {len(garment_verbs) + len(factory_bins)}; "
        f"A2A skills {len(a2a_names)}; distinct verbs in this map {len(rows)}."
    )
    lines.append("")
    lines.append("| Verb | MCP | CLI | A2A | Posture -- reason |")
    lines.append("|---|---|---|---|---|")
    for verb in sorted(rows):
        label, m, c, a = rows[verb]
        r = reason(verb, mcp_set, cli_by_verb.get(verb) or (c if c != "--" else None), a2a.get(verb))
        lines.append(f"| `{label}` | {m} | {c if c == '--' else '`' + c + '`'} | {a} | {r} |")
    lines.append("")
    lines.append(END)
    return "\n".join(lines) + "\n"


def main():
    block = render(ROOT)
    if "--write" in sys.argv:
        path = ROOT / "docs/SURFACE-MAP.md"
        text = path.read_text()
        start = text.index(BEGIN)
        stop = text.index(END) + len(END)
        path.write_text(text[:start] + block.rstrip("\n") + text[stop:] + ("\n" if not text[stop:].endswith("\n") else ""))
        print(f"wrote {path}")
    else:
        sys.stdout.write(block)


if __name__ == "__main__":
    main()
