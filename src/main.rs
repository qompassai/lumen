//! lumen — "Lux in motu" (light in motion).
//!
//! MCP stdio server for sprite artistry (default, no subcommand), plus a
//! pipeline CLI: `split`, `pack`, `clean`, `watch`, and `policy` tools.
//! Tool logic lives in the `lumen` library crate; this binary is transport
//! and argument wiring only.
//!
//! CLI/MCP parity (dual-usability rewrite #5, 2026-12-01): the canon,
//! ingest, and generation MCP tools also have CLI faces (`canon`,
//! `ingest`, `gen`), and `bevy_discover` has `discover`. Each pair runs
//! through one shared face function in this file, so the two surfaces
//! cannot drift. The eleven stateful `engine_*` session tools are
//! deliberately MCP-only — a session id names state inside one server
//! process and a CLI invocation is a fresh process per command
//! (single-face ruling, LUMEN-PARITY-RECORD.md).
//!
//! Two exceptions, both stateless and file-in/report-out, so the
//! single-face ruling's cause does not cover them (build-out F7,
//! 2026-12-01, adopting drift-audit D2 items T2/T3): (a)
//! `engine_session_replay` has the CLI face `engine replay <path>` —
//! replay takes only a record path, is read-only, and opens no live
//! session, so a fresh CLI process honours it exactly; (b)
//! `sprite_info`, `validate_atlas`, and `hf_dataset_upload` have the
//! CLI faces `sprite info`, `atlas validate`, and `hf upload` — the
//! same shape as `discover`. The remaining eleven engine tools stay
//! ruled single-face for the session-state cause above.
//!
//! As of 0.2.0 (WS2 of the MCP standardization program, decision
//! D-113) the MCP framing runs on rmcp 3.8.0 and speaks the modern
//! protocol era only (2026-07-28): sessions open with
//! `server/discover` and every request carries its protocol
//! version in `_meta` — there is no `initialize` handshake.
//! Legacy contact is refused at the stdio front door (see
//! `lumen::guard`) with the typed `-32022` unsupported-version
//! error. The tools, the policy gate, and the CLI are unchanged.
//!
//! As of 0.3.0 the atelier image-generation lane is folded in
//! (D-143): `lumen_status`, `lumen_models`, `lumen_txt2img`,
//! and `lumen_img2img` are served from `lumen::generation` with
//! atelier's schemas and semantics; atelier retires as a
//! standalone server. The four tools carried atelier's names
//! (`atelier_*`) from the fold until 2026-11-29, when they were
//! renamed to the `lumen_*` names under the Owner's ruling of
//! 2026-11-29 — the rename client registries had attributed to
//! D-1041 (2026-11-05) had never landed in this source. Images only (D-144/D-145) — no video or music
//! tools existed in atelier or are added here.
//!
//! As of 0.5.0 the server carries tool profiles (the core diet,
//! 2026-12-23): a bare launch serves the CORE profile — the eleven
//! D-143 fold tools, the server's everyday surface, inside the
//! 2,500-token tools/list budget — and `--profile full` serves the
//! complete registered surface. Tool definitions are identical
//! under both profiles; the profile only selects which registered
//! tools are listed and callable.
//!
//! As of 2026-12-25 the Phase 1/2/3 command stacks are folded in
//! (ponytail audit L-G1/L-P3): `phase1_call`, `editor_call`, and
//! `mesh_call` dispatch the three stacks' censuses (4 + 8 + 27
//! commands) over the crates' own face functions, with the
//! stacks' state held in this process (see the fields on
//! `Lumen`). The stacks' separate MCP face binaries
//! (lumen-phase2-mcp, lumen-phase3-mcp) retire with this fold;
//! their CLI/TUI/GUI faces stay in their crates as the by-hand
//! surface. The three dispatch tools are stateful single-face,
//! for the same cause as the engine session tools above.

#![forbid(unsafe_code)]

mod app;

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use clap::{Parser, Subcommand};
use lumen::cel::{CelCensusReq, CelRenderReq, cel_census, cel_render};
use lumen::cli::{self, CLI_DEFAULT_HEIGHT, CLI_DEFAULT_WIDTH};
use lumen::engine::eval::EngineSession;
use lumen::engine::rig::Rig;
use lumen::estate_rig::{
    RigAutoFromLayersReq, RigDescribeReq, RigMeasureLayersReq, RigProbeReq, RigRenderPosesReq,
    RigValidateReq, rig_auto_from_layers_face, rig_describe_face, rig_measure_layers_face,
    rig_probe_face, rig_render_poses_face, rig_validate_face,
};
use lumen::forge;
use lumen::generation::{
    self, GenerationLane, GenerationSetup,
    service::{Img2ImgRequest, ModelsRequest, Txt2ImgRequest},
};
use lumen::guard;
use lumen::hf_upload::{self, HfDatasetUploadRequest, HfUploadContext};
use lumen::ingest::{IngestClipReq, ingest_clip};
use lumen::policy::{self, DEFAULT_POLICY_TOML, Enforcer, Policy, PolicyError};
use lumen::run_wave::{
    RunWaveDeclareCardOfferReq, RunWaveDeclareConfigReq, RunWaveDeclareWaveTableReq,
};
use lumen::shotbind::ShotExecuteReq;
use lumen::style::{StyleApplyReq, StyleListReq, style_apply, style_list};
use lumen::timing::{ShotTimingCheckReq, ShotTimingPresetReq};
use lumen::vrm::{VrmGradeReq, VrmInspectReq, vrm_grade, vrm_inspect};
use lumen::{bevy_discover, project_root, sprite_info, validate_atlas};
use rmcp::{
    ErrorData, RoleServer, ServerHandler, ServiceExt,
    handler::server::{router::tool::ToolRouter, tool::ToolCallContext, wrapper::Parameters},
    model::{
        CacheScope, CallToolRequestParams, CallToolResponse, CallToolResult, ExtensionCapabilities,
        Implementation, IntoContents, ListResourcesResult, ListToolsResult, PaginatedRequestParams,
        ProtocolVersion, ReadResourceRequestParams, ReadResourceResponse, ReadResourceResult,
        ResourceContents, ResultType, ServerCapabilities, ServerConfig,
    },
    schemars,
    service::RequestContext,
    tool, tool_handler, tool_router,
    transport::async_rw::AsyncRwTransport,
};

/// The tool profile a bare (subcommand-less) launch serves.
///
/// `Core` is the compiled default: the eleven D-143 fold tools
/// (the original lumen seven plus the atelier generation four) —
/// the everyday surface an MCP consumer needs, sized to the
/// 2,500-token tools/list budget. `Full` serves every registered
/// tool, including the canon factory, the engine session tools,
/// and the backup/ingest specialists. The profile selects among
/// registered tools only: definitions, the policy gate, and tool
/// behaviour are identical under both profiles.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum Profile {
    /// The eleven fold tools only (default).
    #[default]
    Core,
    /// Every registered tool.
    Full,
}

impl Profile {
    /// The profile's wire name, for error payloads.
    fn name(self) -> &'static str {
        match self {
            Profile::Core => "core",
            Profile::Full => "full",
        }
    }

    /// Whether this profile serves the named tool.
    fn admits(self, tool: &str) -> bool {
        match self {
            Profile::Full => true,
            Profile::Core => CORE_TOOLS.contains(&tool),
        }
    }
}

/// The core profile's tool set: exactly the eleven tools pinned
/// byte-for-byte by the D-143 fold baselines
/// (`tests/generation.rs::fold_tools_list_matches_both_baselines`).
/// Measured served cost of this set: 2,217 tokens (cl100k over
/// `json.dumps(tools)`), inside the 2,500 budget with the
/// definitions — prose included — untouched.
pub const CORE_TOOLS: &[&str] = &[
    "bevy_discover",
    "lumen_img2img",
    "lumen_models",
    "lumen_status",
    "lumen_txt2img",
    "sprite_info",
    "style_apply",
    "style_list",
    "validate_atlas",
    "vrm_grade",
    "vrm_inspect",
];

#[derive(Parser)]
#[command(
    name = "lumen",
    version,
    about = "Lux in motu — sprite artistry MCP server and pipeline CLI"
)]
struct Cli {
    /// Tool profile for the MCP server (ignored by subcommands):
    /// `core` serves the eleven fold tools, `full` serves every
    /// registered tool. Deliberately NOT a global arg: the ingest
    /// and sprite-motion CLI faces carry their own `--profile`
    /// (a skeleton-profile document path), and a global flag of
    /// the same name would collide with them.
    #[arg(long, value_enum, default_value_t = Profile::Core)]
    profile: Profile,
    /// Subcommand. With none, serves the MCP server on stdio.
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Policy tools: check labels, replay scenarios.
    Policy {
        #[command(subcommand)]
        action: PolicyAction,
    },
    /// Split a horizontal strip into cleaned, centered frame PNGs.
    Split {
        /// Strip image path.
        input: PathBuf,
        /// Frames in the strip (width must divide evenly).
        #[arg(long)]
        frames: u32,
        /// Output directory for frame_*.png.
        #[arg(long)]
        out_dir: PathBuf,
        /// Output frame width.
        #[arg(long, default_value_t = CLI_DEFAULT_WIDTH)]
        width: u32,
        /// Output frame height.
        #[arg(long, default_value_t = CLI_DEFAULT_HEIGHT)]
        height: u32,
    },
    /// Pack PNGs from a directory into a sprite sheet + JSON sidecar.
    Pack {
        /// Directory of frame PNGs.
        dir: PathBuf,
        /// Output sheet path stem (`out` -> `out.png` + `out.json`).
        #[arg(long)]
        out: PathBuf,
        /// Starting bin size; doubles until everything fits.
        #[arg(long, default_value_t = 1024)]
        bin_size: u32,
    },
    /// Clean transparency on every PNG in a directory.
    Clean {
        /// Directory of PNGs.
        dir: PathBuf,
        /// Output directory.
        #[arg(long)]
        out_dir: PathBuf,
        /// Also key the border-connected background via connected
        /// components (for solid white panels).
        #[arg(long, default_value_t = false)]
        connected_components: bool,
        /// Use magenta chrominance matting (for #FF00FF backgrounds).
        #[arg(long, default_value_t = false)]
        magenta: bool,
    },
    /// Watch a directory; re-run clean/extract on change until killed.
    Watch {
        /// Directory to watch (recursive).
        dir: PathBuf,
    },
    /// Upscale PNGs 2x via Real-ESRGAN ONNX.
    Upscale {
        /// Directory of PNGs.
        dir: PathBuf,
        /// Output directory.
        #[arg(long)]
        out: PathBuf,
        /// Path to Real-ESRGAN .onnx model.
        #[arg(long)]
        model: PathBuf,
    },
    /// Export one animation per tag from an .aseprite file.
    SplitTags {
        /// Input .aseprite file.
        input: PathBuf,
        /// Output directory.
        #[arg(long)]
        out: PathBuf,
        /// Output format: "png" (sequence + JSON) or "gif".
        #[arg(long, default_value = "png")]
        format: String,
        /// Prefix prepended to every output name.
        #[arg(long, default_value = "")]
        prefix: String,
        /// Overwrite a non-empty output directory.
        #[arg(long, default_value_t = false)]
        force: bool,
    },
    /// Canon machinery (CLI faces of the canon_* tools).
    Canon {
        #[command(subcommand)]
        action: CanonAction,
    },
    /// Cel shading (CLI faces of the cel_* tools).
    Cel {
        #[command(subcommand)]
        action: CelAction,
    },
    /// Ingest / retarget (CLI face of lumen_ingest_clip).
    Ingest {
        #[command(subcommand)]
        action: IngestAction,
    },
    /// Generation lane (CLI faces of the lumen_* generation tools).
    Gen {
        #[command(subcommand)]
        action: GenAction,
    },
    /// Run/wave economy (CLI faces of the run_wave_declare_* tools).
    RunWave {
        #[command(subcommand)]
        action: RunWaveAction,
    },
    /// Shot timing (CLI faces of the shot_timing_* tools).
    ShotTiming {
        #[command(subcommand)]
        action: ShotTimingAction,
    },
    /// Shot execution binding (CLI face of the shot_execute tool).
    ShotExecute {
        #[command(subcommand)]
        action: ShotExecuteAction,
    },
    /// Sprite-forge operations (CLI faces of the forge tools).
    Forge {
        #[command(subcommand)]
        action: ForgeAction,
    },
    /// Probe a Bevy Remote Protocol endpoint (CLI face of bevy_discover).
    Discover {
        /// BRP endpoint URL. Defaults to http://127.0.0.1:15702.
        /// Non-loopback hosts are rejected unless LUMEN_ALLOW_REMOTE_BRP=1.
        #[arg(long)]
        endpoint: Option<String>,
    },
    /// Engine session records (CLI face of engine_session_replay).
    Engine {
        #[command(subcommand)]
        action: EngineAction,
    },
    /// Sprite inspection (CLI face of sprite_info).
    Sprite {
        #[command(subcommand)]
        action: SpriteAction,
    },
    /// Sprite-motion workflow (CLI face of sprite_motion_run).
    SpriteMotion {
        #[command(subcommand)]
        action: SpriteMotionAction,
    },
    /// Atlas validation (CLI face of validate_atlas).
    Atlas {
        #[command(subcommand)]
        action: AtlasAction,
    },
    /// Hugging Face dataset backup (CLI face of hf_dataset_upload).
    Hf {
        #[command(subcommand)]
        action: HfAction,
    },
    /// Web build (G-T10): package a GLB export + game module
    /// for the estate WebGPU runtime.
    Web {
        #[command(subcommand)]
        action: WebAction,
    },
}

/// Web build actions (G-T10) — lumen's hook into its
/// in-tree packager (web/kit).
#[derive(Subcommand)]
enum WebAction {
    /// Package a game bundle (estate-web-bundle/1) via the
    /// in-tree packager.
    Build {
        /// Hero GLB in the runtime export form.
        #[arg(long)]
        glb: PathBuf,
        /// Game directory holding game.js + level.json.
        #[arg(long)]
        game: PathBuf,
        /// Kit directory holding package-game.mjs (default:
        /// the tree's own web/kit).
        #[arg(long)]
        kit: Option<PathBuf>,
        /// Output bundle directory.
        #[arg(long)]
        out: PathBuf,
        /// Bundle title (defaults to the game module's name).
        #[arg(long)]
        title: Option<String>,
        /// Replace an existing bundle at --out.
        #[arg(long, default_value_t = false)]
        force: bool,
    },
}

/// CLI face of `engine_session_replay` — the one engine verb with a
/// CLI face. Replay is stateless (a record path in, a report out;
/// it opens no live session), so it is the named exception to the
/// engine single-face ruling (see the module header).
#[derive(Subcommand)]
enum EngineAction {
    /// Replay an engine-session/1 record against the deterministic
    /// evaluator and verify every recorded outcome.
    Replay {
        /// Project-relative path to an engine-session/1 record.
        path: String,
    },
}

/// CLI face of `sprite_info`: field-for-field the MCP request struct.
#[derive(Subcommand)]
enum SpriteAction {
    /// Report width, height, color type and alpha presence of a
    /// project .png sprite.
    Info {
        /// Project-relative path to a .png sprite.
        #[arg(long)]
        path: String,
    },
}

/// CLI face of `sprite_motion_run`: field-for-field the MCP request
/// struct (preset or clips document in, sampled pose + registration out).
#[derive(Subcommand)]
enum SpriteMotionAction {
    /// Freeze and admit a sprite-motion clip, sample it fractionally,
    /// and build its meister registration.
    Run {
        /// Character the clip is admitted for.
        #[arg(long)]
        character_id: String,
        /// Built-in preset clip name (Idle, Walk, Run, Jump, Attack).
        #[arg(long)]
        preset: Option<String>,
        /// Project-relative clips JSON document.
        #[arg(long)]
        clips_path: Option<String>,
        /// Whole-frame index to sample at.
        #[arg(long)]
        frame: u32,
        /// Sub-frame progress in [0, 1].
        #[arg(long)]
        progress: f64,
        /// SHA-256 (lowercase hex) of the rig's canonical form.
        #[arg(long)]
        rig_hash: String,
        /// SHA-256 (lowercase hex) of a source-art artefact (repeatable).
        #[arg(long)]
        art_hash: Vec<String>,
        /// Freeze-chain provenance for the registration.
        #[arg(long)]
        provenance: String,
    },
}

/// CLI face of `validate_atlas`: field-for-field the MCP request struct.
#[derive(Subcommand)]
enum AtlasAction {
    /// Validate a .png against the Light Show atlas contract:
    /// 384x1152, 4x6 grid of 96x192 cells, RGBA.
    Validate {
        /// Project-relative path to a candidate Light Show atlas .png.
        #[arg(long)]
        path: String,
    },
}

/// CLI face of `hf_dataset_upload`: field-for-field the MCP request
/// struct. The manifest is taken inline as JSON text (or `@path`),
/// exactly like the canon faces' JSON arguments, or by
/// `--manifest-path` for the file form the MCP tool also accepts.
#[derive(Subcommand)]
enum HfAction {
    /// Upload generated media to a Hugging Face dataset from a
    /// manifest, verified by LFS sha256 read-back.
    Upload {
        /// Dataset repo id, `namespace/name`.
        #[arg(long)]
        dataset: String,
        /// Manifest JSON file path, relative to the project root.
        /// Exactly one of --manifest-path / --manifest.
        #[arg(long)]
        manifest_path: Option<String>,
        /// The manifest inline, as JSON text or @path to a JSON file.
        #[arg(long)]
        manifest: Option<String>,
        /// Primo `pass` entry holding the HF token; read at call
        /// time only, never logged or persisted.
        #[arg(long)]
        pass_entry: String,
        /// Plan only: validate + hash every source locally and
        /// report what would happen. No token read, no network.
        #[arg(long, default_value_t = false)]
        dry_run: bool,
        /// Commit summary line.
        #[arg(long)]
        commit_summary: Option<String>,
        /// UPLOAD-PENDING flag file path, relative to the project
        /// root. Removed only after the upload verifies.
        #[arg(long)]
        pending_flag_path: Option<String>,
    },
}

#[derive(Subcommand)]
enum PolicyAction {
    /// Exit 0 iff the policy loads and every tool is labeled.
    Check,
    /// Exit 0 iff every policy scenario decides as expected.
    Replay,
}

/// CLI face of the four `canon_*` tools: field-for-field the MCP
/// request structs for resolve, gate, and convert. For generate the
/// claim is narrower -- field-set identical; representation differs
/// (MCP nested required params object vs CLI flat optional flags;
/// typed arrays vs JSON-text/@path).
#[derive(Subcommand)]
enum CanonAction {
    /// Resolve a canon handle + record pin to a record summary.
    Resolve {
        /// Canon handle: canon://<lane>/<character>@<version>.
        #[arg(long)]
        handle: String,
        /// SHA-256 pin of the record bytes.
        #[arg(long)]
        record_sha256: String,
        /// Caller lane: qompass or ntranch.
        #[arg(long)]
        caller_lane: String,
    },
    /// Gate an artifact's measurements against a canon record.
    Gate {
        /// Canon handle: canon://<lane>/<character>@<version>.
        #[arg(long)]
        handle: String,
        /// SHA-256 pin of the record bytes.
        #[arg(long)]
        record_sha256: String,
        /// Caller lane: qompass or ntranch.
        #[arg(long)]
        caller_lane: String,
        /// Anchor hash the artifact declares lineage from; absent = refused.
        #[arg(long)]
        anchor_sha256: Option<String>,
        /// Measured metrics as a JSON object, or @path to a JSON file.
        #[arg(long)]
        measurements: String,
    },
    /// Anchored generation broker: validate a job, gate its outputs,
    /// persist a provenance receipt. There is no unanchored mode.
    /// Parity wording (T5, 2026-12-01): field-set identical;
    /// representation differs (MCP nested required params object vs
    /// CLI flat optional flags; typed arrays vs JSON-text/@path).
    Generate {
        /// Canon handle: canon://<lane>/<character>@<version>.
        #[arg(long)]
        handle: String,
        /// SHA-256 pin of the record bytes.
        #[arg(long)]
        record_sha256: String,
        /// Caller lane: qompass or ntranch.
        #[arg(long)]
        caller_lane: String,
        /// Anchor role in the record; empty = unanchored = refused.
        #[arg(long)]
        anchor_role: String,
        /// Generation backend name recorded on the receipt.
        #[arg(long)]
        backend: String,
        /// Chain parameter: seed.
        #[arg(long)]
        seed: Option<u64>,
        /// Chain parameter: denoise.
        #[arg(long)]
        denoise: Option<f64>,
        /// Chain parameter: steps.
        #[arg(long)]
        steps: Option<u32>,
        /// Chain parameter: cfg.
        #[arg(long)]
        cfg: Option<f64>,
        /// Chain parameter: prompt hash.
        #[arg(long)]
        prompt_hash: Option<String>,
        /// Job inputs as a JSON array of {kind, handle, sha256},
        /// or @path to a JSON file holding the array.
        #[arg(long)]
        inputs: String,
        /// Job outputs as a JSON array of {handle, sha256,
        /// measurements}, or @path; omitted = no outputs to gate.
        #[arg(long)]
        outputs: Option<String>,
    },
    /// Convert a project PNG under a canon record (gated before write).
    Convert {
        /// Canon handle: canon://<lane>/<character>@<version>.
        #[arg(long)]
        handle: String,
        /// SHA-256 pin of the record bytes.
        #[arg(long)]
        record_sha256: String,
        /// Caller lane: qompass or ntranch.
        #[arg(long)]
        caller_lane: String,
        /// Anchor hash the input declares lineage from; absent = refused.
        #[arg(long)]
        anchor_sha256: Option<String>,
        /// Project-relative PNG input.
        #[arg(long)]
        input_path: String,
        /// Project-relative PNG output (written only on gate PASS).
        #[arg(long)]
        output_path: String,
        /// Measured metrics as a JSON object, or @path to a JSON file.
        #[arg(long)]
        measurements: String,
    },
}

/// CLI face of the two `cel_*` tools: field-for-field the MCP
/// request structs (src/cel.rs).
#[derive(Subcommand)]
enum CelAction {
    /// Render a cel still from a scene + spec document pair;
    /// the result carries the frame hash and its section-9
    /// census verdict.
    Render {
        /// Project-relative lumen-cel-scene/1 JSON document.
        #[arg(long)]
        scene: String,
        /// Project-relative lumen-cel-spec/1 JSON document.
        #[arg(long)]
        spec: String,
        /// Project-relative output .png path.
        #[arg(long)]
        out: String,
    },
    /// Judge a rendered PNG frame by the section-9 census
    /// against a spec + scene document pair.
    Census {
        /// Project-relative .png frame.
        #[arg(long)]
        png: String,
        /// Project-relative lumen-cel-spec/1 JSON document.
        #[arg(long)]
        spec: String,
        /// Project-relative lumen-cel-scene/1 JSON document.
        #[arg(long)]
        scene: String,
    },
}

#[derive(Subcommand)]
enum IngestAction {
    /// Retarget one source motion onto a target rig and freeze it as
    /// a torogao-motion-clip/2 document. The four documents are read
    /// as raw text files: they are hash-pinned byte contracts, exactly
    /// as the MCP tool receives them.
    Clip {
        /// Source skeleton profile document (JSON file).
        #[arg(long)]
        profile: PathBuf,
        /// Mapping document (lumen-ingest-mapping/1) (JSON file).
        #[arg(long)]
        mapping: PathBuf,
        /// Target rig document (lumen-rig/1) (JSON file).
        #[arg(long)]
        rig: PathBuf,
        /// Source motion document (JSON file).
        #[arg(long)]
        motion: PathBuf,
        /// The frozen clip's name.
        #[arg(long)]
        clip_name: String,
        /// Clip frame-rate numerator.
        #[arg(long)]
        rate_num: u64,
        /// Clip frame-rate denominator.
        #[arg(long)]
        rate_den: u64,
    },
}

/// CLI faces of the ten sprite-forge tools (2026-12-30).
#[derive(Subcommand)]
enum ForgeAction {
    /// Soft-matte a chroma-key sprite (sprite_matte).
    Matte {
        #[arg(long)]
        input: String,
        #[arg(long)]
        output: String,
        /// Key colour RRGGBB; estimated from the border when omitted.
        #[arg(long)]
        key: Option<String>,
    },
    /// Recover a fake pixel grid to a true 1x sprite (sprite_grid_recover).
    GridRecover {
        #[arg(long)]
        input: String,
        #[arg(long)]
        output: String,
        /// Locked palette colour RRGGBB (repeatable).
        #[arg(long)]
        palette: Vec<String>,
    },
    /// Hi-bit finish with shade map (sprite_hibit_finish).
    HibitFinish {
        #[arg(long)]
        input: String,
        #[arg(long)]
        output: String,
        #[arg(long)]
        shade_output: String,
        #[arg(long)]
        colors: u32,
        #[arg(long)]
        factor: u32,
    },
    /// Convert a palette file between gpl/jasc/hex (palette_convert).
    PaletteConvert {
        #[arg(long)]
        input: String,
        #[arg(long)]
        input_format: String,
        #[arg(long)]
        output: String,
        #[arg(long)]
        output_format: String,
        #[arg(long)]
        name: Option<String>,
    },
    /// Colour-lock frames to a master still (palette_lock_to_master).
    PaletteLock {
        #[arg(long)]
        master: String,
        /// Frame PNG path (repeatable).
        #[arg(long)]
        input: Vec<String>,
        #[arg(long)]
        output_dir: String,
        #[arg(long)]
        bands: Option<u32>,
    },
    /// Register a cropped clip under one fixed transform (sprite_register_clip).
    RegisterClip {
        /// Frame PNG path (repeatable, clip order).
        #[arg(long)]
        input: Vec<String>,
        /// Crop origin "x,y" in source space (repeatable, aligns with --input).
        #[arg(long)]
        origin: Vec<String>,
        /// Target anchor "x,y"; frame 1's anchor stays put when omitted.
        #[arg(long)]
        target_anchor: Option<String>,
        #[arg(long)]
        output_dir: String,
    },
    /// Select a gait loop span (sprite_loop_select).
    LoopSelect {
        /// Frame PNG path (repeatable, clip order).
        #[arg(long)]
        input: Vec<String>,
        /// walk | idle | hover | attack | generic.
        #[arg(long)]
        class: String,
    },
    /// Generation-side sheet QC (qa_sheet_generation).
    SheetQc {
        #[arg(long)]
        input: String,
        #[arg(long)]
        cell_width: u32,
        #[arg(long)]
        cell_height: u32,
    },
    /// Edit locality against a mask (qa_edit_locality).
    EditLocality {
        #[arg(long)]
        base: String,
        #[arg(long)]
        variant: String,
        #[arg(long)]
        mask: String,
    },
    /// Godot SpriteFrames export (export_godot_spriteframes).
    Spriteframes {
        #[arg(long)]
        doc: String,
        #[arg(long)]
        output: String,
        #[arg(long)]
        texture: String,
    },
}

/// CLI faces of the three run/wave economy declaration tools:
/// each takes its document as a raw-text file, exactly the bytes
/// the MCP tool receives as its `document` string.
#[derive(Subcommand)]
enum RunWaveAction {
    /// Declare a run config (run-wave-config/1 document file).
    DeclareConfig {
        /// Run-config document (JSON file).
        #[arg(long)]
        document: PathBuf,
    },
    /// Declare a wave table (run-wave-table/1 document file).
    DeclareWaveTable {
        /// Wave-table document (JSON file).
        #[arg(long)]
        document: PathBuf,
    },
    /// Declare a card offer (run-wave-offer/1 document file).
    DeclareCardOffer {
        /// Card-offer document (JSON file).
        #[arg(long)]
        document: PathBuf,
    },
}

/// CLI faces of the two shot-timing instruments: `check` takes its
/// request as a JSON file (the same object the MCP tool receives
/// as arguments); `preset` takes the preset name directly.
#[derive(Subcommand)]
enum ShotTimingAction {
    /// Check a hold-span table (shot-timing check request, JSON file).
    Check {
        /// Check request (JSON file).
        #[arg(long)]
        request: PathBuf,
    },
    /// Expand a named timing preset (HIT_34, BLINK, TALK_THREES).
    Preset {
        /// Preset name.
        #[arg(long)]
        name: String,
    },
}

/// CLI face of the shot_execute tool: `run` takes its request
/// as a JSON file (the same object the MCP tool receives as
/// arguments).
#[derive(Subcommand)]
enum ShotExecuteAction {
    /// Compile a scene of shot records (shot-execute request, JSON file).
    Run {
        /// Compile request (JSON file).
        #[arg(long)]
        request: PathBuf,
    },
}

/// CLI face of the four generation tools: field-for-field the
/// `lumen::generation::service` request structs.
#[derive(Subcommand)]
enum GenAction {
    /// Report the lane's profile, config status, backend, engine
    /// state, admitted models, and last job result. Never starts
    /// the engine.
    Status,
    /// List registered models with modality and availability.
    Models {
        /// Lane filter: image, video, or music.
        #[arg(long)]
        lane: Option<String>,
    },
    /// Generate one image from a text prompt.
    Txt2Img {
        /// Registered image model id; omitted = configured default.
        #[arg(long)]
        model: Option<String>,
        /// Text prompt.
        #[arg(long)]
        prompt: String,
        /// Negative prompt.
        #[arg(long)]
        negative_prompt: Option<String>,
        /// Output width (positive multiple of 8 within ceilings).
        #[arg(long)]
        width: Option<u32>,
        /// Output height (positive multiple of 8 within ceilings).
        #[arg(long)]
        height: Option<u32>,
        /// Seed.
        #[arg(long)]
        seed: Option<u64>,
        /// Sampling steps.
        #[arg(long)]
        steps: Option<u32>,
        /// CFG scale.
        #[arg(long)]
        cfg: Option<f64>,
        /// Sampler name.
        #[arg(long)]
        sampler_name: Option<String>,
        /// Scheduler.
        #[arg(long)]
        scheduler: Option<String>,
    },
    /// Generate one image from a PNG source at a requested denoise.
    Img2Img {
        /// Registered image model id; omitted = configured default.
        #[arg(long)]
        model: Option<String>,
        /// Text prompt.
        #[arg(long)]
        prompt: String,
        /// Negative prompt.
        #[arg(long)]
        negative_prompt: Option<String>,
        /// Absolute path of a PNG under an allowed source root.
        #[arg(long)]
        source_path: String,
        /// Denoise, finite in [0.05, 1.0].
        #[arg(long)]
        denoise: Option<f64>,
        /// Output width (positive multiple of 8 within ceilings).
        #[arg(long)]
        width: Option<u32>,
        /// Output height (positive multiple of 8 within ceilings).
        #[arg(long)]
        height: Option<u32>,
        /// Seed.
        #[arg(long)]
        seed: Option<u64>,
        /// Sampling steps.
        #[arg(long)]
        steps: Option<u32>,
        /// CFG scale.
        #[arg(long)]
        cfg: Option<f64>,
        /// Sampler name.
        #[arg(long)]
        sampler_name: Option<String>,
        /// Scheduler.
        #[arg(long)]
        scheduler: Option<String>,
    },
}

/// The generation lane's runtime state: live under a loaded atelier
/// config, or registered-but-unconfigured when no default config
/// exists (see `lumen::generation` for the startup posture).
#[derive(Debug, Clone)]
pub enum GenerationState {
    Ready(Arc<GenerationLane>),
    Unconfigured { expected_path: PathBuf },
}

/// The engine session registry (U1): bounded at 8 live
/// sessions, ids monotonic from 1 and never reused. The std
/// Mutex is only ever held for registry bookkeeping and one
/// session call at a time — never across an `.await` (every
/// engine tool is synchronous).
#[derive(Debug)]
pub struct EngineSessions {
    next_id: u64,
    sessions: std::collections::BTreeMap<u64, RecordedSession>,
}

/// One live engine session plus the `engine-session/1` log the
/// session-record surface accumulates against it (rewrite #11):
/// every engine call the tools serve is pushed to the log as it
/// is served, so the session can be frozen into an inspectable,
/// replayable record at any point (`engine_session_freeze`).
#[derive(Debug)]
pub struct RecordedSession {
    session: EngineSession,
    log: lumen::engine_record::SessionLog,
}

impl RecordedSession {
    /// The evaluated-state evidence every logged call's outcome
    /// carries: the frame and canonical pose hash after the call.
    fn state_outcome(&self) -> serde_json::Value {
        let pose = self.session.pose();
        serde_json::json!({"frame": pose.frame, "pose_hash": pose.hash()})
    }

    /// Pushes one served call to the session log, surfacing the
    /// log's typed refusal in the tools' error shape.
    fn log_call(
        &mut self,
        tool: &str,
        args: serde_json::Value,
        outcome: serde_json::Value,
    ) -> Result<(), String> {
        self.log
            .push(tool, args, outcome)
            .map_err(|e| engine_err(e.code(), e.message().to_string()))
    }
}

/// Maximum live engine sessions per server process.
pub const ENGINE_SESSIONS_MAX: usize = 8;

#[derive(Debug, Clone)]
pub struct Lumen {
    tool_router: ToolRouter<Self>,
    /// The tool profile this process serves (core or full).
    profile: Profile,
    /// Policy check run before every tools/call; shared by clones so the
    /// session's label history is one per server process.
    enforcer: Arc<Enforcer>,
    /// The folded atelier image lane (D-143).
    generation: GenerationState,
    /// Engine evaluator sessions (U1, lumen-engine core).
    engine_sessions: Arc<std::sync::Mutex<EngineSessions>>,
    /// Bounded roll of canon_gate / canon_resolve outcomes this
    /// process has served, for the MCP Apps view (src/app.rs).
    /// Those tools are stateless per call; the roll is the only
    /// canon state the server keeps, it is append-only evidence
    /// for the view, and no tool result reads it.
    canon_roll: Arc<std::sync::Mutex<std::collections::VecDeque<serde_json::Value>>>,
    /// The Phase 1 capability stack (fold-in, 2026-12-25): the
    /// one command stack `phase1_call` executes against, so the
    /// op-log is continuous per server process, as on the
    /// crate's CLI/TUI/GUI faces.
    phase1_stack: Arc<std::sync::Mutex<lumen_phase1::CommandStack>>,
    /// The Phase 2 editor document (fold-in, 2026-12-25): the
    /// one `Editor` `editor_call` dispatches against, the state
    /// the retired lumen-phase2-mcp face held per process.
    editor_doc: Arc<std::sync::Mutex<lumen_phase2::Editor>>,
    /// The Phase 3 mesh document (fold-in, 2026-12-25): the one
    /// `MeshEditor` `mesh_call` dispatches against, seeded with
    /// the deterministic fixture the retired lumen-phase3-mcp
    /// face started from.
    mesh_doc: Arc<std::sync::Mutex<Option<lumen_phase3::MeshEditor>>>,
}

/// How many canon outcomes the Apps view's roll retains.
pub const CANON_ROLL_MAX: usize = 50;

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct SpriteInfoRequest {
    /// Project-relative path to a .png sprite.
    pub path: String,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct ValidateAtlasRequest {
    /// Project-relative path to a candidate Light Show atlas .png.
    pub path: String,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct BevyDiscoverRequest {
    /// BRP endpoint URL. Defaults to http://127.0.0.1:15702.
    /// Non-loopback hosts are rejected unless LUMEN_ALLOW_REMOTE_BRP=1.
    pub endpoint: Option<String>,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct CanonResolveRequest {
    /// Canon handle: canon://<lane>/<character>@<version>.
    pub handle: String,
    /// SHA-256 pin of the record bytes.
    pub record_sha256: String,
    /// Caller lane: qompass or ntranch.
    pub caller_lane: String,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct CanonGateRequest {
    /// Canon handle: canon://<lane>/<character>@<version>.
    pub handle: String,
    /// SHA-256 pin of the record bytes.
    pub record_sha256: String,
    /// Caller lane: qompass or ntranch.
    pub caller_lane: String,
    /// Anchor hash the artifact declares lineage from; absent = refused.
    pub anchor_sha256: Option<String>,
    /// Measured metrics keyed by band metric (proportion + register).
    pub measurements: serde_json::Value,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct CanonConvertRequest {
    /// Canon handle: canon://<lane>/<character>@<version>.
    pub handle: String,
    /// SHA-256 pin of the record bytes.
    pub record_sha256: String,
    /// Caller lane: qompass or ntranch.
    pub caller_lane: String,
    /// Anchor hash the input declares lineage from; absent = refused.
    pub anchor_sha256: Option<String>,
    /// Project-relative PNG input.
    pub input_path: String,
    /// Project-relative PNG output (written only on gate PASS).
    pub output_path: String,
    /// Measured metrics of the converted artifact, keyed by band metric.
    pub measurements: serde_json::Value,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct CanonInputRequest {
    /// anchor | turnaround | plate | reference | style-authority.
    pub kind: String,
    pub handle: String,
    pub sha256: String,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct CanonOutputRequest {
    pub handle: String,
    pub sha256: String,
    /// Measured metrics keyed by band metric.
    pub measurements: serde_json::Value,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct CanonParamsRequest {
    pub seed: Option<u64>,
    pub denoise: Option<f64>,
    pub steps: Option<u32>,
    pub cfg: Option<f64>,
    pub prompt_hash: Option<String>,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct CanonGenerateRequest {
    /// Canon handle: canon://<lane>/<character>@<version>.
    pub handle: String,
    /// SHA-256 pin of the record bytes.
    pub record_sha256: String,
    /// Caller lane: qompass or ntranch.
    pub caller_lane: String,
    /// Anchor role in the record; empty = unanchored = refused.
    pub anchor_role: String,
    pub backend: String,
    pub params: CanonParamsRequest,
    pub inputs: Vec<CanonInputRequest>,
    pub outputs: Option<Vec<CanonOutputRequest>>,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct PhaseCallRequest {
    /// The command name on the phase stack, exactly as the tool
    /// description's census spells it — or "capabilities", which
    /// returns the stack's census.
    pub name: String,
    /// The command's JSON arguments, in the shape the stack's
    /// own faces take. Omit for argument-free commands (the
    /// stacks' undo/redo commands).
    #[serde(default)]
    pub arguments: serde_json::Value,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct EngineSessionOpenRequest {
    /// Project-relative path to a lumen-rig/1 JSON document.
    pub rig_path: String,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct EngineSessionIdRequest {
    /// Engine session id from engine_session_open.
    pub session_id: u64,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct EngineSessionFreezeRequest {
    /// Engine session id from engine_session_open.
    pub session_id: u64,
    /// Project-relative path the record is written to (a `.json`
    /// document; an existing record at the path is replaced).
    pub path: String,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct EngineRecordReplayRequest {
    /// Project-relative path to an engine-session/1 record.
    pub path: String,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct EngineClipLoadRequest {
    /// Engine session id from engine_session_open.
    pub session_id: u64,
    /// Project-relative path to a torogao-motion-clip/2 JSON document.
    pub path: String,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct EngineDeliverAssetRequest {
    /// Engine session id from engine_session_open.
    pub session_id: u64,
    /// Project-relative path to the sprite/atlas asset to deliver.
    pub source_path: String,
    /// Canon handle: canon://<lane>/<character>@<version>.
    pub handle: String,
    /// SHA-256 pin of the canon record bytes.
    pub record_sha256: String,
    /// Caller lane: qompass or ntranch.
    pub caller_lane: String,
    /// Anchor hash the asset declares lineage from; absent = refused.
    pub anchor_sha256: Option<String>,
    /// Measured metrics keyed by band metric (proportion + register).
    pub measurements: serde_json::Value,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct EngineSeekRequest {
    /// Engine session id from engine_session_open.
    pub session_id: u64,
    /// Absolute integer frame to evaluate (0..=36000).
    pub frame: i64,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
pub struct EngineStepRequest {
    /// Engine session id from engine_session_open.
    pub session_id: u64,
    /// Frames to advance (1..=3600). Defaults to 1.
    pub frames: Option<i64>,
}

/// A typed engine refusal in the tools' error-JSON shape:
/// the stable code leads the message.
fn engine_err(code: &str, message: impl std::fmt::Display) -> String {
    serde_json::json!({"error": format!("{code}: {message}")}).to_string()
}

/// Resolves a project-relative JSON path against the project
/// root, fail closed: the target must exist, canonicalize
/// inside the root, and carry a `.json` extension.
fn resolve_json_path(root: &std::path::Path, user_path: &str) -> Result<PathBuf, String> {
    if user_path.is_empty() {
        return Err(engine_err("LMN-PATH", "empty path"));
    }
    let root = root
        .canonicalize()
        .map_err(|e| engine_err("LMN-PATH", format!("project root not accessible: {e}")))?;
    let candidate = root.join(user_path);
    let resolved = candidate
        .canonicalize()
        .map_err(|e| engine_err("LMN-PATH-NOT-FOUND", format!("{user_path}: {e}")))?;
    if !resolved.starts_with(&root) {
        return Err(engine_err(
            "LMN-PATH",
            format!("{user_path} escapes the project root"),
        ));
    }
    if resolved.extension().and_then(|e| e.to_str()) != Some("json") {
        return Err(engine_err(
            "LMN-PATH",
            format!("{user_path} is not a .json document"),
        ));
    }
    Ok(resolved)
}

/// Resolves a project-relative asset path against the project
/// root, fail closed: the target must exist and canonicalize
/// inside the root. Unlike [`resolve_json_path`] any extension
/// is accepted — a delivered asset is sprite/atlas bytes, not a
/// JSON document.
fn resolve_engine_asset_path(root: &std::path::Path, user_path: &str) -> Result<PathBuf, String> {
    if user_path.is_empty() {
        return Err(engine_err("LMN-PATH", "empty path"));
    }
    let root = root
        .canonicalize()
        .map_err(|e| engine_err("LMN-PATH", format!("project root not accessible: {e}")))?;
    let candidate = root.join(user_path);
    let resolved = candidate
        .canonicalize()
        .map_err(|e| engine_err("LMN-PATH-NOT-FOUND", format!("{user_path}: {e}")))?;
    if !resolved.starts_with(&root) {
        return Err(engine_err(
            "LMN-PATH",
            format!("{user_path} escapes the project root"),
        ));
    }
    Ok(resolved)
}

/// Resolves a project-relative path for WRITING a session
/// record, fail closed: the parent directory must exist and
/// canonicalize inside the project root, and the file name must
/// carry a `.json` extension. The record file itself need not
/// exist yet (freezing replaces an existing record at the path).
fn resolve_record_write_path(root: &std::path::Path, user_path: &str) -> Result<PathBuf, String> {
    if user_path.is_empty() {
        return Err(engine_err("LMN-PATH", "empty path"));
    }
    let root = root
        .canonicalize()
        .map_err(|e| engine_err("LMN-PATH", format!("project root not accessible: {e}")))?;
    let candidate = root.join(user_path);
    let parent = candidate
        .parent()
        .ok_or_else(|| engine_err("LMN-PATH", format!("{user_path} has no parent directory")))?;
    let resolved_parent = parent
        .canonicalize()
        .map_err(|e| engine_err("LMN-PATH-NOT-FOUND", format!("{user_path}: {e}")))?;
    if !resolved_parent.starts_with(&root) {
        return Err(engine_err(
            "LMN-PATH",
            format!("{user_path} escapes the project root"),
        ));
    }
    let file_name = candidate
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| engine_err("LMN-PATH", format!("{user_path} has no file name")))?;
    if std::path::Path::new(file_name)
        .extension()
        .and_then(|e| e.to_str())
        != Some("json")
    {
        return Err(engine_err(
            "LMN-PATH",
            format!("{user_path} is not a .json document"),
        ));
    }
    let resolved = resolved_parent.join(file_name);
    if resolved.is_dir() {
        return Err(engine_err(
            "LMN-PATH",
            format!("{user_path} is a directory"),
        ));
    }
    Ok(resolved)
}

/// The delivery ledger's project-relative path (U2):
/// append-only, one JSON object per delivered asset.
const DELIVERY_LEDGER_PATH: &str = "engine/deliveries.jsonl";

/// Appends one entry to the delivery ledger under the project
/// root, stamping it with its sequence number, and returns that
/// number. The sequence is the count of entries already in the
/// ledger plus one, so it is monotonic across server restarts.
/// No wall-clock field is ever written: nothing in the ledger
/// depends on when a delivery happened (determinism
/// discipline).
fn append_delivery_ledger(
    root: &std::path::Path,
    mut entry: serde_json::Value,
) -> Result<u64, String> {
    let path = root.join(DELIVERY_LEDGER_PATH);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| engine_err("LMN-LEDGER", format!("ledger directory: {e}")))?;
    }
    let existing = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(engine_err("LMN-LEDGER", format!("ledger read: {e}"))),
    };
    let seq = existing.lines().filter(|l| !l.trim().is_empty()).count() as u64 + 1;
    entry["seq"] = serde_json::json!(seq);
    let mut line = serde_json::to_string(&entry)
        .map_err(|e| engine_err("LMN-LEDGER", format!("ledger entry: {e}")))?;
    line.push('\n');
    use std::io::Write as _;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|e| engine_err("LMN-LEDGER", format!("ledger open: {e}")))?;
    file.write_all(line.as_bytes())
        .map_err(|e| engine_err("LMN-LEDGER", format!("ledger append: {e}")))?;
    Ok(seq)
}

/// Serializes a session pose in the engine tools' output
/// shape (bounded by the rig's own node/parameter caps).
fn pose_json(pose: &lumen::engine::eval::Pose) -> serde_json::Value {
    serde_json::json!({
        "frame": pose.frame,
        "pose_hash": pose.hash(),
        "nodes": pose.nodes.iter().map(|n| serde_json::json!({
            "id": n.id,
            "translation": n.translation,
            "rotation": n.rotation,
            "scale": n.scale,
            "matrix": n.matrix,
        })).collect::<Vec<_>>(),
        "parameters": pose.parameters.iter().map(|(id, v)| serde_json::json!({
            "id": id, "value": v,
        })).collect::<Vec<_>>(),
        "morphs": pose.morphs.iter().map(|(id, v)| serde_json::json!({
            "id": id, "weight": v,
        })).collect::<Vec<_>>(),
        "face": pose.face.iter().map(|(id, v)| serde_json::json!({
            "id": id, "value": v,
        })).collect::<Vec<_>>(),
        "sprites": pose.sprites.iter().map(|s| serde_json::json!({
            "node": s.node, "atlas": s.atlas, "cell": s.cell,
        })).collect::<Vec<_>>(),
    })
}

fn canon_err(e: lumen::canon_record::Refusal) -> String {
    serde_json::to_string(&e).unwrap_or_else(|_| e.to_string())
}

fn ok_json<T: serde::Serialize>(v: &T) -> String {
    serde_json::to_string_pretty(v).unwrap_or_else(|e| {
        serde_json::json!({"error": format!("serialization failed: {e}")}).to_string()
    })
}

fn err_json(e: impl std::fmt::Display) -> String {
    serde_json::json!({"error": e.to_string()}).to_string()
}

impl Lumen {
    /// Runs `f` against one engine session under the registry
    /// lock. Unknown ids are the typed `LMN-SESSION-UNKNOWN`
    /// refusal. The lock is never held across an `.await`:
    /// every engine tool is synchronous.
    fn with_engine_session<R>(
        &self,
        session_id: u64,
        f: impl FnOnce(&mut RecordedSession) -> Result<R, String>,
    ) -> Result<R, String> {
        let mut registry = self
            .engine_sessions
            .lock()
            .map_err(|_| engine_err("LMN-SESSION", "session registry lock poisoned"))?;
        let session = registry.sessions.get_mut(&session_id).ok_or_else(|| {
            engine_err(
                "LMN-SESSION-UNKNOWN",
                format!("no engine session {session_id}"),
            )
        })?;
        f(session)
    }

    /// Records one canon_gate / canon_resolve outcome on the
    /// Apps view's roll. The rendered result the caller returns
    /// is computed before this runs and is never affected by it.
    fn record_canon_outcome(&self, tool: &str, handle: &str, caller_lane: &str, rendered: &str) {
        // Classification only, for the view's roll: parse the
        // rendered result back and name its shape. A gate PASS is
        // the verdict enum rendered in its tagged shape,
        // {"verdict": "pass"}; a resolve summary is an object;
        // anything else the faces render is a refusal body.
        let parsed: Option<serde_json::Value> = serde_json::from_str(rendered).ok();
        let outcome = match (tool, &parsed) {
            ("canon_gate", Some(serde_json::Value::String(s))) if s == "Pass" => "pass",
            ("canon_gate", Some(serde_json::Value::Object(o)))
                if o.get("verdict").and_then(serde_json::Value::as_str) == Some("pass") =>
            {
                "pass"
            }
            ("canon_gate", Some(serde_json::Value::Object(o))) if o.contains_key("Refused") => {
                "refused"
            }
            ("canon_resolve", Some(serde_json::Value::Object(_))) => "served",
            _ => "refused",
        };
        let entry = serde_json::json!({
            "tool": tool,
            "handle": handle,
            "caller_lane": caller_lane,
            "outcome": outcome,
            "detail": rendered.chars().take(400).collect::<String>(),
        });
        if let Ok(mut roll) = self.canon_roll.lock() {
            if roll.len() >= CANON_ROLL_MAX {
                roll.pop_front();
            }
            roll.push_back(entry);
        }
    }

    /// The Apps view's live snapshot, built at read time: for
    /// every live session, the same status / pose / face shapes
    /// the engine tools serve — read directly from the registry
    /// without opening, stepping, or logging to any session —
    /// plus the canon roll.
    fn app_snapshot(&self) -> serde_json::Value {
        let sessions = match self.engine_sessions.lock() {
            Ok(registry) => registry
                .sessions
                .iter()
                .map(|(id, recorded)| {
                    let session = &recorded.session;
                    let rig = session.rig();
                    let pose = session.pose();
                    serde_json::json!({
                        "status": {
                            "session_id": id,
                            "rig_name": rig.name,
                            "nodes": rig.nodes.len(),
                            "parameters": rig.parameters.len(),
                            "frame": session.frame(),
                            "pose_hash": pose.hash(),
                            "clips": session.clips().iter().map(|c| serde_json::json!({
                                "name": c.name,
                                "freeze_sha256": c.computed_sha256,
                                "frozen": c.freeze_sha256.is_some(),
                                "channels": c.channels.len(),
                                "keys": c.channels.iter().map(|ch| ch.keys.len()).sum::<usize>(),
                            })).collect::<Vec<_>>(),
                            "deliveries": session.deliveries().iter().map(|d| serde_json::json!({
                                "handle": d.handle,
                                "node": d.node,
                                "source_path": d.source_path,
                                "asset_sha256": d.asset_sha256,
                                "record_sha256": d.record_sha256,
                                "keeper_chain_sha256": d.keeper_chain_sha256,
                                "caller_lane": d.caller_lane,
                            })).collect::<Vec<_>>(),
                        },
                        "pose": pose_json(pose),
                        "face": {
                            "session_id": id,
                            "frame": pose.frame,
                            "channels": pose.face.iter().map(|(cid, v)| serde_json::json!({
                                "id": cid, "value": v,
                            })).collect::<Vec<_>>(),
                        },
                    })
                })
                .collect::<Vec<_>>(),
            Err(_) => Vec::new(),
        };
        let canon = match self.canon_roll.lock() {
            Ok(roll) => roll.iter().cloned().collect::<Vec<_>>(),
            Err(_) => Vec::new(),
        };
        serde_json::json!({
            "sessions": sessions,
            "canon": canon,
            "generated_by": "lumen engine-session (MCP Apps)",
        })
    }

    /// Reads a project-relative JSON document for an engine
    /// tool: resolves under the project root, then reads the
    /// bytes (bounded by the format validators downstream).
    fn read_engine_document(&self, user_path: &str) -> Result<Vec<u8>, String> {
        let root = project_root().map_err(err_json)?;
        let resolved = resolve_json_path(&root, user_path)?;
        std::fs::read(&resolved)
            .map_err(|e| engine_err("LMN-PATH-NOT-FOUND", format!("{user_path}: {e}")))
    }
}

/// The live generation lane behind a state, or the per-call
/// `config_missing` refusal every generation face serves while
/// unconfigured. One implementation for the MCP handler state and
/// the CLI's setup-built state.
fn generation_lane_of(state: &GenerationState) -> Result<&GenerationLane, String> {
    match state {
        GenerationState::Ready(lane) => Ok(lane),
        GenerationState::Unconfigured { expected_path } => {
            Err(generation::unconfigured_refusal(expected_path))
        }
    }
}

/// Builds the generation state exactly as server startup does:
/// the lazy lane (`generation::setup_lazy`, F18 extended to the MCP
/// startup path by the Chain-3 cure, 2026-12-01) — construction
/// hashes no checkpoint, so serving starts immediately under a
/// configured HOME; a generation job still computes the admission
/// of exactly the model it selects, in full, before any generation
/// executes. A present-but-invalid config is an error, only an
/// absent default config leaves the lane unconfigured.
fn generation_state_from_setup() -> Result<GenerationState, Box<dyn std::error::Error>> {
    match generation::setup_lazy()? {
        GenerationSetup::Ready(lane) => Ok(GenerationState::Ready(Arc::new(lane))),
        GenerationSetup::Unconfigured { expected_path } => {
            Ok(GenerationState::Unconfigured { expected_path })
        }
    }
}

/// The lazy counterpart for the one-shot CLI faces (F18): no
/// checkpoint is hashed at construction.
fn generation_state_from_setup_lazy() -> Result<GenerationState, Box<dyn std::error::Error>> {
    match generation::setup_lazy()? {
        GenerationSetup::Ready(lane) => Ok(GenerationState::Ready(Arc::new(lane))),
        GenerationSetup::Unconfigured { expected_path } => {
            Ok(GenerationState::Unconfigured { expected_path })
        }
    }
}

/// F18 pre-lane validation for the CLI generation faces: load the
/// config only (hashes nothing), run the full service validation of
/// the request against it, and only then build the lazy lane. An
/// invalid request therefore refuses by name in milliseconds instead
/// of after an eager admission of every registered checkpoint; a
/// valid request proceeds to a lane that admits exactly the model it
/// selects, in full, before any generation executes. Returns the
/// state to serve the face with, or a rendered refusal / startup
/// error to print with exit code 1.
fn generation_state_for_validated(
    validate: &dyn Fn(
        &lumen::generation::config::Config,
    ) -> Result<(), lumen::generation::error::AtelierError>,
) -> Result<GenerationState, String> {
    match generation::load_config() {
        Ok(generation::ConfigSetup::Configured(config)) => match validate(&config) {
            Ok(()) => match generation::lane_lazy_from_config(config) {
                Ok(lane) => Ok(GenerationState::Ready(Arc::new(lane))),
                Err(e) => Err(format!("lumen: error: {e}")),
            },
            Err(error) => Err(generation::config_refusal(&config, &error)),
        },
        Ok(generation::ConfigSetup::Unconfigured { expected_path }) => {
            Ok(GenerationState::Unconfigured { expected_path })
        }
        Err(e) => Err(format!("lumen: error: {e}")),
    }
}

// ---------------------------------------------------------------------------
// Shared tool faces (dual-usability rewrite #5, 2026-12-01): each face
// is the single implementation behind one MCP tool and its CLI
// subcommand — same library calls, same rendered result. A face
// returns Ok(rendered) on success and Err(rendered) on refusal,
// where `rendered` is the exact string the MCP tool returns (the
// MCP method unwraps both arms identically); the CLI prints the
// same string and maps Err to exit code 1. Argument-syntax failures
// on the CLI (unreadable file, malformed JSON text) are usage
// errors (exit 2), never face results: the MCP surface receives
// already-parsed values, so no MCP refusal exists for them.
// ---------------------------------------------------------------------------

fn canon_resolve_face(root: &Path, req: CanonResolveRequest) -> Result<String, String> {
    match lumen::canon::canon_resolve(
        root,
        &lumen::canon::ResolveRequest {
            handle: req.handle,
            record_sha256: req.record_sha256,
            caller_lane: req.caller_lane,
        },
    ) {
        Ok(summary) => Ok(ok_json(&summary)),
        Err(e) => Err(canon_err(e)),
    }
}

fn canon_gate_face(root: &Path, req: CanonGateRequest) -> Result<String, String> {
    let measurements: lumen::canon_record::Measurements =
        match serde_json::from_value(req.measurements) {
            Ok(m) => m,
            Err(e) => return Err(err_json(format!("bad measurements: {e}"))),
        };
    match lumen::canon::canon_gate(
        root,
        &lumen::canon::GateRequest {
            handle: req.handle,
            record_sha256: req.record_sha256,
            caller_lane: req.caller_lane,
            anchor_sha256: req.anchor_sha256,
            measurements,
        },
    ) {
        Ok(verdict) => Ok(ok_json(&verdict)),
        Err(e) => Err(canon_err(e)),
    }
}

fn canon_generate_face(root: &Path, req: CanonGenerateRequest) -> Result<String, String> {
    let mut inputs = Vec::new();
    for input in req.inputs {
        let kind: lumen::canon::InputKind =
            match serde_json::from_value(serde_json::Value::String(input.kind.clone())) {
                Ok(k) => k,
                Err(_) => return Err(err_json(format!("bad input kind: {}", input.kind))),
            };
        inputs.push(lumen::canon::JobInput {
            kind,
            handle: input.handle,
            sha256: input.sha256,
        });
    }
    let mut outputs = Vec::new();
    for output in req.outputs.unwrap_or_default() {
        let measurements: lumen::canon_record::Measurements =
            match serde_json::from_value(output.measurements) {
                Ok(m) => m,
                Err(e) => return Err(err_json(format!("bad output measurements: {e}"))),
            };
        outputs.push(lumen::canon::JobOutput {
            handle: output.handle,
            sha256: output.sha256,
            measurements,
        });
    }
    let request = lumen::canon::GenerateRequest {
        handle: req.handle,
        record_sha256: req.record_sha256,
        caller_lane: req.caller_lane,
        anchor_role: req.anchor_role,
        backend: req.backend,
        params: lumen::canon_record::ChainParams {
            seed: req.params.seed,
            denoise: req.params.denoise,
            steps: req.params.steps,
            cfg: req.params.cfg,
            prompt_hash: req.params.prompt_hash,
        },
        inputs,
        outputs,
    };
    match lumen::canon::canon_generate(root, &request) {
        Ok(receipt) => Ok(ok_json(&receipt)),
        Err(e) => Err(canon_err(e)),
    }
}

fn canon_convert_face(root: &Path, req: CanonConvertRequest) -> Result<String, String> {
    let measurements: lumen::canon_record::Measurements =
        match serde_json::from_value(req.measurements) {
            Ok(m) => m,
            Err(e) => return Err(err_json(format!("bad measurements: {e}"))),
        };
    match lumen::canon::canon_convert(
        root,
        &lumen::canon::ConvertRequest {
            handle: req.handle,
            record_sha256: req.record_sha256,
            caller_lane: req.caller_lane,
            anchor_sha256: req.anchor_sha256,
            input_path: req.input_path,
            output_path: req.output_path,
            measurements,
        },
    ) {
        Ok(report) => Ok(ok_json(&report)),
        Err(e) => Err(canon_err(e)),
    }
}

fn ingest_clip_face(req: &IngestClipReq) -> Result<String, String> {
    match ingest_clip(req) {
        Ok(v) => Ok(ok_json(&v)),
        Err(e) => Err(err_json(e)),
    }
}

fn run_wave_declare_config_face(req: &RunWaveDeclareConfigReq) -> Result<String, String> {
    match lumen::run_wave::declare_run_config(&req.document) {
        Ok(v) => Ok(ok_json(&v)),
        Err(e) => Err(err_json(e)),
    }
}

fn run_wave_declare_wave_table_face(req: &RunWaveDeclareWaveTableReq) -> Result<String, String> {
    match lumen::run_wave::declare_wave_table(&req.document) {
        Ok(v) => Ok(ok_json(&v)),
        Err(e) => Err(err_json(e)),
    }
}

fn run_wave_declare_card_offer_face(req: &RunWaveDeclareCardOfferReq) -> Result<String, String> {
    match lumen::run_wave::declare_card_offer(&req.document) {
        Ok(v) => Ok(ok_json(&v)),
        Err(e) => Err(err_json(e)),
    }
}

fn shot_timing_check_face(req: &ShotTimingCheckReq) -> Result<String, String> {
    match lumen::timing::check_timing(req) {
        Ok(v) => Ok(ok_json(&v)),
        Err(e) => Err(err_json(e)),
    }
}

fn shot_timing_preset_face(req: &ShotTimingPresetReq) -> Result<String, String> {
    match lumen::timing::timing_preset(req) {
        Ok(v) => Ok(ok_json(&v)),
        Err(e) => Err(err_json(e)),
    }
}

fn shot_execute_face(req: &ShotExecuteReq) -> Result<String, String> {
    match lumen::shotbind::execute_scene(req) {
        Ok(v) => Ok(ok_json(&v)),
        Err(e) => Err(err_json(e)),
    }
}

/// The spec document text out of a phase1_call argument object
/// (fold-in, 2026-12-25): a free function, not a closure, so the
/// returned reference elides to the argument object lifetime.
fn phase1_spec_text(args: &serde_json::Value) -> Result<&str, String> {
    args.get("spec")
        .ok_or_else(|| "Phase1MissingArg: spec".to_string())?
        .as_str()
        .ok_or_else(|| "Phase1BadArgType: spec".to_string())
}

/// Phase 1 capability core (fold-in, 2026-12-25): parse the
/// caller's document into the named command and execute it on
/// the server's shared stack. The argument shapes are the stack
/// script faces' own, with the document supplied inline instead
/// of by path: spec.validate / register.check / blend.compile
/// take {"spec": "<document text>"}; ik.solve takes the IK
/// document itself. Parse refusals render as the script faces
/// render them; command refusals keep the core's names.
fn phase1_call_face(
    stack: &mut lumen_phase1::CommandStack,
    name: &str,
    args: &serde_json::Value,
) -> Result<String, String> {
    use lumen_phase1::{BlendSpec, Command, ProductionSpec};
    if name == "capabilities" {
        return Ok(ok_json(&serde_json::json!({
            "capabilities": lumen_phase1::CAPABILITIES,
        })));
    }
    let cmd = match name {
        "spec.validate" | "register.check" => {
            let spec = ProductionSpec::parse(phase1_spec_text(args)?).map_err(err_json)?;
            if name == "spec.validate" {
                Command::ValidateSpec(spec)
            } else {
                Command::CheckRegister(spec)
            }
        }
        "blend.compile" => {
            let spec = BlendSpec::parse(phase1_spec_text(args)?).map_err(err_json)?;
            Command::CompileBlend(spec)
        }
        "ik.solve" => {
            #[derive(serde::Deserialize)]
            struct IkDoc {
                kind: String,
                #[serde(default)]
                two_bone: Option<lumen_phase1::ik::TwoBoneConstraint>,
                #[serde(default)]
                chain: Option<lumen_phase1::ik::ChainConstraint>,
            }
            let doc: IkDoc = serde_json::from_value(args.clone())
                .map_err(|e| err_json(format!("ik doc does not parse: {e}")))?;
            match doc.kind.as_str() {
                "two-bone" => Command::SolveTwoBone(
                    doc.two_bone
                        .ok_or_else(|| err_json("ik doc missing \"two_bone\""))?,
                ),
                "chain" => Command::SolveChain(
                    doc.chain
                        .ok_or_else(|| err_json("ik doc missing \"chain\""))?,
                ),
                other => return Err(err_json(format!("unknown ik kind {other:?}"))),
            }
        }
        other => return Err(err_json(format!("Phase1UnknownTool: {other:?}"))),
    };
    match stack.execute(&cmd) {
        Ok(outcome) => Ok(ok_json(&outcome)),
        Err(e) => Err(err_json(e)),
    }
}

/// Phase 2 editor stack (fold-in, 2026-12-25): dispatch through
/// the crate's own MCP mapping, the function the retired
/// lumen-phase2-mcp face looped over. A successful command
/// returns the editor document's hash, as on that face.
fn editor_call_face(
    ed: &mut lumen_phase2::Editor,
    name: &str,
    args: &serde_json::Value,
) -> Result<String, String> {
    if name == "capabilities" {
        return Ok(ok_json(&serde_json::json!({
            "capabilities": lumen_phase2::CAPABILITIES,
        })));
    }
    match lumen_phase2::script::mcp_call(ed, name, args) {
        Ok(hash) => Ok(ok_json(&serde_json::json!({ "result": hash }))),
        Err(e) => Err(err_json(e)),
    }
}

/// Phase 3 mesh stack (fold-in, 2026-12-25): dispatch through
/// the crate's own MCP mapping, the function the retired
/// lumen-phase3-mcp face looped over. A successful command
/// returns the mesh document's hash, as on that face.
fn mesh_call_face(
    ed: &mut Option<lumen_phase3::MeshEditor>,
    name: &str,
    args: &serde_json::Value,
) -> Result<String, String> {
    if name == "capabilities" {
        return Ok(ok_json(&serde_json::json!({
            "capabilities": lumen_phase3::CAPABILITIES,
        })));
    }
    match lumen_phase3::script::mcp_call(ed, name, args) {
        Ok(hash) => Ok(ok_json(&serde_json::json!({ "result": hash }))),
        Err(e) => Err(err_json(e)),
    }
}

fn sprite_info_face(root: &Path, path: &str) -> Result<String, String> {
    match sprite_info(root, path) {
        Ok(info) => Ok(ok_json(&info)),
        Err(e) => Err(err_json(e)),
    }
}

/// The shared face behind `sprite_motion_run` and
/// `lumen sprite-motion run`: one library workflow, two surfaces.
fn sprite_motion_run_face(
    root: &Path,
    req: lumen::sprite_motion::SpriteMotionRunRequest,
) -> Result<String, String> {
    match lumen::sprite_motion::run_sprite_motion(root, &req) {
        Ok(result) => Ok(ok_json(&result)),
        Err(e) => Err(err_json(e)),
    }
}

fn validate_atlas_face(root: &Path, path: &str) -> Result<String, String> {
    match validate_atlas(root, path) {
        Ok(info) => Ok(ok_json(&info)),
        Err(e) => Err(err_json(e)),
    }
}

// Sprite-forge faces (2026-12-30): one wrapper per forge face,
// shared by the MCP tools below and the `lumen forge ...` CLI
// group (dual-face, rewrite #5).

fn forge_matte_face(root: &Path, req: forge::MatteRequest) -> Result<String, String> {
    match forge::matte_face(root, req) {
        Ok(v) => Ok(ok_json(&v)),
        Err(e) => Err(err_json(e)),
    }
}

fn forge_grid_face(root: &Path, req: forge::GridRecoverRequest) -> Result<String, String> {
    match forge::grid_recover_face(root, req) {
        Ok(v) => Ok(ok_json(&v)),
        Err(e) => Err(err_json(e)),
    }
}

fn forge_hibit_face(root: &Path, req: forge::HibitRequest) -> Result<String, String> {
    match forge::hibit_face(root, req) {
        Ok(v) => Ok(ok_json(&v)),
        Err(e) => Err(err_json(e)),
    }
}

fn forge_palette_convert_face(
    root: &Path,
    req: forge::PaletteConvertRequest,
) -> Result<String, String> {
    match forge::palette_convert_face(root, req) {
        Ok(v) => Ok(ok_json(&v)),
        Err(e) => Err(err_json(e)),
    }
}

fn forge_palette_lock_face(root: &Path, req: forge::PaletteLockRequest) -> Result<String, String> {
    match forge::palette_lock_face(root, req) {
        Ok(v) => Ok(ok_json(&v)),
        Err(e) => Err(err_json(e)),
    }
}

fn forge_register_clip_face(
    root: &Path,
    req: forge::RegisterClipRequest,
) -> Result<String, String> {
    match forge::register_clip_face(root, req) {
        Ok(v) => Ok(ok_json(&v)),
        Err(e) => Err(err_json(e)),
    }
}

fn forge_loop_select_face(root: &Path, req: forge::LoopSelectRequest) -> Result<String, String> {
    match forge::loop_select_face(root, req) {
        Ok(v) => Ok(ok_json(&v)),
        Err(e) => Err(err_json(e)),
    }
}

fn forge_sheet_qc_face(root: &Path, req: forge::SheetQcRequest) -> Result<String, String> {
    match forge::sheet_qc_face(root, req) {
        Ok(v) => Ok(ok_json(&v)),
        Err(e) => Err(err_json(e)),
    }
}

fn forge_edit_locality_face(
    root: &Path,
    req: forge::EditLocalityRequest,
) -> Result<String, String> {
    match forge::edit_locality_face(root, req) {
        Ok(v) => Ok(ok_json(&v)),
        Err(e) => Err(err_json(e)),
    }
}

fn forge_spriteframes_face(
    root: &Path,
    req: lumen::export::ExportGodotSpriteFramesRequest,
) -> Result<String, String> {
    match forge::spriteframes_face(root, req) {
        Ok(v) => Ok(ok_json(&v)),
        Err(e) => Err(err_json(e)),
    }
}

async fn discover_face(endpoint: Option<&str>) -> Result<String, String> {
    match bevy_discover(endpoint).await {
        Ok(d) => Ok(ok_json(&d)),
        Err(e) => Err(err_json(e)),
    }
}

/// The replay face behind `engine_session_replay` and
/// `lumen engine replay`: read the record document under the
/// project root (the same resolution the engine tools use), then
/// run the deterministic replay. Stateless and read-only — it
/// opens no live session — which is why this one engine verb has
/// a CLI face (see the module header's ruling amendment).
fn engine_replay_face(root: &Path, path: &str) -> Result<String, String> {
    let resolved = resolve_json_path(root, path)?;
    let bytes = std::fs::read(&resolved)
        .map_err(|e| engine_err("LMN-PATH-NOT-FOUND", format!("{path}: {e}")))?;
    match lumen::engine_record::replay(&bytes) {
        Ok(report) => Ok(ok_json(&report)),
        Err(e) => Err(engine_err(e.code(), e.message().to_string())),
    }
}

/// The upload face behind `hf_dataset_upload` and `lumen hf
/// upload`: same library call, same rendered result; an upload
/// error renders as the MCP tool's `{error, kind}` object.
async fn hf_dataset_upload_face(
    root: &Path,
    req: &HfDatasetUploadRequest,
    ctx: &HfUploadContext,
) -> Result<String, String> {
    match hf_upload::hf_dataset_upload(root, req, ctx).await {
        Ok(report) => Ok(ok_json(&report)),
        Err(e) => Err(serde_json::json!({"error": e.to_string(), "kind": e.kind()}).to_string()),
    }
}

async fn gen_status_face(state: &GenerationState) -> Result<String, String> {
    let lane = generation_lane_of(state)?;
    Ok(generation::to_json(&lane.core().status().await))
}

fn gen_models_face(state: &GenerationState, request: &ModelsRequest) -> Result<String, String> {
    let lane = generation_lane_of(state)?;
    lane.core()
        .models(request)
        .map(|value| generation::to_json(&value))
        .map_err(|error| lane.refusal(&error))
}

async fn gen_txt2img_face(
    state: &GenerationState,
    request: Txt2ImgRequest,
) -> Result<String, String> {
    let lane = generation_lane_of(state)?;
    lane.core()
        .txt2img(request)
        .await
        .map(|value| generation::to_json(&value))
        .map_err(|error| lane.refusal(&error))
}

async fn gen_img2img_face(
    state: &GenerationState,
    request: Img2ImgRequest,
) -> Result<String, String> {
    let lane = generation_lane_of(state)?;
    lane.core()
        .img2img(request)
        .await
        .map(|value| generation::to_json(&value))
        .map_err(|error| lane.refusal(&error))
}

/// Parses a JSON-valued CLI argument: inline JSON text, or
/// `@path` to read the JSON text from a file. Failures are CLI
/// usage errors, reported by the caller with exit code 2.
fn parse_json_arg(raw: &str) -> Result<serde_json::Value, String> {
    let text = match raw.strip_prefix('@') {
        Some(path) => std::fs::read_to_string(path).map_err(|e| format!("read {path}: {e}"))?,
        None => raw.to_string(),
    };
    serde_json::from_str(&text).map_err(|e| format!("bad JSON argument: {e}"))
}

/// Prints a shared face's rendered result verbatim — the exact
/// string the MCP tool returns — and maps it to a CLI exit code:
/// 0 on Ok, 1 on refusal.
fn print_face(result: Result<String, String>) -> i32 {
    match result {
        Ok(text) => {
            println!("{text}");
            0
        }
        Err(text) => {
            println!("{text}");
            1
        }
    }
}

/// Reports a CLI usage error (argument syntax, unreadable input
/// file): stderr, exit code 2 — clap's usage-error code. Distinct
/// from a face refusal (exit 1) so scripts can tell "you called
/// this wrong" from "the operation refused".
fn usage_error(message: &str) -> i32 {
    eprintln!("lumen: error: {message}");
    2
}

#[tool_router]
impl Lumen {
    pub fn new(enforcer: Arc<Enforcer>, generation: GenerationState, profile: Profile) -> Self {
        let mut tool_router = Self::tool_router();
        // The MCP Apps link (SEP-1865): engine_session_status is
        // the view's primary backing tool; its DEFINITION carries
        // _meta.ui.resourceUri. Its results are unchanged.
        if let Some(route) = tool_router.map.get_mut("engine_session_status") {
            route.attr.meta = Some(app::tool_ui_meta());
        }
        // Phase fold-in (2026-12-25): each dispatch tool's served
        // description carries its stack's command census verbatim,
        // taken from the crate's CAPABILITIES constant here at
        // construction, so the served census cannot drift from
        // the stack the tool dispatches to.
        for (tool, census) in [
            ("phase1_call", lumen_phase1::CAPABILITIES.as_slice()),
            ("editor_call", lumen_phase2::CAPABILITIES.as_slice()),
            ("mesh_call", lumen_phase3::CAPABILITIES.as_slice()),
        ] {
            if let Some(route) = tool_router.map.get_mut(tool) {
                let base = route.attr.description.take().unwrap_or_default();
                route.attr.description =
                    Some(format!("{base} Command census: {}.", census.join(", ")).into());
            }
        }
        Self {
            tool_router,
            profile,
            canon_roll: Arc::new(std::sync::Mutex::new(std::collections::VecDeque::new())),
            enforcer,
            generation,
            engine_sessions: Arc::new(std::sync::Mutex::new(EngineSessions {
                next_id: 1,
                sessions: std::collections::BTreeMap::new(),
            })),
            phase1_stack: Arc::new(std::sync::Mutex::new(lumen_phase1::CommandStack::new())),
            editor_doc: Arc::new(std::sync::Mutex::new(lumen_phase2::Editor::new())),
            mesh_doc: Arc::new(std::sync::Mutex::new(Some(lumen_phase3::MeshEditor::new(
                lumen_phase3::sphere_fixture(1800),
            )))),
        }
    }

    #[tool(
        description = "Report width, height, color type and alpha presence of a project .png sprite."
    )]
    fn sprite_info(&self, Parameters(req): Parameters<SpriteInfoRequest>) -> String {
        let root = match project_root() {
            Ok(root) => root,
            Err(e) => return err_json(e),
        };
        sprite_info_face(&root, &req.path).unwrap_or_else(|rendered| rendered)
    }

    #[tool(
        description = "Run lumen's sprite-motion workflow over its in-tree folded crates: load a candidate clip (built-in preset by name, or a project-relative clips JSON document), freeze and admit it through the SFW adapter (lumen-sprite-motion over sprite-motion-core), sample it fractionally through the core's Fritsch-Butland sampler, and build the character's meister registration. Returns the spec hash, the sampled pose, and the registration manifest. Invalid input is refused by name."
    )]
    fn sprite_motion_run(
        &self,
        Parameters(req): Parameters<lumen::sprite_motion::SpriteMotionRunRequest>,
    ) -> String {
        let root = match project_root() {
            Ok(root) => root,
            Err(e) => return err_json(e),
        };
        sprite_motion_run_face(&root, req).unwrap_or_else(|rendered| rendered)
    }

    #[tool(
        description = "Validate a .png against the Light Show atlas contract: 384x1152, 4x6 grid of 96x192 cells, RGBA."
    )]
    fn validate_atlas(&self, Parameters(req): Parameters<ValidateAtlasRequest>) -> String {
        let root = match project_root() {
            Ok(root) => root,
            Err(e) => return err_json(e),
        };
        validate_atlas_face(&root, &req.path).unwrap_or_else(|rendered| rendered)
    }

    // Sprite-forge tools (2026-12-30): the forge faces above,
    // one tool each, CLI twins under `lumen forge ...`.

    #[tool(
        description = "Soft-matte a chroma-key sprite: smoothstep alpha ramp on key distance, un-premultiply, and despill. Key is RRGGBB or estimated from the border. Returns the matte report (key, key pixels before, residual key pixels after, soft-edge pixels)."
    )]
    fn sprite_matte(&self, Parameters(req): Parameters<forge::MatteRequest>) -> String {
        let root = match project_root() {
            Ok(root) => root,
            Err(e) => return err_json(e),
        };
        forge_matte_face(&root, req).unwrap_or_else(|rendered| rendered)
    }

    #[tool(
        description = "Recover a generated picture's fake pixel grid: fit the run-boundary lattice per axis (integer and non-integer periods) and resample to the true 1x sprite by per-cell mode, optionally mapped to a locked palette first. Returns the measured periods, offsets, and logical size."
    )]
    fn sprite_grid_recover(
        &self,
        Parameters(req): Parameters<forge::GridRecoverRequest>,
    ) -> String {
        let root = match project_root() {
            Ok(root) => root,
            Err(e) => return err_json(e),
        };
        forge_grid_face(&root, req).unwrap_or_else(|rendered| rendered)
    }

    #[tool(
        description = "Hi-bit finish: derive a k-means palette (OKLab) within the colour budget, mode-downsample by the factor, close a 1px outline ring with the darkest palette entry, and emit a palette-index shade map beside the finished sprite."
    )]
    fn sprite_hibit_finish(&self, Parameters(req): Parameters<forge::HibitRequest>) -> String {
        let root = match project_root() {
            Ok(root) => root,
            Err(e) => return err_json(e),
        };
        forge_hibit_face(&root, req).unwrap_or_else(|rendered| rendered)
    }

    #[tool(
        description = "Convert a palette file between gpl, jasc, and hex text forms, colour-exact in both directions (the formats carry RGB only; alpha is written opaque)."
    )]
    fn palette_convert(&self, Parameters(req): Parameters<forge::PaletteConvertRequest>) -> String {
        let root = match project_root() {
            Ok(root) => root,
            Err(e) => return err_json(e),
        };
        forge_palette_convert_face(&root, req).unwrap_or_else(|rendered| rendered)
    }

    #[tool(
        description = "Colour-lock frames to a master still: per horizontal band, each frame pixel takes the nearest same-band master colour in OKLab. Returns the set mean colour drift (delta E) before and after; after is zero by construction."
    )]
    fn palette_lock_to_master(
        &self,
        Parameters(req): Parameters<forge::PaletteLockRequest>,
    ) -> String {
        let root = match project_root() {
            Ok(root) => root,
            Err(e) => return err_json(e),
        };
        forge_palette_lock_face(&root, req).unwrap_or_else(|rendered| rendered)
    }

    #[tool(
        description = "Register an arbitrarily-cropped clip under one fixed transform: frames plus their crop origins in the shared source space, one global translation from frame 1's ground-contact anchor, union canvas out. Returns the transform and the measured residual anchor variance (the pumping measure)."
    )]
    fn sprite_register_clip(
        &self,
        Parameters(req): Parameters<forge::RegisterClipRequest>,
    ) -> String {
        let root = match project_root() {
            Ok(root) => root,
            Err(e) => return err_json(e),
        };
        forge_register_clip_face(&root, req).unwrap_or_else(|rendered| rendered)
    }

    #[tool(
        description = "Select a gait loop from raw frames: hold-head/hold-tail trim, then the best-matching (start, end) loop span for the class (walk, idle, hover, attack, generic). Loop policy is always loop; ping-pong is never emitted."
    )]
    fn sprite_loop_select(&self, Parameters(req): Parameters<forge::LoopSelectRequest>) -> String {
        let root = match project_root() {
            Ok(root) => root,
            Err(e) => return err_json(e),
        };
        forge_loop_select_face(&root, req).unwrap_or_else(|rendered| rendered)
    }

    #[tool(
        description = "Generation-side sheet QC: chroma spill pixels, alpha components straddling cell boundaries (ownership), leg alternation on the bottom band, and NCC drift between consecutive cells. Numeric screen only; not visual approval."
    )]
    fn qa_sheet_generation(&self, Parameters(req): Parameters<forge::SheetQcRequest>) -> String {
        let root = match project_root() {
            Ok(root) => root,
            Err(e) => return err_json(e),
        };
        forge_sheet_qc_face(&root, req).unwrap_or_else(|rendered| rendered)
    }

    #[tool(
        description = "Edit locality: count pixels where the variant differs from the base inside the mask (alpha > 0) and outside it. Passes only when the out-of-region count is zero."
    )]
    fn qa_edit_locality(&self, Parameters(req): Parameters<forge::EditLocalityRequest>) -> String {
        let root = match project_root() {
            Ok(root) => root,
            Err(e) => return err_json(e),
        };
        forge_edit_locality_face(&root, req).unwrap_or_else(|rendered| rendered)
    }

    #[tool(
        description = "Export a sprite document as a Godot 4 SpriteFrames .tres: one animation per tag (or one default animation), frame durations exact at the fixed 100 fps speed, AtlasTexture regions over the frame strip."
    )]
    fn export_godot_spriteframes(
        &self,
        Parameters(req): Parameters<lumen::export::ExportGodotSpriteFramesRequest>,
    ) -> String {
        let root = match project_root() {
            Ok(root) => root,
            Err(e) => return err_json(e),
        };
        forge_spriteframes_face(&root, req).unwrap_or_else(|rendered| rendered)
    }

    #[tool(
        description = "Retarget one source motion onto a target rig through the lumen-ingest core and freeze it as a torogao-motion-clip/2 document. Takes the profile, mapping, rig and source-motion documents as raw JSON text (they are hash-pinned byte contracts), the clip name and the frame rate. Returns the frozen clip's canonical JSON text, the SHA-256 of its canonical bytes, its freeze hash, and the ingest record (pins, named losses, per-channel deviations). Unmapped joints and profile mismatches are refused by name."
    )]
    fn lumen_ingest_clip(&self, Parameters(req): Parameters<IngestClipReq>) -> String {
        ingest_clip_face(&req).unwrap_or_else(|rendered| rendered)
    }

    // Run/wave economy (M-41 lumen mirror, 2026-12-07): the lumen
    // mirror of the ardor declaration shapes, under lumen's
    // run_wave_* domain prefix. Stateless document-in/report-out
    // forms, so each carries the CLI face `lumen run-wave ...`
    // through the same face function (dual-face, rewrite #5).
    #[tool(
        description = "Declare a run/wave economy run config (run-wave-config/1 document as raw JSON text): wave budget growth, enemy cap, tier bases, retreat/defeat loot banking, placement cost ladder + refund, defection, card-offer cadence, kill windows, hit-stop + slow-mo constants — every constant is config. Returns the canonical document, its SHA-256, and derived first-wave budgets / placement costs. Invalid constants are refused by name (E_* codes)."
    )]
    fn run_wave_declare_config(
        &self,
        Parameters(req): Parameters<RunWaveDeclareConfigReq>,
    ) -> String {
        run_wave_declare_config_face(&req).unwrap_or_else(|rendered| rendered)
    }

    #[tool(
        description = "Declare a wave table (run-wave-table/1 document as raw JSON text) against its embedded run config: tier intervals with hp/attack bonuses tiling the waves, per-wave budgets capped by the config-derived budget for that wave, enemy counts under the cap. Returns the canonical document, its SHA-256, and a summary. A budget over the derived cap, an over-cap enemy count, or a tier mismatch is refused by name."
    )]
    fn run_wave_declare_wave_table(
        &self,
        Parameters(req): Parameters<RunWaveDeclareWaveTableReq>,
    ) -> String {
        run_wave_declare_wave_table_face(&req).unwrap_or_else(|rendered| rendered)
    }

    #[tool(
        description = "Declare a card offer (run-wave-offer/1 document as raw JSON text) against its embedded run config: the wave must be an offer wave (every k waves), choose_n must not exceed the offered cards and must match the config, and skip_pay must match the config's skip pay. Returns the canonical document, its SHA-256, and a summary. Violations are refused by name."
    )]
    fn run_wave_declare_card_offer(
        &self,
        Parameters(req): Parameters<RunWaveDeclareCardOfferReq>,
    ) -> String {
        run_wave_declare_card_offer_face(&req).unwrap_or_else(|rendered| rendered)
    }

    // Shot timing (anime-studio intake Phase 3, 2026-12-25): the
    // frame-accounting instruments of the production workflow, in
    // src/timing.rs. Stateless tables-in/reports-out forms, so each
    // carries the CLI face `lumen shot-timing ...` through the same
    // face function (dual-face, rewrite #5).
    #[tool(
        description = "Check a shot's hold-span table against the production timing law. Arithmetic leg: spans contiguous from frame 0, lengths summing exactly to the shot's frame count. Vocabulary leg: wind-up 6-10, smear 1-2, impact 1-2, freeze 4-8, settle 8-14 frames. Takes fps, the shot frame count, and the spans (drawing, from_frame, frames, optional role). Returns both legs' verdicts with per-role findings as data. Malformed input (fps 0, over 4096 spans, a zero-length span, an unknown role) is refused by name."
    )]
    fn shot_timing_check(&self, Parameters(req): Parameters<ShotTimingCheckReq>) -> String {
        shot_timing_check_face(&req).unwrap_or_else(|rendered| rendered)
    }

    #[tool(
        description = "Expand a named canonical timing into its segment table: HIT_34 (wind-up 8, smear 1, impact 2, freeze 6, debris-settle 17 = 34 frames), BLINK (close 2, shut 2, open 3), TALK_THREES (the closed/half/open mouth cycle, each state held three frames). Unknown preset names are refused by name."
    )]
    fn shot_timing_preset(&self, Parameters(req): Parameters<ShotTimingPresetReq>) -> String {
        shot_timing_preset_face(&req).unwrap_or_else(|rendered| rendered)
    }

    // Shot execution binding (anime-studio quality plan Q1,
    // 2026-12-25): shot records compile to the deterministic
    // shot-execution/1 frame schedule, in src/shotbind.rs.
    // A stateless records-in/document-out form, so it carries
    // the CLI face `lumen shot-execute run` through the same
    // face function (dual-face, rewrite #5).
    #[tool(
        description = "Compile a scene of shot records to its deterministic execution document (shot-execution/1): per shot the route, identity reference, frame count and measured distinct-drawing count; per frame the global and shot-local indices, the drawing, the hold-span index, and the route annotation (layer_stack on layered_code frames, layout on stage3d frames, key first/extreme/last on spec_timeline key frames). The report carries the document as canonical JSON text plus its SHA-256; compiling the same scene twice yields byte-identical documents. Refuses by name: an unknown route, hold spans that do not tile a shot exactly, a measured drawing count differing from the declared one, a duplicate shot id, a malformed key set, or a spec_timeline extreme key naming a drawing no span holds."
    )]
    fn shot_execute(&self, Parameters(req): Parameters<ShotExecuteReq>) -> String {
        shot_execute_face(&req).unwrap_or_else(|rendered| rendered)
    }

    // Phase command-stack fold-in (2026-12-25, ponytail audit
    // L-G1/L-P3): the Phase 1 capability core, the Phase 2 editor
    // stack, and the Phase 3 mesh stack, served by the root
    // server over the crates' own face functions. Stateful
    // single-face: the stacks' documents live in this server
    // process, the state the retired phase MCP faces held.
    #[tool(
        description = "Dispatch one Phase 1 capability-core command (lumen-phase1: register-elected production specs, the deterministic blending compiler, spec-level IK) on the server's shared command stack, and return the command outcome: the canonical artefact and its SHA-256. spec.validate and register.check take arguments {\"spec\": \"<production spec document text>\"}; blend.compile takes {\"spec\": \"<blend spec document text>\"}; ik.solve takes the IK document itself as arguments ({\"kind\": \"two-bone\", \"two_bone\": {...}} or {\"kind\": \"chain\", \"chain\": {...}}). The name \"capabilities\" returns the stack's census. Refusals are by name."
    )]
    fn phase1_call(&self, Parameters(req): Parameters<PhaseCallRequest>) -> String {
        let mut stack = match self.phase1_stack.lock() {
            Ok(guard) => guard,
            Err(_) => {
                return err_json("Phase1SessionUnavailable: command stack lock poisoned");
            }
        };
        phase1_call_face(&mut stack, &req.name, &req.arguments).unwrap_or_else(|rendered| rendered)
    }

    #[tool(
        description = "Dispatch one Phase 2 editor command (lumen-phase2: gizmo/weight-paint/corrective/IK authoring over the Phase 1 core) against the editor document held by this server process, and return the document hash after the command. Arguments are the command's own JSON fields, exactly as the stack's faces take them (e.g. editor.weight-paint takes {\"vertex\": 7, \"bone\": \"shoulder.L\", \"weight_milli\": 750}); editor.undo and editor.redo take no arguments. The name \"capabilities\" returns the stack's census. Refusals are by name, and a refused command never mutates the document."
    )]
    fn editor_call(&self, Parameters(req): Parameters<PhaseCallRequest>) -> String {
        let mut ed = match self.editor_doc.lock() {
            Ok(guard) => guard,
            Err(_) => {
                return err_json("EditorSessionUnavailable: editor document lock poisoned");
            }
        };
        editor_call_face(&mut ed, &req.name, &req.arguments).unwrap_or_else(|rendered| rendered)
    }

    #[tool(
        description = "Dispatch one Phase 3 mesh command (lumen-phase3: multiresolution sculpt, bounded repair, retopo, UV) against the mesh document held by this server process — seeded at launch with the stack's deterministic 1,800-vertex fixture, the retired lumen-phase3-mcp face's starting document — and return the document hash after the command. Arguments are the command's own JSON fields, exactly as the stack's faces take them (mesh.sculpt.* take {\"stroke\": {...}}, mesh.sculpt.set_level takes {\"level\": n}, the repair/retopo/UV families take {\"command\": {...}}); mesh.undo and mesh.redo take no arguments. The name \"capabilities\" returns the stack's census. Refusals are by name."
    )]
    fn mesh_call(&self, Parameters(req): Parameters<PhaseCallRequest>) -> String {
        let mut ed = match self.mesh_doc.lock() {
            Ok(guard) => guard,
            Err(_) => {
                return err_json("MeshSessionUnavailable: mesh document lock poisoned");
            }
        };
        mesh_call_face(&mut ed, &req.name, &req.arguments).unwrap_or_else(|rendered| rendered)
    }

    #[tool(
        description = "Probe a Bevy Remote Protocol endpoint and classify it: BRP-confirmed, JSON-RPC-speaking, unreachable, or not-BRP."
    )]
    async fn bevy_discover(&self, Parameters(req): Parameters<BevyDiscoverRequest>) -> String {
        discover_face(req.endpoint.as_deref())
            .await
            .unwrap_or_else(|rendered| rendered)
    }

    // Generation lane folded from atelier (D-143): descriptions,
    // annotations, and semantics are atelier's, unchanged; the tool
    // names were atelier's until the rename to lumen_* on 2026-11-29
    // (Owner ruling, 2026-11-29); the tool
    // semantics live in lumen::generation::service. Images only
    // (D-144/D-145): atelier never shipped video or music tools.
    #[tool(
        description = "Report atelier's active profile, version, config status, backend, engine state (stopped/owned_running/unowned_present/degraded), lifecycle owner, GPU, current job, queue depth, admitted models, and last job/cleanup result. Never starts the engine.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn lumen_status(&self) -> Result<String, String> {
        gen_status_face(&self.generation).await
    }

    #[tool(
        description = "List every registered model with its modality and availability (checkpoint file present): admitted ones under `models` (backend readiness, pinned-hash result), the rest under `not_admitted` with the refusal; plus the per-tool `defaults` and unimplemented roster names. Optional lane: image, video, or music. Never starts the engine.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    fn lumen_models(
        &self,
        Parameters(request): Parameters<ModelsRequest>,
    ) -> Result<String, String> {
        gen_models_face(&self.generation, &request)
    }

    #[tool(
        description = "Generate one image from a text prompt with a registered image model (`model` id, e.g. iris or wai; omitted = the configured txt2img default; an unregistered id is refused as model_unknown) through the pinned txt2img template. The server prepends its default anime style tags (anime coloring, cel shading, flat color, sharp lineart, vibrant colors, detailed eyes, shiny hair) to the prompt and merges default style exclusions (painterly, watercolor, soft shading, semi-realistic, muted/dull colors, airbrushed) into the negative prompt, skipping any already present; the parameters used report the effective prompts. Returns job ID, profile, prompt ID, parameters used, output path/SHA-256/size/dimensions, elapsed ms, and manifest path.",
        annotations(read_only_hint = false, open_world_hint = false)
    )]
    async fn lumen_txt2img(
        &self,
        Parameters(request): Parameters<Txt2ImgRequest>,
    ) -> Result<String, String> {
        gen_txt2img_face(&self.generation, request).await
    }

    #[tool(
        description = "Generate one image with a registered image model (`model` id; omitted = the configured img2img default) from one PNG source under the active profile's allowed source roots, at the requested denoise, through the pinned img2img template. The same default anime style steering as lumen_txt2img is applied to the prompts. Returns the txt2img fields plus the source SHA-256.",
        annotations(read_only_hint = false, open_world_hint = false)
    )]
    async fn lumen_img2img(
        &self,
        Parameters(request): Parameters<Img2ImgRequest>,
    ) -> Result<String, String> {
        gen_img2img_face(&self.generation, request).await
    }

    // Style ops are exposed on BOTH surfaces by decision (Matt, 2026-10-18):
    // this stdio MCP registry and the A2A registry wrap the same library
    // functions (lumen::style), so the two registrations cannot drift.
    #[tool(
        description = "Apply a named style grade preset to every layer of a project .lumen.json document."
    )]
    async fn style_apply(&self, Parameters(req): Parameters<StyleApplyReq>) -> String {
        let root = match project_root() {
            Ok(root) => root,
            Err(e) => return err_json(e),
        };
        match style_apply(&root, req).await {
            Ok(saved) => ok_json(&saved),
            Err(e) => err_json(e),
        }
    }

    #[tool(
        description = "List the style grade presets (name + description) that style_apply accepts."
    )]
    async fn style_list(&self, Parameters(_req): Parameters<StyleListReq>) -> String {
        let root = match project_root() {
            Ok(root) => root,
            Err(e) => return err_json(e),
        };
        match style_list(&root, StyleListReq {}).await {
            Ok(list) => ok_json(&list),
            Err(e) => err_json(e),
        }
    }

    // VRM ops follow the D2 pattern: registered on both surfaces (this
    // stdio registry and the A2A registry), same library functions.
    #[tool(
        description = "Grade a VRM avatar's embedded textures with a named style preset; writes the repackaged .vrm."
    )]
    async fn vrm_grade(&self, Parameters(req): Parameters<VrmGradeReq>) -> String {
        let root = match project_root() {
            Ok(root) => root,
            Err(e) => return err_json(e),
        };
        match vrm_grade(&root, req).await {
            Ok(graded) => ok_json(&graded),
            Err(e) => err_json(e),
        }
    }

    #[tool(
        description = "Inspect a VRM avatar file: flavor (VRM 1.0 or 0.x), meta name and author, embedded textures."
    )]
    async fn vrm_inspect(&self, Parameters(req): Parameters<VrmInspectReq>) -> String {
        let root = match project_root() {
            Ok(root) => root,
            Err(e) => return err_json(e),
        };
        match vrm_inspect(&root, req).await {
            Ok(info) => ok_json(&info),
            Err(e) => err_json(e),
        }
    }

    // Cel shading (SK-0702): lumen's native cel route — the
    // cel core (vendor/lumen-cel) behind src/cel.rs. FULL
    // profile only; the core set is untouched.
    #[tool(
        description = "Render a cel still: a lumen-cel-scene/1 posed mesh under a frozen lumen-cel-spec/1 (banded toon shading, single key, inverted-hull outline), written as a PNG with its section-9 census verdict.",
        annotations(open_world_hint = false)
    )]
    async fn cel_render(&self, Parameters(req): Parameters<CelRenderReq>) -> String {
        let root = match project_root() {
            Ok(root) => root,
            Err(e) => return err_json(e),
        };
        match cel_render(&root, req).await {
            Ok(rendered) => ok_json(&rendered),
            Err(e) => err_json(e),
        }
    }

    #[tool(
        description = "Judge a PNG frame by the section-9 cel census against a lumen-cel-spec/1: distinct subject values, top-8 share, band presence per material, melt findings.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn cel_census(&self, Parameters(req): Parameters<CelCensusReq>) -> String {
        let root = match project_root() {
            Ok(root) => root,
            Err(e) => return err_json(e),
        };
        match cel_census(&root, req).await {
            Ok(report) => ok_json(&report),
            Err(e) => err_json(e),
        }
    }

    // Canon machinery (B2, D-292/D-312): lumen::canon over the
    // absorbed canon-record/1 crate. Four tools; canon_convert
    // landed with the 1.0 close-out (R-607) — handled conversion
    // only, existing conversion behaviour is unchanged without a
    // handle (SPEC §6).
    #[tool(
        description = "Resolve a canon handle (canon://<lane>/<character>@<version> + record SHA-256) to a record summary. Lane law enforced: nsfw records are refused to qompass callers.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    fn canon_resolve(&self, Parameters(req): Parameters<CanonResolveRequest>) -> String {
        let root = match project_root() {
            Ok(root) => root,
            Err(e) => return err_json(e),
        };
        let (handle, lane) = (req.handle.clone(), req.caller_lane.clone());
        let rendered = canon_resolve_face(&root, req).unwrap_or_else(|rendered| rendered);
        self.record_canon_outcome("canon_resolve", &handle, &lane, &rendered);
        rendered
    }

    #[tool(
        description = "Gate an artifact's measurements against a canon record: proportion + register bands, per-metric deltas on drift. Requires declared anchor lineage; PASS releases to the eye sheet, never to adoption.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    fn canon_gate(&self, Parameters(req): Parameters<CanonGateRequest>) -> String {
        let root = match project_root() {
            Ok(root) => root,
            Err(e) => return err_json(e),
        };
        let (handle, lane) = (req.handle.clone(), req.caller_lane.clone());
        let rendered = canon_gate_face(&root, req).unwrap_or_else(|rendered| rendered);
        self.record_canon_outcome("canon_gate", &handle, &lane, &rendered);
        rendered
    }

    #[tool(
        description = "Anchored generation broker: a job requires a canon handle, an anchor role, the keeper anchor + style-authority hashes in its inputs, and turnaround + plate reference inputs. There is no unanchored mode. Validates pre-generation, gates any supplied outputs, and persists a workflow-JSON provenance receipt.",
        annotations(read_only_hint = false, open_world_hint = false)
    )]
    fn canon_generate(&self, Parameters(req): Parameters<CanonGenerateRequest>) -> String {
        let root = match project_root() {
            Ok(root) => root,
            Err(e) => return err_json(e),
        };
        canon_generate_face(&root, req).unwrap_or_else(|rendered| rendered)
    }

    #[tool(
        description = "Convert a project PNG under a canon record: the record's palette governs a colour remap (nearest palette colour within its tolerance), and the converted artifact is gated against the record's proportion + register bands before anything is written. Requires a canon handle and adopted anchor lineage; lane law enforced. Without a handle this conversion does not exist — the other conversion tools keep their unhandled behaviour.",
        annotations(read_only_hint = false, open_world_hint = false)
    )]
    fn canon_convert(&self, Parameters(req): Parameters<CanonConvertRequest>) -> String {
        let root = match project_root() {
            Ok(root) => root,
            Err(e) => return err_json(e),
        };
        canon_convert_face(&root, req).unwrap_or_else(|rendered| rendered)
    }

    // Generated-media backup (src/hf_upload.rs): the estate rule
    // that finished generated media uploads to Hugging Face
    // immediately, labelled candidate. Lane-neutral machinery —
    // dataset, manifest and metadata are all parameters; no content
    // lives in the tool. No A2A registration; the CLI face is
    // `lumen hf upload` (build-out F7, D2 item T3).
    #[tool(
        description = "Upload generated media to a Hugging Face dataset from a manifest (manifest_path, or manifest inline): every file's sha256 is asserted before upload, identical remote files are skipped, a different remote hash is a hard stop, metadata rows merge into the dataset's metadata file in the same commit, verified by LFS sha256 read-back; pending_flag_path is removed only after verification passes. Token read from `pass` at runtime (entry named by pass_entry), never logged or persisted. dry_run returns the validated plan (no token read, no network). Errors carry a machine-readable `kind` (secret_unavailable = pass entry unreadable; nothing attempted).",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    async fn hf_dataset_upload(
        &self,
        Parameters(req): Parameters<HfDatasetUploadRequest>,
    ) -> String {
        let root = match project_root() {
            Ok(root) => root,
            Err(e) => return err_json(e),
        };
        let ctx = HfUploadContext::production(&req.pass_entry);
        hf_dataset_upload_face(&root, &req, &ctx)
            .await
            .unwrap_or_else(|rendered| rendered)
    }

    // Engine core (U1-U3, lumen-engine): thin wrappers over
    // lumen::engine::eval::EngineSession. Alphabetical within
    // this block.
    //
    // Deliberately MCP-only (single-face ruling, dual-usability
    // rewrite #5, 2026-12-01): a session id names state inside
    // this server process, and a CLI invocation is a fresh
    // process per command, so no CLI face can honour the
    // open -> step -> capture conversation. Parity for the
    // domain lives in the shared core itself (lumen-engine),
    // which code callers drive directly. See
    // LUMEN-PARITY-RECORD.md.
    //
    // Exception (build-out F7, 2026-12-01, adopting drift-audit
    // D2 item T2): `engine_session_replay` below is NOT covered
    // by this ruling. Replay names no session id, opens no live
    // session, and is read-only — a record path in, a report
    // out — so the session-state cause is factually inapplicable
    // to it, and it carries the CLI face `lumen engine replay
    // <path>` through the shared `engine_replay_face`. The
    // other eleven engine tools remain single-face under the
    // ruling above.
    #[tool(
        description = "Canonical pose snapshot of an engine session at its current frame, with its SHA-256: the replay artefact. The snapshot is exactly the canonical pose serialization whose hash engine_step, engine_seek and engine_pose report (one serialization, one hash).",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    fn engine_capture(&self, Parameters(req): Parameters<EngineSessionIdRequest>) -> String {
        let capture = self.with_engine_session(req.session_id, |recorded| {
            let pose = recorded.session.pose();
            let snapshot = serde_json::json!({
                "session_id": req.session_id,
                "frame": pose.frame,
                "sha256": pose.hash(),
                "pose_hash": pose.hash(),
                "canonical": pose.canonical(),
            });
            recorded.log_call(
                "engine_capture",
                serde_json::json!({"session_id": req.session_id}),
                recorded.state_outcome(),
            )?;
            Ok(snapshot)
        });
        match capture {
            Ok(capture) => ok_json(&capture),
            Err(e) => e,
        }
    }

    #[tool(
        description = "Parse, validate and freeze-check a torogao-motion-clip/2 document (project-relative) into an engine session; returns the freeze hash and census. Malformed documents are refused with the format's typed TG-CLIP-* codes; channels targeting nodes, morphs or parameters the rig does not declare are refused.",
        annotations(read_only_hint = false, open_world_hint = false)
    )]
    fn engine_clip_load(&self, Parameters(req): Parameters<EngineClipLoadRequest>) -> String {
        let bytes = match self.read_engine_document(&req.path) {
            Ok(bytes) => bytes,
            Err(e) => return e,
        };
        let loaded = self.with_engine_session(req.session_id, |recorded| {
            let clip = recorded
                .session
                .load_clip(&bytes)
                .map_err(|e| engine_err(e.code(), e.message().to_string()))?;
            let document: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| {
                engine_err(
                    "LMN-RECORD-DOCUMENT",
                    format!("loaded clip is not a JSON document: {e}"),
                )
            })?;
            let sha256 = lumen::engine_record::document_sha256(&document);
            let computed_sha256 = clip.computed_sha256.clone();
            recorded
                .log
                .add_clip_document(
                    &req.path,
                    document,
                    clip.freeze_sha256.clone(),
                    computed_sha256.clone(),
                )
                .map_err(|e| engine_err(e.code(), e.message().to_string()))?;
            let mut outcome = recorded.state_outcome();
            outcome["freeze_sha256"] = serde_json::json!(computed_sha256);
            recorded.log_call(
                "engine_clip_load",
                serde_json::json!({
                    "session_id": req.session_id,
                    "path": req.path,
                    "sha256": sha256,
                }),
                outcome,
            )?;
            Ok(serde_json::json!({
                "session_id": req.session_id,
                "name": clip.name,
                "freeze_sha256": clip.computed_sha256,
                "frozen": clip.freeze_sha256.is_some(),
                "channels": clip.channels.len(),
                "keys": clip.channels.iter().map(|c| c.keys.len()).sum::<usize>(),
                "range": [clip.range_start, clip.range_end],
                "loop_range": clip.loop_range.map(|(s, e)| [s, e]),
            }))
        });
        match loaded {
            Ok(report) => ok_json(&report),
            Err(e) => e,
        }
    }

    #[tool(
        description = "Canon-gate a sprite/atlas asset (project-relative) against a canon record and, on PASS only, bind it into an engine session as a sprite delivery with a provenance record (canon record hash, asset SHA-256, keeper-chain head), appending one entry to the project delivery ledger (engine/deliveries.jsonl). On gate FAIL nothing is bound and nothing is written: drift returns the gate's drift_detected refusal, an absent or unadopted anchor its typed refusal, an unknown record pin record_stale.",
        annotations(read_only_hint = false, open_world_hint = false)
    )]
    fn engine_deliver_asset(
        &self,
        Parameters(req): Parameters<EngineDeliverAssetRequest>,
    ) -> String {
        // (a) Session first: an unknown session refuses before
        // any file is read, gated, bound, or written.
        {
            let registry = match self.engine_sessions.lock() {
                Ok(registry) => registry,
                Err(_) => return engine_err("LMN-SESSION", "session registry lock poisoned"),
            };
            if !registry.sessions.contains_key(&req.session_id) {
                return engine_err(
                    "LMN-SESSION-UNKNOWN",
                    format!("no engine session {}", req.session_id),
                );
            }
        }
        let root = match project_root() {
            Ok(root) => root,
            Err(e) => return err_json(e),
        };
        // (a) The asset, resolved + read under the project root.
        let resolved = match resolve_engine_asset_path(&root, &req.source_path) {
            Ok(path) => path,
            Err(e) => return e,
        };
        let bytes = match std::fs::read(&resolved) {
            Ok(bytes) => bytes,
            Err(e) => {
                return engine_err("LMN-PATH-NOT-FOUND", format!("{}: {e}", req.source_path));
            }
        };
        let asset_sha256 = lumen::canon_record::sha256_hex(&bytes);
        // The arguments the session record will carry for this
        // call, captured before `measurements` moves into the
        // gate. The call is logged only after the delivery
        // binds: a refused delivery leaves no log entry, exactly
        // as it leaves no binding and no ledger line.
        let deliver_args = serde_json::json!({
            "session_id": req.session_id,
            "source_path": req.source_path,
            "handle": req.handle,
            "record_sha256": req.record_sha256,
            "caller_lane": req.caller_lane,
            "anchor_sha256": req.anchor_sha256,
            "measurements": req.measurements,
        });
        let measurements: lumen::canon_record::Measurements =
            match serde_json::from_value(req.measurements) {
                Ok(m) => m,
                Err(e) => return err_json(format!("bad measurements: {e}")),
            };
        // (b) The canon gate, the same lumen::canon::canon_gate
        // the canon_gate tool serves — no parallel gate. FAIL
        // is a typed refusal and nothing below runs, so on FAIL
        // nothing is bound and nothing is written.
        let verdict = match lumen::canon::canon_gate(
            &root,
            &lumen::canon::GateRequest {
                handle: req.handle.clone(),
                record_sha256: req.record_sha256.clone(),
                caller_lane: req.caller_lane.clone(),
                anchor_sha256: req.anchor_sha256.clone(),
                measurements,
            },
        ) {
            Ok(verdict) => verdict,
            Err(e) => return canon_err(e),
        };
        if let lumen::canon_record::GateVerdict::Refused(refusal) = verdict {
            return canon_err(refusal);
        }
        // Provenance: the record's keeper-chain head, read back
        // through the same resolved-record surface canon_resolve
        // serves.
        let keeper_chain_sha256 = match lumen::canon::canon_resolve(
            &root,
            &lumen::canon::ResolveRequest {
                handle: req.handle.clone(),
                record_sha256: req.record_sha256.clone(),
                caller_lane: req.caller_lane.clone(),
            },
        ) {
            Ok(summary) => summary.chain_head_sha256,
            Err(e) => return canon_err(e),
        };
        // (c)+(d) Ledger, then binding, under the registry lock:
        // the ledger append runs first so a ledger failure
        // leaves the session untouched, and the bind cannot
        // fail once the session is in hand. A session closed
        // since step (a) refuses here with nothing written.
        let mut registry = match self.engine_sessions.lock() {
            Ok(registry) => registry,
            Err(_) => return engine_err("LMN-SESSION", "session registry lock poisoned"),
        };
        let recorded = match registry.sessions.get_mut(&req.session_id) {
            Some(recorded) => recorded,
            None => {
                return engine_err(
                    "LMN-SESSION-UNKNOWN",
                    format!("no engine session {}", req.session_id),
                );
            }
        };
        let (rig_name, node) = {
            let rig = recorded.session.rig();
            let node = rig
                .sprites
                .iter()
                .find(|sprite| sprite.atlas == req.source_path)
                .map(|sprite| rig.nodes[sprite.node].id.clone());
            (rig.name.clone(), node)
        };
        let entry = serde_json::json!({
            "session_id": req.session_id,
            "rig_name": rig_name,
            "handle": req.handle,
            "node": node,
            "source_path": req.source_path,
            "asset_sha256": asset_sha256,
            "record_sha256": req.record_sha256,
            "keeper_chain_sha256": keeper_chain_sha256,
            "anchor_sha256": req.anchor_sha256,
            "caller_lane": req.caller_lane,
        });
        let seq = match append_delivery_ledger(&root, entry) {
            Ok(seq) => seq,
            Err(e) => return e,
        };
        recorded
            .session
            .bind_delivery(lumen::engine::eval::DeliveredAsset {
                handle: req.handle.clone(),
                node: node.clone(),
                source_path: req.source_path.clone(),
                asset_sha256: asset_sha256.clone(),
                record_sha256: req.record_sha256.clone(),
                keeper_chain_sha256: keeper_chain_sha256.clone(),
                caller_lane: req.caller_lane.clone(),
            });
        let result = serde_json::json!({
            "session_id": req.session_id,
            "handle": req.handle,
            "node": node,
            "source_path": req.source_path,
            "asset_sha256": asset_sha256,
            "record_sha256": req.record_sha256,
            "keeper_chain_sha256": keeper_chain_sha256,
            "anchor_sha256": req.anchor_sha256,
            "caller_lane": req.caller_lane,
            "gate": "pass",
            "ledger_path": DELIVERY_LEDGER_PATH,
            "ledger_seq": seq,
        });
        if let Err(e) = recorded.log_call("engine_deliver_asset", deliver_args, result.clone()) {
            return e;
        }
        ok_json(&result)
    }

    #[tool(
        description = "Resolved face channel values of an engine session at its current frame: the session's loaded face blocks (Fac_* panel morphs and mat.* material channels) solved and composed by the facestate module. Empty when no loaded clip carries a face block.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    fn engine_face_state(&self, Parameters(req): Parameters<EngineSessionIdRequest>) -> String {
        let state = self.with_engine_session(req.session_id, |recorded| {
            let pose = recorded.session.pose();
            let state = serde_json::json!({
                "session_id": req.session_id,
                "frame": pose.frame,
                "channels": pose.face.iter().map(|(id, v)| serde_json::json!({
                    "id": id, "value": v,
                })).collect::<Vec<_>>(),
            });
            recorded.log_call(
                "engine_face_state",
                serde_json::json!({"session_id": req.session_id}),
                recorded.state_outcome(),
            )?;
            Ok(state)
        });
        match state {
            Ok(state) => ok_json(&state),
            Err(e) => e,
        }
    }

    #[tool(
        description = "Current pose of an engine session: per-node world transforms, parameter values, morph weights and sprite cell selections, plus the canonical pose hash.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    fn engine_pose(&self, Parameters(req): Parameters<EngineSessionIdRequest>) -> String {
        let pose = self.with_engine_session(req.session_id, |recorded| {
            let pose = pose_json(recorded.session.pose());
            recorded.log_call(
                "engine_pose",
                serde_json::json!({"session_id": req.session_id}),
                recorded.state_outcome(),
            )?;
            Ok(pose)
        });
        match pose {
            Ok(pose) => ok_json(&pose),
            Err(e) => e,
        }
    }

    #[tool(
        description = "Evaluate an engine session at an absolute integer frame (pure recompute; seek equals step bit for bit). Returns the frame and pose hash.",
        annotations(read_only_hint = false, open_world_hint = false)
    )]
    fn engine_seek(&self, Parameters(req): Parameters<EngineSeekRequest>) -> String {
        let result = self.with_engine_session(req.session_id, |recorded| {
            let pose = recorded
                .session
                .seek(req.frame)
                .map_err(|e| engine_err(e.code(), e.message().to_string()))?;
            let (frame, pose_hash) = (pose.frame, pose.hash());
            recorded.log_call(
                "engine_seek",
                serde_json::json!({"session_id": req.session_id, "frame": req.frame}),
                serde_json::json!({"frame": frame, "pose_hash": pose_hash}),
            )?;
            Ok(serde_json::json!({
                "session_id": req.session_id,
                "frame": frame,
                "pose_hash": pose_hash,
            }))
        });
        match result {
            Ok(report) => ok_json(&report),
            Err(e) => e,
        }
    }

    #[tool(
        description = "Drop an engine session, freeing its registry slot.",
        annotations(read_only_hint = false, open_world_hint = false)
    )]
    fn engine_session_close(&self, Parameters(req): Parameters<EngineSessionIdRequest>) -> String {
        let mut registry = match self.engine_sessions.lock() {
            Ok(registry) => registry,
            Err(_) => return engine_err("LMN-SESSION", "session registry lock poisoned"),
        };
        let recorded = match registry.sessions.get_mut(&req.session_id) {
            Some(recorded) => recorded,
            None => {
                return engine_err(
                    "LMN-SESSION-UNKNOWN",
                    format!("no engine session {}", req.session_id),
                );
            }
        };
        // The close is the log's last entry, pushed before the
        // session drops. A record is frozen while the session
        // lives, so a frozen record never carries its session's
        // close; the entry exists so the in-memory log is a
        // complete account of the session's calls.
        let mut outcome = recorded.state_outcome();
        outcome["closed"] = serde_json::json!(true);
        if let Err(e) = recorded.log_call(
            "engine_session_close",
            serde_json::json!({"session_id": req.session_id}),
            outcome,
        ) {
            return e;
        }
        registry.sessions.remove(&req.session_id);
        ok_json(&serde_json::json!({
            "session_id": req.session_id, "closed": true,
        }))
    }

    #[tool(
        description = "Freeze an engine session into an engine-session/1 record at a project-relative .json path: every logged call with its arguments and evaluated-state outcome, the embedded rig and clip documents, and the final evaluated state, sealed by a record SHA-256. The record is the replay artefact for engine_session_replay. Freezing neither closes nor alters the session, and a session may be frozen more than once (an existing record at the path is replaced).",
        annotations(read_only_hint = false, open_world_hint = false)
    )]
    fn engine_session_freeze(
        &self,
        Parameters(req): Parameters<EngineSessionFreezeRequest>,
    ) -> String {
        let root = match project_root() {
            Ok(root) => root,
            Err(e) => return err_json(e),
        };
        let resolved = match resolve_record_write_path(&root, &req.path) {
            Ok(path) => path,
            Err(e) => return e,
        };
        let frozen = self.with_engine_session(req.session_id, |recorded| {
            let pose = recorded.session.pose();
            recorded
                .log
                .freeze(lumen::engine_record::FinalState {
                    frame: pose.frame,
                    pose_hash: pose.hash(),
                    canonical: pose.canonical(),
                })
                .map_err(|e| engine_err(e.code(), e.message().to_string()))
        });
        let record = match frozen {
            Ok(record) => record,
            Err(e) => return e,
        };
        let mut text = match serde_json::to_string_pretty(&record) {
            Ok(text) => text,
            Err(e) => {
                return engine_err("LMN-RECORD-FORMAT", format!("record not serializable: {e}"));
            }
        };
        text.push('\n');
        if let Err(e) = std::fs::write(&resolved, text) {
            return engine_err("LMN-PATH", format!("{}: {e}", req.path));
        }
        ok_json(&serde_json::json!({
            "session_id": req.session_id,
            "path": req.path,
            "format": record.format,
            "record_sha256": record.record_sha256,
            "calls": record.calls.len(),
            "frame": record.final_state.frame,
            "pose_hash": record.final_state.pose_hash,
            "residue": record.residue,
        }))
    }

    #[tool(
        description = "Load a lumen-rig/1 document (project-relative) and open an evaluator session (bounded: 8 live sessions, monotonic ids). Returns the session id and rig summary. A missing or invalid rig is a typed refusal.",
        annotations(read_only_hint = false, open_world_hint = false)
    )]
    fn engine_session_open(&self, Parameters(req): Parameters<EngineSessionOpenRequest>) -> String {
        let bytes = match self.read_engine_document(&req.rig_path) {
            Ok(bytes) => bytes,
            Err(e) => return e,
        };
        let rig = match Rig::parse(&bytes) {
            Ok(rig) => rig,
            Err(e) => return engine_err(e.code(), e.message().to_string()),
        };
        let summary = serde_json::json!({
            "rig_name": rig.name,
            "nodes": rig.nodes.len(),
            "parameters": rig.parameters.len(),
            "morphs": rig.morphs.len(),
            "sprites": rig.sprites.len(),
            "constraints": rig.constraints.len(),
        });
        let mut registry = match self.engine_sessions.lock() {
            Ok(registry) => registry,
            Err(_) => return engine_err("LMN-SESSION", "session registry lock poisoned"),
        };
        if registry.sessions.len() >= ENGINE_SESSIONS_MAX {
            return engine_err(
                "LMN-SESSION-FULL",
                format!("{ENGINE_SESSIONS_MAX} engine sessions already live"),
            );
        }
        let session_id = registry.next_id;
        registry.next_id += 1;
        let rig_name = rig.name.clone();
        let session = EngineSession::new(rig);
        let pose_hash = session.pose().hash();
        let document: serde_json::Value = match serde_json::from_slice(&bytes) {
            Ok(document) => document,
            Err(e) => {
                return engine_err(
                    "LMN-RECORD-DOCUMENT",
                    format!("opened rig is not a JSON document: {e}"),
                );
            }
        };
        let mut log =
            lumen::engine_record::SessionLog::new(session_id, &req.rig_path, &rig_name, document);
        if let Err(e) = log.push(
            "engine_session_open",
            serde_json::json!({"rig_path": req.rig_path}),
            serde_json::json!({"frame": 0, "pose_hash": pose_hash}),
        ) {
            return engine_err(e.code(), e.message().to_string());
        }
        registry
            .sessions
            .insert(session_id, RecordedSession { session, log });
        ok_json(&serde_json::json!({
            "session_id": session_id,
            "frame": 0,
            "pose_hash": pose_hash,
            "rig": summary,
        }))
    }

    #[tool(
        description = "Replay an engine-session/1 record (project-relative) against the deterministic evaluator: re-applies the record's logged calls to a fresh session over its embedded rig and clip documents and verifies every recorded outcome and the final state. Canon-gated deliveries are provenance-logged in the record and named as residue, never replayed. Tampering (record hash), divergence, and unparseable records are typed refusals. Opens no live session.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    fn engine_session_replay(
        &self,
        Parameters(req): Parameters<EngineRecordReplayRequest>,
    ) -> String {
        let root = match project_root() {
            Ok(root) => root,
            Err(e) => return err_json(e),
        };
        engine_replay_face(&root, &req.path).unwrap_or_else(|rendered| rendered)
    }

    #[tool(
        description = "Engine session status: rig summary, current frame, and the loaded clips with their freeze hashes.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    fn engine_session_status(&self, Parameters(req): Parameters<EngineSessionIdRequest>) -> String {
        let status = self.with_engine_session(req.session_id, |recorded| {
            let rig = recorded.session.rig();
            let status = serde_json::json!({
                "session_id": req.session_id,
                "rig_name": rig.name,
                "nodes": rig.nodes.len(),
                "parameters": rig.parameters.len(),
                "frame": recorded.session.frame(),
                "pose_hash": recorded.session.pose().hash(),
                "clips": recorded.session.clips().iter().map(|c| serde_json::json!({
                    "name": c.name,
                    "freeze_sha256": c.computed_sha256,
                    "frozen": c.freeze_sha256.is_some(),
                    "channels": c.channels.len(),
                    "keys": c.channels.iter().map(|ch| ch.keys.len()).sum::<usize>(),
                })).collect::<Vec<_>>(),
                "deliveries": recorded.session.deliveries().iter().map(|d| serde_json::json!({
                    "handle": d.handle,
                    "node": d.node,
                    "source_path": d.source_path,
                    "asset_sha256": d.asset_sha256,
                    "record_sha256": d.record_sha256,
                    "keeper_chain_sha256": d.keeper_chain_sha256,
                    "caller_lane": d.caller_lane,
                })).collect::<Vec<_>>(),
            });
            let mut outcome = recorded.state_outcome();
            outcome["clips"] = serde_json::json!(recorded.session.clips().len());
            outcome["deliveries"] = serde_json::json!(recorded.session.deliveries().len());
            recorded.log_call(
                "engine_session_status",
                serde_json::json!({"session_id": req.session_id}),
                outcome,
            )?;
            Ok(status)
        });
        match status {
            Ok(status) => ok_json(&status),
            Err(e) => e,
        }
    }

    #[tool(
        description = "Advance an engine session N frames (1..=3600, default 1) at the fixed step; returns the new frame and pose hash.",
        annotations(read_only_hint = false, open_world_hint = false)
    )]
    fn engine_step(&self, Parameters(req): Parameters<EngineStepRequest>) -> String {
        let frames = req.frames.unwrap_or(1);
        let result = self.with_engine_session(req.session_id, |recorded| {
            let pose = recorded
                .session
                .step(frames)
                .map_err(|e| engine_err(e.code(), e.message().to_string()))?;
            let (frame, pose_hash) = (pose.frame, pose.hash());
            recorded.log_call(
                "engine_step",
                serde_json::json!({"session_id": req.session_id, "frames": frames}),
                serde_json::json!({"frame": frame, "pose_hash": pose_hash}),
            )?;
            Ok(serde_json::json!({
                "session_id": req.session_id,
                "frame": frame,
                "pose_hash": pose_hash,
            }))
        });
        match result {
            Ok(report) => ok_json(&report),
            Err(e) => e,
        }
    }

    // The estate-rig/1 rig surface (VTuber grill item 7, iki
    // fold-in): six stateless tools over the lumen-rig crate, in
    // lumen's lumen_* naming, full profile only (the core profile
    // is pinned byte-for-byte by the D-143 fold baselines).
    #[tool(
        description = "Validate an estate-rig/1 model (model_json as raw JSON text, or model_path): returns valid + counts, or the one path-qualified refusal (fail-fast validator).",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    fn lumen_rig_validate(&self, Parameters(req): Parameters<RigValidateReq>) -> String {
        let root = match project_root() {
            Ok(root) => root,
            Err(e) => return err_json(e),
        };
        match rig_validate_face(&root, &req) {
            Ok(v) => ok_json(&v),
            Err(e) => err_json(e),
        }
    }

    #[tool(
        description = "Describe an estate-rig/1 model (model_json or model_path): parts with rest boxes and warp stops, parameters, expressions/motions/loops summary — the patch-writer's view.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    fn lumen_rig_describe(&self, Parameters(req): Parameters<RigDescribeReq>) -> String {
        let root = match project_root() {
            Ok(root) => root,
            Err(e) => return err_json(e),
        };
        match rig_describe_face(&root, &req) {
            Ok(v) => ok_json(&v),
            Err(e) => err_json(e),
        }
    }

    #[tool(
        description = "Measure a role-named PNG layer set (layers: [{role, path}], full-canvas, same size) without building a rig: alpha boxes, centroids, head half-width at the eye row, mouth dark runs, iris/eye fit and cropped-edge flags, fitted turn shifts with the clamp reported. Refusals are by name (missing required role, partial/mixed lip set, zero-alpha layer, size mismatch).",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    fn lumen_rig_measure_layers(&self, Parameters(req): Parameters<RigMeasureLayersReq>) -> String {
        let root = match project_root() {
            Ok(root) => root,
            Err(e) => return err_json(e),
        };
        match rig_measure_layers_face(&root, &req) {
            Ok(v) => ok_json(&v),
            Err(e) => err_json(e),
        }
    }

    #[tool(
        description = "Auto-rig an estate-rig/1 model from a role-named PNG layer set (layers: [{role, path}], plus name and optional output_path): deterministic pixel-measurement rigger — same layer set yields byte-identical model JSON. Writes the model to output_path when given, else returns it inline with its SHA-256.",
        annotations(read_only_hint = false, open_world_hint = false)
    )]
    fn lumen_rig_auto_from_layers(
        &self,
        Parameters(req): Parameters<RigAutoFromLayersReq>,
    ) -> String {
        let root = match project_root() {
            Ok(root) => root,
            Err(e) => return err_json(e),
        };
        match rig_auto_from_layers_face(&root, &req) {
            Ok(v) => ok_json(&v),
            Err(e) => err_json(e),
        }
    }

    #[tool(
        description = "Render named poses of an estate-rig/1 model (model_json or model_path; poses: [{name, parameters}] — a pose with an empty parameter set named after an expression renders that expression) through the deterministic CPU driven render: per-pose SHA-256 + PNG (written to output_dir when given, else base64 inline).",
        annotations(read_only_hint = false, open_world_hint = false)
    )]
    fn lumen_rig_render_poses(&self, Parameters(req): Parameters<RigRenderPosesReq>) -> String {
        let root = match project_root() {
            Ok(root) => root,
            Err(e) => return err_json(e),
        };
        match rig_render_poses_face(&root, &req) {
            Ok(v) => ok_json(&v),
            Err(e) => err_json(e),
        }
    }

    #[tool(
        description = "Probe an estate-rig/1 model (model_json or model_path): driven self-check — rest pose plus every parameter at min/max rendered, fold/degenerate-triangle and out-of-canvas parts reported by name.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    fn lumen_rig_probe(&self, Parameters(req): Parameters<RigProbeReq>) -> String {
        let root = match project_root() {
            Ok(root) => root,
            Err(e) => return err_json(e),
        };
        match rig_probe_face(&root, &req) {
            Ok(v) => ok_json(&v),
            Err(e) => err_json(e),
        }
    }
}

#[tool_handler]
impl ServerHandler for Lumen {
    /// Policy enforcement point: every tools/call is admitted (or refused
    /// with a structured denial) before the routed tool runs.
    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        if !self.profile.admits(&request.name) {
            return Ok(CallToolResult::error(
                serde_json::json!({
                    "error": "tool_not_in_profile",
                    "tool": request.name,
                    "profile": self.profile.name(),
                    "detail": "this tool is not served under the core profile; relaunch the server with --profile full",
                })
                .to_string()
                .into_contents(),
            )
            .into());
        }
        if let Err(denial) = self
            .enforcer
            .admit(&request.name, request.arguments.as_ref())
        {
            tracing::warn!(rule = %denial.rule, tool = %denial.tool, "policy denied tools/call");
            return Ok(CallToolResult::error(denial.to_json().into_contents()).into());
        }
        let tcc = ToolCallContext::new(self, request, context);
        self.tool_router.call(tcc).await
    }

    /// Modern era only: `server/discover` advertises exactly this
    /// one version and the SDK validates every request's `_meta`
    /// against it.
    fn supported_protocol_versions(&self) -> Cow<'static, [ProtocolVersion]> {
        Cow::Borrowed(&[ProtocolVersion::V_2026_07_28])
    }

    /// tools/list from the INSTANCE router: `Lumen::new` attaches
    /// the Apps `_meta.ui.resourceUri` link to the backing tool's
    /// route in the instance router, while the tool_handler macro's
    /// generated list_tools would rebuild a fresh
    /// `Self::tool_router()` without it — so the listing is served
    /// from `self.tool_router` here, in the macro's result shape.
    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let supports_cache_hints = context
            .protocol_version()
            .is_some_and(|version| version >= ProtocolVersion::V_2026_07_28);
        Ok(ListToolsResult {
            result_type: Some(ResultType::COMPLETE),
            tools: self
                .tool_router
                .list_all()
                .into_iter()
                .filter(|tool| self.profile.admits(&tool.name))
                .collect(),
            meta: None,
            next_cursor: None,
            ttl_ms: supports_cache_hints.then_some(0),
            cache_scope: supports_cache_hints.then_some(CacheScope::Public),
        })
    }

    async fn list_resources(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, ErrorData> {
        Ok(ListResourcesResult {
            resources: vec![app::view_resource()],
            ..Default::default()
        })
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, ErrorData> {
        if request.uri != app::VIEW_URI {
            return Err(ErrorData::invalid_params(
                format!("unknown resource: {}", request.uri),
                None,
            ));
        }
        let payload = self.app_snapshot();
        Ok(
            ReadResourceResult::new(vec![ResourceContents::TextResourceContents {
                uri: app::VIEW_URI.to_string(),
                mime_type: Some(app::APP_MIME_TYPE.to_string()),
                text: app::render_view(&payload),
                meta: Some(app::resource_ui_meta()),
            }])
            .into(),
        )
    }

    fn get_info(&self) -> ServerConfig {
        let mut capabilities = ServerCapabilities::builder()
            .enable_tools()
            .enable_resources()
            .build();
        let mut extensions = ExtensionCapabilities::new();
        extensions.insert(app::UI_EXTENSION_ID.to_string(), app::extension_settings());
        capabilities.extensions = Some(extensions);
        ServerConfig::new(capabilities)
            .with_server_info(
                Implementation::new("lumen", env!("CARGO_PKG_VERSION")).with_title("Lumen"),
            )
            .with_instructions("lumen — Lux in motu. Cross-media conversion engine: deterministic, code-first bridging between 2D art, 3D models and engine formats. Tools: inspect PNGs and validate atlases, list and apply style grade presets, inspect and grade VRM avatars, discover Bevy Remote Protocol endpoints, and drive the character factory (records in, 2D and 3D out). Generation (atelier folded in, D-143): lumen_status, lumen_models, lumen_txt2img, lumen_img2img — image generation under the configured lane profile. Backup: hf_dataset_upload uploads finished generated media to a Hugging Face dataset from a sha256 manifest (the generated-media backup rule), verified by LFS read-back.")
    }
}

/// The active policy: the file named by `LUMEN_POLICY` when set, else the
/// compiled-in `lumen-policy.toml`. A named file that fails to load is an
/// error, never a silent fallback to the default.
fn load_policy() -> Result<(String, Policy), PolicyError> {
    match std::env::var("LUMEN_POLICY") {
        Ok(path) if !path.is_empty() => {
            let policy = Policy::load_file(std::path::Path::new(&path))?;
            Ok((path, policy))
        }
        _ => Ok((
            "built-in lumen-policy.toml".to_string(),
            Policy::from_toml_str(DEFAULT_POLICY_TOML)?,
        )),
    }
}

fn registered_tools() -> Vec<String> {
    Lumen::tool_router()
        .list_all()
        .into_iter()
        .map(|t| t.name.to_string())
        .collect()
}

/// `lumen policy check`: exit 0 iff the policy loads and every tool is labeled.
fn policy_check() -> i32 {
    let (source, policy) = match load_policy() {
        Ok(loaded) => loaded,
        Err(e) => {
            println!("FAIL {e}");
            return 1;
        }
    };
    let registered = registered_tools();
    let names: Vec<&str> = registered.iter().map(String::as_str).collect();
    let report = policy::check(&policy, &names);
    println!("policy: {source}");
    println!("registered tools: {} ({})", names.len(), names.join(", "));
    println!("library tools: {}", policy::LIBRARY_TOOLS.len());
    println!(
        "required tools: {}, labeled tools: {}",
        report.required_tools, report.labeled_tools
    );
    println!(
        "deny rules: {}, allow rules: {}",
        report.deny_rules, report.allow_rules
    );
    for problem in &report.problems {
        println!("FAIL {problem}");
    }
    if report.problems.is_empty() {
        println!("PASS every required tool is labeled");
        0
    } else {
        println!("FAIL {} problem(s)", report.problems.len());
        1
    }
}

/// `lumen policy replay`: exit 0 iff every scenario decides as expected.
fn policy_replay() -> i32 {
    let (source, policy) = match load_policy() {
        Ok(loaded) => loaded,
        Err(e) => {
            println!("FAIL {e}");
            return 1;
        }
    };
    println!("policy: {source}");
    let outcomes = policy::replay(&policy, policy::SCENARIOS);
    let mut failed = 0usize;
    for outcome in &outcomes {
        if outcome.passed {
            println!("PASS {}", outcome.id);
        } else {
            failed += 1;
            println!("FAIL {}: {}", outcome.id, outcome.detail);
        }
    }
    let count = |prefix: &str| outcomes.iter().filter(|o| o.id.starts_with(prefix)).count();
    println!(
        "replay: {} scenarios, {} passed, {failed} failed (ok: {}, adv: {})",
        outcomes.len(),
        outcomes.len() - failed,
        count("ok_"),
        count("adv_")
    );
    i32::from(failed != 0)
}

/// CLI runner for the `run-wave` face group: reads each document
/// file as raw text and runs the shared declaration faces.

/// CLI runner for the `forge` face group: same faces as the
/// forge MCP tools, flags in place of the JSON requests.
fn run_cli_forge(action: ForgeAction) -> i32 {
    let root = match project_root() {
        Ok(root) => root,
        Err(e) => return print_face(Err(err_json(e))),
    };
    let pair = |s: &str| -> Result<(i64, i64), String> {
        let mut it = s.split(',');
        let x = it
            .next()
            .and_then(|v| v.trim().parse::<i64>().ok())
            .ok_or_else(|| format!("bad pair {s:?}"))?;
        let y = it
            .next()
            .and_then(|v| v.trim().parse::<i64>().ok())
            .ok_or_else(|| format!("bad pair {s:?}"))?;
        Ok((x, y))
    };
    match action {
        ForgeAction::Matte { input, output, key } => print_face(forge_matte_face(
            &root,
            forge::MatteRequest { input, output, key },
        )),
        ForgeAction::GridRecover {
            input,
            output,
            palette,
        } => print_face(forge_grid_face(
            &root,
            forge::GridRecoverRequest {
                input,
                output,
                palette: if palette.is_empty() {
                    None
                } else {
                    Some(palette)
                },
            },
        )),
        ForgeAction::HibitFinish {
            input,
            output,
            shade_output,
            colors,
            factor,
        } => print_face(forge_hibit_face(
            &root,
            forge::HibitRequest {
                input,
                output,
                shade_output,
                colors,
                factor,
            },
        )),
        ForgeAction::PaletteConvert {
            input,
            input_format,
            output,
            output_format,
            name,
        } => print_face(forge_palette_convert_face(
            &root,
            forge::PaletteConvertRequest {
                input,
                input_format,
                output,
                output_format,
                name,
            },
        )),
        ForgeAction::PaletteLock {
            master,
            input,
            output_dir,
            bands,
        } => print_face(forge_palette_lock_face(
            &root,
            forge::PaletteLockRequest {
                master,
                inputs: input,
                output_dir,
                bands,
            },
        )),
        ForgeAction::RegisterClip {
            input,
            origin,
            target_anchor,
            output_dir,
        } => {
            let origins: Result<Vec<[i32; 2]>, String> = origin
                .iter()
                .map(|s| pair(s).map(|(x, y)| [x as i32, y as i32]))
                .collect();
            let anchor: Result<Option<[u32; 2]>, String> = match &target_anchor {
                None => Ok(None),
                Some(s) => pair(s).map(|(x, y)| Some([x as u32, y as u32])),
            };
            match (origins, anchor) {
                (Ok(origins), Ok(target_anchor)) => print_face(forge_register_clip_face(
                    &root,
                    forge::RegisterClipRequest {
                        inputs: input,
                        origins,
                        target_anchor,
                        output_dir,
                    },
                )),
                (Err(e), _) | (_, Err(e)) => print_face(Err(err_json(e))),
            }
        }
        ForgeAction::LoopSelect { input, class } => print_face(forge_loop_select_face(
            &root,
            forge::LoopSelectRequest {
                inputs: input,
                class,
            },
        )),
        ForgeAction::SheetQc {
            input,
            cell_width,
            cell_height,
        } => print_face(forge_sheet_qc_face(
            &root,
            forge::SheetQcRequest {
                input,
                cell_width,
                cell_height,
            },
        )),
        ForgeAction::EditLocality {
            base,
            variant,
            mask,
        } => print_face(forge_edit_locality_face(
            &root,
            forge::EditLocalityRequest {
                base,
                variant,
                mask,
            },
        )),
        ForgeAction::Spriteframes {
            doc,
            output,
            texture,
        } => print_face(forge_spriteframes_face(
            &root,
            lumen::export::ExportGodotSpriteFramesRequest {
                doc,
                output,
                texture,
            },
        )),
    }
}

fn run_cli_run_wave(action: RunWaveAction) -> i32 {
    let read = |path: &PathBuf| -> Result<String, i32> {
        std::fs::read_to_string(path)
            .map_err(|e| usage_error(&format!("read {}: {e}", path.display())))
    };
    match action {
        RunWaveAction::DeclareConfig { document } => match read(&document) {
            Ok(text) => print_face(run_wave_declare_config_face(&RunWaveDeclareConfigReq {
                document: text,
            })),
            Err(code) => code,
        },
        RunWaveAction::DeclareWaveTable { document } => match read(&document) {
            Ok(text) => print_face(run_wave_declare_wave_table_face(
                &RunWaveDeclareWaveTableReq { document: text },
            )),
            Err(code) => code,
        },
        RunWaveAction::DeclareCardOffer { document } => match read(&document) {
            Ok(text) => print_face(run_wave_declare_card_offer_face(
                &RunWaveDeclareCardOfferReq { document: text },
            )),
            Err(code) => code,
        },
    }
}

/// CLI runner for the `shot-timing` face group: `check` reads its
/// request file as JSON (the same object the MCP tool receives as
/// arguments) and `preset` builds its request from the name flag;
/// both run the shared timing faces.
fn run_cli_shot_timing(action: ShotTimingAction) -> i32 {
    match action {
        ShotTimingAction::Check { request } => match std::fs::read_to_string(&request) {
            Ok(text) => match serde_json::from_str::<ShotTimingCheckReq>(&text) {
                Ok(req) => print_face(shot_timing_check_face(&req)),
                Err(e) => usage_error(&format!("parse {}: {e}", request.display())),
            },
            Err(e) => usage_error(&format!("read {}: {e}", request.display())),
        },
        ShotTimingAction::Preset { name } => {
            print_face(shot_timing_preset_face(&ShotTimingPresetReq { name }))
        }
    }
}

/// CLI runner for the `shot-execute` face group: reads its
/// request file as JSON (the same object the MCP tool receives
/// as arguments) and runs the shared compile face.
fn run_cli_shot_execute(action: ShotExecuteAction) -> i32 {
    match action {
        ShotExecuteAction::Run { request } => match std::fs::read_to_string(&request) {
            Ok(text) => match serde_json::from_str::<ShotExecuteReq>(&text) {
                Ok(req) => print_face(shot_execute_face(&req)),
                Err(e) => usage_error(&format!("parse {}: {e}", request.display())),
            },
            Err(e) => usage_error(&format!("read {}: {e}", request.display())),
        },
    }
}

/// CLI runner for the `canon` face group: builds the same
/// request structs the MCP tools receive and runs the shared
/// canon faces against the project root.
fn run_cli_canon(action: CanonAction) -> i32 {
    let root = match project_root() {
        Ok(root) => root,
        Err(e) => return print_face(Err(err_json(e))),
    };
    match action {
        CanonAction::Resolve {
            handle,
            record_sha256,
            caller_lane,
        } => print_face(canon_resolve_face(
            &root,
            CanonResolveRequest {
                handle,
                record_sha256,
                caller_lane,
            },
        )),
        CanonAction::Gate {
            handle,
            record_sha256,
            caller_lane,
            anchor_sha256,
            measurements,
        } => {
            let measurements = match parse_json_arg(&measurements) {
                Ok(value) => value,
                Err(e) => return usage_error(&e),
            };
            print_face(canon_gate_face(
                &root,
                CanonGateRequest {
                    handle,
                    record_sha256,
                    caller_lane,
                    anchor_sha256,
                    measurements,
                },
            ))
        }
        CanonAction::Generate {
            handle,
            record_sha256,
            caller_lane,
            anchor_role,
            backend,
            seed,
            denoise,
            steps,
            cfg,
            prompt_hash,
            inputs,
            outputs,
        } => {
            let inputs = match parse_json_arg(&inputs).and_then(|v| {
                serde_json::from_value(v).map_err(|e| format!("bad inputs argument: {e}"))
            }) {
                Ok(inputs) => inputs,
                Err(e) => return usage_error(&e),
            };
            let outputs = match outputs {
                Some(raw) => match parse_json_arg(&raw).and_then(|v| {
                    serde_json::from_value(v).map_err(|e| format!("bad outputs argument: {e}"))
                }) {
                    Ok(outputs) => Some(outputs),
                    Err(e) => return usage_error(&e),
                },
                None => None,
            };
            print_face(canon_generate_face(
                &root,
                CanonGenerateRequest {
                    handle,
                    record_sha256,
                    caller_lane,
                    anchor_role,
                    backend,
                    params: CanonParamsRequest {
                        seed,
                        denoise,
                        steps,
                        cfg,
                        prompt_hash,
                    },
                    inputs,
                    outputs,
                },
            ))
        }
        CanonAction::Convert {
            handle,
            record_sha256,
            caller_lane,
            anchor_sha256,
            input_path,
            output_path,
            measurements,
        } => {
            let measurements = match parse_json_arg(&measurements) {
                Ok(value) => value,
                Err(e) => return usage_error(&e),
            };
            print_face(canon_convert_face(
                &root,
                CanonConvertRequest {
                    handle,
                    record_sha256,
                    caller_lane,
                    anchor_sha256,
                    input_path,
                    output_path,
                    measurements,
                },
            ))
        }
    }
}

/// CLI runner for the `cel` face group: builds the same
/// request structs the MCP tools receive and runs the shared
/// cel faces against the project root.
async fn run_cli_cel(action: CelAction) -> i32 {
    let root = match project_root() {
        Ok(root) => root,
        Err(e) => return print_face(Err(err_json(e))),
    };
    match action {
        CelAction::Render { scene, spec, out } => {
            match cel_render(&root, CelRenderReq { scene, spec, out }).await {
                Ok(result) => print_face(Ok(ok_json(&result))),
                Err(e) => print_face(Err(err_json(e))),
            }
        }
        CelAction::Census { png, spec, scene } => {
            match cel_census(&root, CelCensusReq { png, spec, scene }).await {
                Ok(report) => print_face(Ok(ok_json(&report))),
                Err(e) => print_face(Err(err_json(e))),
            }
        }
    }
}

/// CLI runner for the `ingest` face group: reads the four byte
/// contracts from files and runs the shared ingest face.
fn run_cli_ingest(action: IngestAction) -> i32 {
    match action {
        IngestAction::Clip {
            profile,
            mapping,
            rig,
            motion,
            clip_name,
            rate_num,
            rate_den,
        } => {
            let read = |path: &PathBuf| std::fs::read_to_string(path);
            let req = IngestClipReq {
                profile: match read(&profile) {
                    Ok(text) => text,
                    Err(e) => {
                        return usage_error(&format!("read {}: {e}", profile.display()));
                    }
                },
                mapping: match read(&mapping) {
                    Ok(text) => text,
                    Err(e) => {
                        return usage_error(&format!("read {}: {e}", mapping.display()));
                    }
                },
                rig: match read(&rig) {
                    Ok(text) => text,
                    Err(e) => {
                        return usage_error(&format!("read {}: {e}", rig.display()));
                    }
                },
                motion: match read(&motion) {
                    Ok(text) => text,
                    Err(e) => {
                        return usage_error(&format!("read {}: {e}", motion.display()));
                    }
                },
                clip_name,
                rate_num,
                rate_den,
            };
            print_face(ingest_clip_face(&req))
        }
    }
}

/// CLI runner for the `engine` face group: replay only — the
/// stateless exception to the engine single-face ruling.
/// CLI runner for the `web` face group (G-T10). The face
/// renders its own exit codes: 0 with the bundle manifest on
/// stdout, 2 with a named LM-WEB-* refusal on stderr.
fn run_cli_web(action: WebAction) -> i32 {
    match action {
        WebAction::Build {
            glb,
            game,
            kit,
            out,
            title,
            force,
        } => match cli::run_web_build(
            &glb,
            &game,
            &kit.unwrap_or_else(cli::default_web_kit_dir),
            &out,
            title.as_deref(),
            force,
        ) {
            Ok(manifest) => {
                println!("{manifest}");
                0
            }
            Err(e) => {
                eprintln!("lumen web build: {e}");
                2
            }
        },
    }
}

fn run_cli_engine(action: EngineAction) -> i32 {
    let root = match project_root() {
        Ok(root) => root,
        Err(e) => return print_face(Err(err_json(e))),
    };
    match action {
        EngineAction::Replay { path } => print_face(engine_replay_face(&root, &path)),
    }
}

/// CLI runner for the `sprite` face group.
fn run_cli_sprite(action: SpriteAction) -> i32 {
    let root = match project_root() {
        Ok(root) => root,
        Err(e) => return print_face(Err(err_json(e))),
    };
    match action {
        SpriteAction::Info { path } => print_face(sprite_info_face(&root, &path)),
    }
}

/// CLI runner for the `sprite-motion` face group.
fn run_cli_sprite_motion(action: SpriteMotionAction) -> i32 {
    let root = match project_root() {
        Ok(root) => root,
        Err(e) => return print_face(Err(err_json(e))),
    };
    match action {
        SpriteMotionAction::Run {
            character_id,
            preset,
            clips_path,
            frame,
            progress,
            rig_hash,
            art_hash,
            provenance,
        } => {
            let req = lumen::sprite_motion::SpriteMotionRunRequest {
                character_id,
                preset,
                clips_path,
                frame,
                progress,
                rig_hash,
                art_hashes: art_hash,
                provenance,
            };
            print_face(sprite_motion_run_face(&root, req))
        }
    }
}

/// CLI runner for the `atlas` face group.
fn run_cli_atlas(action: AtlasAction) -> i32 {
    let root = match project_root() {
        Ok(root) => root,
        Err(e) => return print_face(Err(err_json(e))),
    };
    match action {
        AtlasAction::Validate { path } => print_face(validate_atlas_face(&root, &path)),
    }
}

/// CLI runner for the `hf` face group: builds the same request
/// struct the MCP tool receives and runs the shared upload face
/// with the production (pass-held) token context.
async fn run_cli_hf(action: HfAction) -> i32 {
    let root = match project_root() {
        Ok(root) => root,
        Err(e) => return print_face(Err(err_json(e))),
    };
    match action {
        HfAction::Upload {
            dataset,
            manifest_path,
            manifest,
            pass_entry,
            dry_run,
            commit_summary,
            pending_flag_path,
        } => {
            let manifest = match manifest {
                Some(raw) => match parse_json_arg(&raw).and_then(|v| {
                    serde_json::from_value(v).map_err(|e| format!("bad manifest argument: {e}"))
                }) {
                    Ok(manifest) => Some(manifest),
                    Err(e) => return usage_error(&e),
                },
                None => None,
            };
            let req = HfDatasetUploadRequest {
                dataset,
                manifest_path,
                manifest,
                pass_entry: pass_entry.clone(),
                dry_run,
                commit_summary,
                pending_flag_path,
            };
            let ctx = HfUploadContext::production(&pass_entry);
            print_face(hf_dataset_upload_face(&root, &req, &ctx).await)
        }
    }
}

/// CLI runner for the `gen` face group: builds the generation
/// state through the same setup as server startup, then runs the
/// shared generation faces.
async fn run_cli_gen(action: GenAction) -> i32 {
    match action {
        GenAction::Status => {
            let state = match generation_state_from_setup_lazy() {
                Ok(state) => state,
                Err(e) => {
                    eprintln!("lumen: error: {e}");
                    return 1;
                }
            };
            print_face(gen_status_face(&state).await)
        }
        GenAction::Models { lane } => {
            let state = match generation_state_from_setup_lazy() {
                Ok(state) => state,
                Err(e) => {
                    eprintln!("lumen: error: {e}");
                    return 1;
                }
            };
            print_face(gen_models_face(&state, &ModelsRequest { lane }))
        }
        GenAction::Txt2Img {
            model,
            prompt,
            negative_prompt,
            width,
            height,
            seed,
            steps,
            cfg,
            sampler_name,
            scheduler,
        } => {
            let request = Txt2ImgRequest {
                model,
                prompt,
                negative_prompt,
                width,
                height,
                seed,
                steps,
                cfg,
                sampler_name,
                scheduler,
                // The CLI face declares no content class: its
                // jobs run under the service's own custody
                // (lane-eligibility/1 gates declared lanes).
                lane: None,
            };
            let state = match generation_state_for_validated(&|config| {
                generation::validate_txt2img(config, &request)
            }) {
                Ok(state) => state,
                Err(rendered) => {
                    // A startup error goes to stderr; a validation
                    // refusal is a face result on stdout. Both exit 1.
                    if rendered.starts_with("lumen: error:") {
                        eprintln!("{rendered}");
                    } else {
                        println!("{rendered}");
                    }
                    return 1;
                }
            };
            print_face(gen_txt2img_face(&state, request).await)
        }
        GenAction::Img2Img {
            model,
            prompt,
            negative_prompt,
            source_path,
            denoise,
            width,
            height,
            seed,
            steps,
            cfg,
            sampler_name,
            scheduler,
        } => {
            let request = Img2ImgRequest {
                model,
                prompt,
                negative_prompt,
                source_path,
                denoise,
                width,
                height,
                seed,
                steps,
                cfg,
                sampler_name,
                scheduler,
                lane: None,
            };
            let state = match generation_state_for_validated(&|config| {
                generation::validate_img2img(config, &request)
            }) {
                Ok(state) => state,
                Err(rendered) => {
                    if rendered.starts_with("lumen: error:") {
                        eprintln!("{rendered}");
                    } else {
                        println!("{rendered}");
                    }
                    return 1;
                }
            };
            print_face(gen_img2img_face(&state, request).await)
        }
    }
}

/// Run a CLI subcommand; returns the process exit code.
async fn run_cli(command: Command) -> i32 {
    if let Command::Policy { action } = command {
        let code = match action {
            PolicyAction::Check => policy_check(),
            PolicyAction::Replay => policy_replay(),
        };
        std::process::exit(code);
    }
    // The parity faces (rewrite #5) render their own results and
    // exit codes; the pipeline commands below share one
    // Result<(), LumenError> tail.
    if matches!(
        command,
        Command::Canon { .. }
            | Command::Cel { .. }
            | Command::Ingest { .. }
            | Command::Gen { .. }
            | Command::RunWave { .. }
            | Command::ShotTiming { .. }
            | Command::ShotExecute { .. }
            | Command::Forge { .. }
            | Command::Discover { .. }
            | Command::Engine { .. }
            | Command::Sprite { .. }
            | Command::SpriteMotion { .. }
            | Command::Atlas { .. }
            | Command::Hf { .. }
            | Command::Web { .. }
    ) {
        return match command {
            Command::Canon { action } => run_cli_canon(action),
            Command::Cel { action } => run_cli_cel(action).await,
            Command::Ingest { action } => run_cli_ingest(action),
            Command::Gen { action } => run_cli_gen(action).await,
            Command::RunWave { action } => run_cli_run_wave(action),
            Command::ShotTiming { action } => run_cli_shot_timing(action),
            Command::ShotExecute { action } => run_cli_shot_execute(action),
            Command::Forge { action } => run_cli_forge(action),
            Command::Discover { endpoint } => print_face(discover_face(endpoint.as_deref()).await),
            Command::Engine { action } => run_cli_engine(action),
            Command::Sprite { action } => run_cli_sprite(action),
            Command::SpriteMotion { action } => run_cli_sprite_motion(action),
            Command::Atlas { action } => run_cli_atlas(action),
            Command::Hf { action } => run_cli_hf(action).await,
            Command::Web { action } => run_cli_web(action),
            _ => unreachable!("guarded by matches! above"),
        };
    }
    let result: Result<(), lumen::LumenError> = match command {
        Command::Policy { .. } => unreachable!("handled above"),
        Command::Canon { .. }
        | Command::Cel { .. }
        | Command::Ingest { .. }
        | Command::Gen { .. }
        | Command::RunWave { .. }
        | Command::ShotTiming { .. }
        | Command::ShotExecute { .. }
        | Command::Forge { .. }
        | Command::Discover { .. }
        | Command::Engine { .. }
        | Command::Sprite { .. }
        | Command::SpriteMotion { .. }
        | Command::Atlas { .. }
        | Command::Web { .. }
        | Command::Hf { .. } => unreachable!("handled above"),
        Command::Split {
            input,
            frames,
            out_dir,
            width,
            height,
        } => cli::run_split(&input, frames, &out_dir, width, height).map(|written| {
            println!("split: {} frames -> {}", written.len(), out_dir.display());
        }),
        Command::Pack { dir, out, bin_size } => cli::run_pack(&dir, &out, bin_size).map(|report| {
            println!(
                "pack: {} frames -> {} (+ {}) [{}px bin]",
                report.frames.len(),
                report.sheet.display(),
                report.sidecar.display(),
                report.bin_size
            );
        }),
        Command::Clean {
            dir,
            out_dir,
            connected_components,
            magenta,
        } => cli::run_clean(&dir, &out_dir, connected_components, magenta).map(|written| {
            println!("clean: {} files -> {}", written.len(), out_dir.display());
        }),
        Command::Watch { dir } => cli::run_watch(&dir),
        Command::Upscale { dir, out, model } => lumen::upscale::run_upscale(&dir, &out, &model)
            .map(|written| {
                println!("upscale: {} files -> {}", written.len(), out.display());
            }),
        Command::SplitTags {
            input,
            out,
            format,
            prefix,
            force,
        } => cli::run_split_tags(&input, &out, &format, &prefix, force).map(|reports| {
            for r in &reports {
                println!(
                    "split-tags: {} -> {} ({} frames, {:?})",
                    r.name,
                    r.output.display(),
                    r.frames.len(),
                    r.direction
                );
            }
        }),
    };
    match result {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("lumen: error: {e}");
            1
        }
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    if let Some(command) = cli.command {
        std::process::exit(run_cli(command).await);
    }
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_writer(std::io::stderr)
        .init();
    // Fail closed at startup: refuse to serve under a policy that does not
    // load or leaves a tool unlabeled.
    let (source, policy) = load_policy()?;
    let registered = registered_tools();
    let names: Vec<&str> = registered.iter().map(String::as_str).collect();
    let report = policy::check(&policy, &names);
    if !report.problems.is_empty() {
        return Err(format!(
            "policy {source} failed check: {}",
            report.problems.join("; ")
        )
        .into());
    }
    // The generation lane fails closed the same way: a named or
    // present atelier config that does not validate refuses startup.
    // Only an absent default config leaves the lane unconfigured.
    let generation = generation_state_from_setup()?;
    match &generation {
        GenerationState::Ready(lane) => {
            tracing::info!(profile = lane.profile(), "generation lane configured");
        }
        GenerationState::Unconfigured { expected_path } => {
            tracing::warn!(
                path = %expected_path.display(),
                "no atelier config; generation tools will refuse with config_missing"
            );
        }
    }
    let handler = Lumen::new(Arc::new(Enforcer::new(policy)), generation, cli.profile);
    serve_modern(handler).await
}

/// Duplex buffer between the era guard and the SDK service. The
/// SDK consumes incrementally, so this only needs to cover
/// request/response bursts, not whole payloads.
const DUPLEX_BUFFER_BYTES: usize = 1024 * 1024;

/// Serve until stdin EOF: the era guard owns stdio, the SDK
/// service sits behind an in-process duplex, and a pump copies
/// its responses back to stdout through the same lock the guard
/// writes with. The `RunningService` is kept alive on
/// `waiting()` for the whole session — dropping it would close
/// the server after the first request.
async fn serve_modern(handler: Lumen) -> Result<(), Box<dyn std::error::Error>> {
    let (client_side, server_side) = tokio::io::duplex(DUPLEX_BUFFER_BYTES);
    let (server_read, server_write) = tokio::io::split(server_side);
    let (client_read, client_write) = tokio::io::split(client_side);
    let stdout: guard::SharedStdout = Arc::new(tokio::sync::Mutex::new(tokio::io::stdout()));

    let ordering = guard::Ordering::new();
    let serve = tokio::spawn(async move {
        let transport = AsyncRwTransport::new_server(server_read, server_write);
        match handler.serve(transport).await {
            Ok(running) => running
                .waiting()
                .await
                .map(|_| ())
                .map_err(|e| std::io::Error::other(e.to_string())),
            // The client closed the connection before selecting a
            // lifecycle (a probe, a spawn check, a client that only
            // ever wanted the refusal): bare EOF is a clean end of
            // session, as it was when the SDK owned stdio directly.
            Err(rmcp::service::ServerInitializeError::ConnectionClosed(_)) => Ok(()),
            Err(e) => Err(std::io::Error::other(e.to_string())),
        }
    });
    let mut pump = tokio::spawn(guard::pump(
        client_read,
        Arc::clone(&stdout),
        Arc::clone(&ordering),
    ));

    // When stdin reaches EOF the guard shuts the duplex write side
    // down, which ends the SDK service; the pump ends when the
    // service's transport drops. The pump wait is bounded as a
    // backstop: a response still in flight when the service ends
    // gets its chance to drain, but a wedged pump cannot hang exit.
    let guard_result = guard::run(tokio::io::stdin(), client_write, stdout, ordering).await;
    let serve_result = match serve.await {
        Ok(result) => result,
        Err(e) => Err(std::io::Error::other(e.to_string())),
    };
    if tokio::time::timeout(std::time::Duration::from_secs(2), &mut pump)
        .await
        .is_err()
    {
        pump.abort();
    }
    guard_result.and(serve_result)?;
    Ok(())
}
