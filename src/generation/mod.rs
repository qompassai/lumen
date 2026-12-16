//! generation — the estate's image-generation lane, folded from the
//! standalone **atelier** server into lumen (Owner ruling D-143; the
//! convergence the atelier program planned from 2026-10-20: "the
//! profile system survives intact inside lumen's generation module").
//!
//! Scope of the fold (D-144/D-145): atelier is **images only**. The
//! four S1 tools — `lumen_status`, `lumen_models`,
//! `lumen_txt2img`, `lumen_img2img` — are ported with their
//! schemas and behavior against atelier's measured baseline
//! (they carried atelier's `atelier_*` names until the rename to
//! `lumen_*` on 2026-11-29, Owner ruling of 2026-11-29)
//! (primo `~/atelier` @ `11f027a`, branch `pax/atelier-s1`). Atelier
//! never shipped video or music tools: `vera`/`aria` exist only as
//! unimplemented roster names inside `lumen_models` output, and
//! they are carried as data, unchanged. Audio belongs to torori
//! (finishing/delivery) and the composition lane (music authoring);
//! nothing of it is ported here.
//!
//! The lane keeps atelier's contracts verbatim: fail-closed TOML
//! configuration (`$ATELIER_CONFIG`, else
//! `~/.config/atelier/atelier.toml`), the two config-selected lane
//! profiles (`qompass` / `ntranch`) with disjoint roots and
//! profile-stamped logs and manifests, model admission by pinned
//! SHA-256, versioned workflow templates, the owned-engine lifecycle
//! on the pinned GPU, and the stable error-code set in
//! [`error`]. Tool calls cannot switch the profile.
//!
//! Startup posture (the one deliberate fold delta): standalone
//! atelier served nothing else, so a missing config was a startup
//! failure. The folded server also carries lumen's own surface, so
//! an *absent default* config leaves the lane registered but
//! unconfigured — its tools answer with atelier's typed
//! `config_missing` refusal — while a config that is *named*
//! (`$ATELIER_CONFIG` set) or *present* but invalid refuses startup,
//! exactly as both parents fail closed on a named, broken config
//! (mirroring `LUMEN_POLICY` handling in the binary).

pub mod admission;
pub mod backend;
pub mod config;
pub mod error;
pub mod lane;
pub mod lifecycle;
pub mod log;
pub mod paths;
pub mod provenance;
pub mod service;
pub mod template;

#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::sync::Arc;

use admission::admit_all;
use backend::ComfyBackend;
use config::Config;
use error::{AtelierError, ErrorCode};
use lifecycle::{CommandLauncher, NvidiaSmi};
use service::Atelier;

/// Fixed path of the GPU probe (no PATH lookup) — atelier's rule, kept.
pub const NVIDIA_SMI: &str = "/usr/bin/nvidia-smi";

/// The concrete generation core the folded server runs.
pub type Core = Atelier<ComfyBackend, CommandLauncher, NvidiaSmi>;

/// The configured generation lane, held by the MCP handler.
pub struct GenerationLane {
    core: Arc<Core>,
}

impl GenerationLane {
    /// The generation core (tool semantics live in [`service`]).
    pub fn core(&self) -> &Core {
        &self.core
    }

    /// The active lane profile name (`qompass` or `ntranch`).
    pub fn profile(&self) -> &'static str {
        self.core.config.profile.as_str()
    }

    /// Atelier's refusal wire shape for a failed generation call: the
    /// error object plus the active profile stamp.
    pub fn refusal(&self, error: &AtelierError) -> String {
        let mut value = error.to_json();
        value["profile"] = serde_json::json!(self.profile());
        to_json(&value)
    }
}

impl std::fmt::Debug for GenerationLane {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GenerationLane")
            .field("profile", &self.profile())
            .finish_non_exhaustive()
    }
}

/// Startup outcome for the generation lane.
pub enum GenerationSetup {
    /// A valid config was loaded; the lane is live.
    Ready(GenerationLane),
    /// No config exists at the resolved path; tools stay registered
    /// and refuse per call with `config_missing`.
    Unconfigured { expected_path: PathBuf },
}

/// Resolve and (when present) load the atelier configuration,
/// following the startup posture in the module docs. A present but
/// invalid config is an error, never a silent fallback. Loading the
/// config hashes nothing: checkpoint admission is separate work.
pub fn load_config() -> Result<ConfigSetup, AtelierError> {
    let env_path = std::env::var(config::CONFIG_ENV)
        .ok()
        .filter(|value| !value.is_empty())
        .or_else(|| std::env::var(config::LEGACY_CONFIG_ENV).ok());
    let named = env_path.as_deref().is_some_and(|value| !value.is_empty());
    let home = std::env::var("HOME").ok();
    let xdg_config_home = std::env::var(config::XDG_CONFIG_HOME_ENV).ok();
    let path = config::resolve_path(
        env_path.as_deref(),
        home.as_deref(),
        xdg_config_home.as_deref(),
    )?;
    if !named && !path.exists() {
        return Ok(ConfigSetup::Unconfigured {
            expected_path: path,
        });
    }
    Ok(ConfigSetup::Configured(Config::load(&path)?))
}

/// The config-only half of setup: a loaded config, or the
/// unconfigured posture. (Named to sit beside [`GenerationSetup`].)
pub enum ConfigSetup {
    /// A valid config was loaded; no admission has been computed.
    Configured(Config),
    /// No config exists at the resolved path.
    Unconfigured { expected_path: PathBuf },
}

fn lane_from_config(config: Config, lazy: bool) -> Result<GenerationLane, AtelierError> {
    let backend = ComfyBackend::new(config.engine.base_url())?;
    let gpu = NvidiaSmi {
        program: PathBuf::from(NVIDIA_SMI),
    };
    let core = if lazy {
        Atelier::new_lazy(config, backend, CommandLauncher, gpu)
    } else {
        let admissions = admit_all(&config);
        Atelier::new(config, admissions, backend, CommandLauncher, gpu)
    };
    Ok(GenerationLane {
        core: Arc::new(core),
    })
}

/// Eager setup: every registered model's admission is computed at
/// startup. This is the long-lived MCP server's posture — the hashing
/// cost is paid once and `status`/`models` then report computed
/// admissions for the life of the process.
pub fn setup() -> Result<GenerationSetup, AtelierError> {
    match load_config()? {
        ConfigSetup::Configured(config) => {
            Ok(GenerationSetup::Ready(lane_from_config(config, false)?))
        }
        ConfigSetup::Unconfigured { expected_path } => {
            Ok(GenerationSetup::Unconfigured { expected_path })
        }
    }
}

/// Lazy setup (F18): construction hashes no checkpoint. Read-only
/// faces report registrations without claiming admission, and a
/// generation job computes the admission of exactly the model it
/// selects — in full, before any generation executes. Used by the
/// one-shot CLI faces, where eager admission made every call pay a
/// full SHA-256 of every registered checkpoint (~13 GB, 2m28s for
/// `gen models` at the V1 validation) and made fast argument
/// refusals impossible.
/// Build a lazy lane from an already-loaded config (see
/// [`setup_lazy`]). Lets a caller load the config once, validate a
/// request against it, and only then construct the lane.
pub fn lane_lazy_from_config(config: Config) -> Result<GenerationLane, AtelierError> {
    lane_from_config(config, true)
}

/// Validate a `txt2img` request against a loaded config — the full
/// service validation (model selection, prompt, dimensions, steps,
/// cfg, sampler, scheduler) — without constructing a lane or hashing
/// any checkpoint. The CLI face runs this before lane construction
/// so invalid arguments refuse promptly (F18).
pub fn validate_txt2img(
    config: &Config,
    request: &service::Txt2ImgRequest,
) -> Result<(), AtelierError> {
    let template = template::Template::embedded(&template::IRIS_TXT2IMG);
    service::txt2img_params(config, &template, request).map(|_| ())
}

/// [`validate_txt2img`] for `img2img` requests. Also admits the
/// source image (a cheap filesystem check, no hashing): a missing or
/// out-of-roots source refuses promptly instead of after the selected
/// model's admission. The service re-admits the source after model
/// admission on the generation path, exactly as before — this
/// pre-check only moves the refusal earlier on the CLI face.
pub fn validate_img2img(
    config: &Config,
    request: &service::Img2ImgRequest,
) -> Result<(), AtelierError> {
    let template = template::Template::embedded(&template::IRIS_IMG2IMG);
    service::img2img_params(config, &template, request)?;
    paths::admit_source(
        &request.source_path,
        &config.active_roots().source_roots,
        config.limits.source_bytes_max,
    )
    .map(|_| ())
}

/// Render a refusal for a pre-lane validation error in the lane's
/// wire shape: the error object plus the config's profile stamp
/// (the same stamp [`GenerationLane::refusal`] adds).
pub fn config_refusal(config: &Config, error: &AtelierError) -> String {
    let mut value = error.to_json();
    value["profile"] = serde_json::json!(config.profile.as_str());
    to_json(&value)
}

pub fn setup_lazy() -> Result<GenerationSetup, AtelierError> {
    match load_config()? {
        ConfigSetup::Configured(config) => {
            Ok(GenerationSetup::Ready(lane_from_config(config, true)?))
        }
        ConfigSetup::Unconfigured { expected_path } => {
            Ok(GenerationSetup::Unconfigured { expected_path })
        }
    }
}

/// Serialize a tool result exactly as standalone atelier did
/// (pretty JSON; a serialization failure becomes an
/// `output_write_failed` error object rather than a panic).
pub fn to_json<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_string_pretty(value).unwrap_or_else(|cause| {
        serde_json::json!({"error": {"code": "output_write_failed",
            "message": format!("serialization failed: {cause}")}})
        .to_string()
    })
}

/// The per-call refusal served by every generation tool while the
/// lane is unconfigured: atelier's error shape with `config_missing`.
pub fn unconfigured_refusal(expected_path: &std::path::Path) -> String {
    let error = AtelierError::new(
        ErrorCode::ConfigMissing,
        format!(
            "generation lane is not configured: no config at {} \
             (set $ATELIER_CONFIG or write the default config; there is no built-in default)",
            expected_path.display()
        ),
    );
    serde_json::to_string_pretty(&error.to_json()).unwrap_or_else(|cause| {
        serde_json::json!({"error": {"code": "output_write_failed",
            "message": format!("serialization failed: {cause}")}})
        .to_string()
    })
}
