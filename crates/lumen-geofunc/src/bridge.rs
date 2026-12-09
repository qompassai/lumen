//! The executor bridge (DESIGN section 6): one programme per subprocess
//! invocation, through a job directory the host owns. Execution is the
//! publisher's own pinned path — Blender 5.0.1 + geofunc 1.0.1, driven by
//! `bridge/gf_bridge_driver.py` under the executor venv's Python — so the
//! determinism gates measure the bridge against the artefact of record
//! through the same code the publisher ships.
//!
//! Failure classes are never merged: `INFRA` (launcher, executor, or
//! environment), `PROGRAMME` (the text failed inside the runtime),
//! `REFUSAL` (a named runtime refusal), `OVER-CAP` (a host cap fired).
//! Caller-facing errors are slimmed (section 6.7): the raw tails live in
//! the job record only.

use std::fmt;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The execution caps of record (DESIGN section 6.3): 60 s / 8 GB for the
/// producing process, kept from the upstream checklist.
pub const DEFAULT_TIMEOUT_S: u64 = 60;
pub const DEFAULT_MEM_GB: u64 = 8;
/// The output face cap, read from the GLB's accessor counts before any
/// downstream parse (the G4 cure).
pub const MAX_OUTPUT_FACES: u64 = 1_000_000;
/// The output file-size cap (the G4 cure's second half).
pub const MAX_OUTPUT_BYTES: u64 = 512 * 1024 * 1024;
/// The prepare path's upload cap and extension allowlist (section 6.3).
pub const MAX_UPLOAD_BYTES: u64 = 50 * 1024 * 1024;
pub const UPLOAD_EXTENSIONS: [&str; 6] = ["glb", "gltf", "obj", "stl", "ply", "fbx"];
/// The prepare envelope's timeout (section 6.3).
pub const PREPARE_TIMEOUT_S: u64 = 300;
/// The prepare envelope's memory cap, enforced with prlimit (the part of
/// G3 upstream left open).
pub const PREPARE_MEM_GB: u64 = 4;

/// Where the bridge finds its executor seat. Paths are explicit: the
/// bridge never guesses a Blender or a Python.
#[derive(Debug, Clone)]
pub struct BridgeConfig {
    /// The pinned Blender 5.0.1 binary.
    pub blender: PathBuf,
    /// The executor venv's Python (carries geofunc 1.0.1).
    pub python: PathBuf,
    /// `gf_bridge_driver.py` (deployed from the crate's `bridge/`).
    pub driver: PathBuf,
    /// `gf_bridge_prepare.py` (deployed from the crate's `bridge/`).
    pub prepare_script: PathBuf,
    /// Job directories live under `<work_root>/jobs/`.
    pub work_root: PathBuf,
    pub timeout_s: u64,
    pub mem_gb: u64,
    /// The external-route posture: the GPL extra-objects add-on is enabled
    /// (Owner-gated; absent by default, DESIGN section 11).
    pub extra_objects: bool,
}

impl BridgeConfig {
    pub fn new(blender: PathBuf, python: PathBuf, driver: PathBuf, prepare_script: PathBuf,
               work_root: PathBuf) -> BridgeConfig {
        BridgeConfig {
            blender,
            python,
            driver,
            prepare_script,
            work_root,
            timeout_s: DEFAULT_TIMEOUT_S,
            mem_gb: DEFAULT_MEM_GB,
            extra_objects: false,
        }
    }
}

/// The namespace posture of a run (DESIGN section 6.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Namespace {
    Strict,
    Permissive,
}

impl Namespace {
    pub fn as_str(&self) -> &'static str {
        match self {
            Namespace::Strict => "strict",
            Namespace::Permissive => "permissive",
        }
    }
}

/// A run's failure class (DESIGN section 6.1). `Ok` carries the record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunClass {
    Ok,
    Infra(String),
    Programme(String),
    Refusal(String),
    OverCap(String),
}

impl RunClass {
    pub fn name(&self) -> &'static str {
        match self {
            RunClass::Ok => "OK",
            RunClass::Infra(_) => "INFRA",
            RunClass::Programme(_) => "PROGRAMME",
            RunClass::Refusal(_) => "REFUSAL",
            RunClass::OverCap(_) => "OVER-CAP",
        }
    }

    pub fn detail(&self) -> Option<&str> {
        match self {
            RunClass::Ok => None,
            RunClass::Infra(d) | RunClass::Programme(d) | RunClass::Refusal(d)
            | RunClass::OverCap(d) => Some(d),
        }
    }
}

impl fmt::Display for RunClass {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.detail() {
            None => write!(f, "OK"),
            Some(d) => write!(f, "{}({d})", self.name()),
        }
    }
}

/// The outcome of one bridge run.
#[derive(Debug)]
pub struct RunOutcome {
    pub class: RunClass,
    /// The slimmed run record (upstream's key set plus host stamps).
    pub record: serde_json::Value,
    /// The produced GLB, when the run succeeded and passed the caps. An
    /// over-cap artefact is quarantined by move and this is None; the
    /// quarantine path is in the record.
    pub glb: Option<PathBuf>,
    pub job_dir: PathBuf,
}

/// The doctor's report (DESIGN section 6.2): the pinned environment,
/// verified before any execution session.
#[derive(Debug, Clone, Serialize)]
pub struct DoctorReport {
    pub blender_version: String,
    pub blender_sha256: String,
    pub geofunc_version: String,
    /// The extra-objects version when the posture carries it, else null.
    pub extra_objects: Option<String>,
    pub landlock_abi: i64,
    pub sandbox_selftest_ok: bool,
}

#[derive(Debug, Deserialize)]
struct DoctorRaw {
    blender_version: String,
    geofunc_version: String,
    extra_objects: Option<String>,
    landlock_abi: i64,
    sandbox_selftest_ok: bool,
    #[serde(default)]
    sandbox_detail: String,
}

/// Run the doctor: verify the pinned environment, hard-failing on any
/// drift (section 6.2). There is no degraded mode — in particular, a
/// failed sandbox self-test refuses every programme (the G1 cure).
pub fn doctor(cfg: &BridgeConfig) -> Result<DoctorReport, RunClass> {
    let out = Command::new(&cfg.python)
        .arg(&cfg.driver)
        .arg("--doctor")
        .arg(&cfg.blender)
        .env_clear()
        .env("PATH", "/usr/local/bin:/usr/bin:/bin")
        .env("HOME", &cfg.work_root)
        .output()
        .map_err(|e| RunClass::Infra(format!("doctor spawn failed: {e}")))?;
    if !out.status.success() {
        return Err(RunClass::Infra(format!(
            "doctor exited {}: {}",
            out.status,
            slim(&String::from_utf8_lossy(&out.stderr))
        )));
    }
    let raw: DoctorRaw = serde_json::from_slice(&out.stdout)
        .map_err(|e| RunClass::Infra(format!("doctor report does not parse: {e}")))?;
    if raw.blender_version != "5.0.1" {
        return Err(RunClass::Infra(format!(
            "blender version drift: expected 5.0.1, found {}",
            raw.blender_version
        )));
    }
    if raw.geofunc_version != "1.0.1" {
        return Err(RunClass::Infra(format!(
            "geofunc version drift: expected 1.0.1, found {}",
            raw.geofunc_version
        )));
    }
    if !raw.sandbox_selftest_ok {
        return Err(RunClass::Infra(format!(
            "sandbox-unavailable: {}",
            raw.sandbox_detail
        )));
    }
    if cfg.extra_objects {
        match raw.extra_objects.as_deref() {
            Some("1.0.1") => {}
            other => {
                return Err(RunClass::Infra(format!(
                    "extra-objects posture enabled but the add-on reports {other:?}, expected 1.0.1"
                )));
            }
        }
    }
    Ok(DoctorReport {
        blender_sha256: sha256_file(&cfg.blender)
            .map_err(|e| RunClass::Infra(format!("blender hash failed: {e}")))?,
        blender_version: raw.blender_version,
        geofunc_version: raw.geofunc_version,
        extra_objects: raw.extra_objects,
        landlock_abi: raw.landlock_abi,
        sandbox_selftest_ok: raw.sandbox_selftest_ok,
    })
}

/// Execute one programme, fused mode, through the bridge.
pub fn run(
    cfg: &BridgeConfig,
    programme_text: &str,
    seed_key: &str,
    namespace: Namespace,
) -> RunOutcome {
    let seed = crate::registry::seed_for(seed_key);
    let job_dir = match make_job_dir(cfg) {
        Ok(d) => d,
        Err(e) => {
            return RunOutcome {
                class: RunClass::Infra(format!("job dir: {e}")),
                record: serde_json::json!({"ok": false, "error": e}),
                glb: None,
                job_dir: cfg.work_root.clone(),
            };
        }
    };
    let fail = |class: RunClass, job_dir: &Path| -> RunOutcome {
        let detail = class.detail().unwrap_or("").to_string();
        RunOutcome {
            record: serde_json::json!({
                "ok": false, "class": class.name(), "error": detail,
                "seed_key": seed_key, "seed_literal": seed,
            }),
            class,
            glb: None,
            job_dir: job_dir.to_path_buf(),
        }
    };

    if let Err(e) = std::fs::write(job_dir.join("program.py"), programme_text) {
        return fail(RunClass::Infra(format!("write programme: {e}")), &job_dir);
    }
    let job = serde_json::json!({
        "seed_key": seed_key,
        "seed": seed,
        "namespace": namespace.as_str(),
        "export": "fused",
        "timeout_s": cfg.timeout_s,
        "mem_gb": cfg.mem_gb,
        "registry_sha256": crate::registry::REGISTRY_DATA_SHA256,
        "extra_objects": cfg.extra_objects,
        "blender": cfg.blender.to_string_lossy(),
    });
    if let Err(e) = std::fs::write(
        job_dir.join("job.json"),
        serde_json::to_string_pretty(&job).unwrap_or_default(),
    ) {
        return fail(RunClass::Infra(format!("write job: {e}")), &job_dir);
    }

    // One programme per process; the wall clock is the host's own cap on
    // top of the executor's (the driver also passes the timeout down).
    let spawned = Command::new(&cfg.python)
        .arg(&cfg.driver)
        .arg(&job_dir)
        .env_clear()
        .env("PATH", "/usr/local/bin:/usr/bin:/bin")
        .env("HOME", &job_dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match spawned {
        Ok(c) => c,
        Err(e) => return fail(RunClass::Infra(format!("driver spawn failed: {e}")), &job_dir),
    };
    let deadline = std::time::Instant::now() + Duration::from_secs(cfg.timeout_s + 30);
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Ok(s),
            Ok(None) => {
                if std::time::Instant::now() > deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return fail(
                        RunClass::OverCap(format!("wall-clock timeout {}s", cfg.timeout_s + 30)),
                        &job_dir,
                    );
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(e) => break Err(e),
        }
    };
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    if let Some(mut so) = child.stdout.take() {
        let _ = so.read_to_end(&mut stdout);
    }
    if let Some(mut se) = child.stderr.take() {
        let _ = se.read_to_end(&mut stderr);
    }
    let _ = std::fs::write(job_dir.join("stdout.log"), &stdout);
    let _ = std::fs::write(job_dir.join("stderr.tail"), tail(&stderr, 4000));
    if let Err(e) = status {
        return fail(RunClass::Infra(format!("driver wait failed: {e}")), &job_dir);
    }

    let record_text = match std::fs::read_to_string(job_dir.join("record.json")) {
        Ok(t) => t,
        Err(_) => {
            return fail(
                RunClass::Infra(format!(
                    "driver wrote no record; stderr tail: {}",
                    slim(&String::from_utf8_lossy(&stderr))
                )),
                &job_dir,
            );
        }
    };
    let mut record: serde_json::Value = match serde_json::from_str(&record_text) {
        Ok(v) => v,
        Err(e) => {
            return fail(RunClass::Infra(format!("record does not parse: {e}")), &job_dir);
        }
    };
    let driver_class = record.get("class").and_then(|c| c.as_str()).unwrap_or("").to_string();
    let error = record.get("error").and_then(|c| c.as_str()).unwrap_or("").to_string();
    let class = match driver_class.as_str() {
        "ok" => RunClass::Ok,
        "refusal" => RunClass::Refusal(slim(&error)),
        "infra" => RunClass::Infra(slim(&error)),
        "programme" => RunClass::Programme(slim(&error)),
        _ => RunClass::Infra(format!("driver reported unknown class {driver_class:?}")),
    };
    if class != RunClass::Ok {
        if let Some(obj) = record.as_object_mut() {
            obj.insert("class".to_string(), serde_json::json!(class.name()));
        }
        return RunOutcome { class, record, glb: None, job_dir };
    }

    // The G4 cure: output caps are read from the GLB's header and
    // accessor counts before any downstream parse.
    let glb_path = job_dir.join("out.glb");
    match glb_cap_check(&glb_path) {
        CapVerdict::Ok { faces, bytes } => {
            if let Some(obj) = record.as_object_mut() {
                obj.insert("class".to_string(), serde_json::json!("OK"));
                obj.insert("glb_bytes".to_string(), serde_json::json!(bytes));
                obj.insert("glb_faces_counted".to_string(), serde_json::json!(faces));
                obj.insert(
                    "glb_sha256".to_string(),
                    serde_json::json!(sha256_file(&glb_path).unwrap_or_default()),
                );
            }
            RunOutcome { class: RunClass::Ok, record, glb: Some(glb_path), job_dir }
        }
        CapVerdict::OverCap(why) => {
            let quarantine = job_dir.join("quarantine");
            let _ = std::fs::create_dir_all(&quarantine);
            let moved = quarantine.join("out.glb");
            let _ = std::fs::rename(&glb_path, &moved);
            if let Some(obj) = record.as_object_mut() {
                obj.insert("class".to_string(), serde_json::json!("OVER-CAP"));
                obj.insert("quarantined_to".to_string(), serde_json::json!(moved.to_string_lossy()));
            }
            RunOutcome {
                class: RunClass::OverCap(why),
                record,
                glb: None,
                job_dir,
            }
        }
        CapVerdict::NotGlb(why) => RunOutcome {
            class: RunClass::Programme(format!("executor produced a non-GLB artefact: {why}")),
            record,
            glb: None,
            job_dir,
        },
    }
}

/// The outcome of a prepare run (reference/upload mesh -> reference GLB).
#[derive(Debug)]
pub struct PrepareOutcome {
    pub class: RunClass,
    pub record: serde_json::Value,
    pub glb: Option<PathBuf>,
    pub job_dir: PathBuf,
}

/// Prepare a reference/upload mesh under the section 6.3 envelope: the
/// extension allowlist and the 50 MB cap are checked here and again
/// inside the envelope; the parse itself runs sandboxed with a memory
/// cap (the G3 cure).
pub fn prepare(cfg: &BridgeConfig, input: &Path) -> PrepareOutcome {
    let job_dir = match make_job_dir(cfg) {
        Ok(d) => d,
        Err(e) => {
            return PrepareOutcome {
                class: RunClass::Infra(format!("job dir: {e}")),
                record: serde_json::json!({"ok": false, "error": e}),
                glb: None,
                job_dir: cfg.work_root.clone(),
            };
        }
    };
    let fail = |class: RunClass| -> PrepareOutcome {
        let detail = class.detail().unwrap_or("").to_string();
        PrepareOutcome {
            record: serde_json::json!({"ok": false, "class": class.name(), "error": detail}),
            class,
            glb: None,
            job_dir: job_dir.clone(),
        }
    };
    let ext = input
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !UPLOAD_EXTENSIONS.contains(&ext.as_str()) {
        return fail(RunClass::Refusal(format!(
            "prepare-extension: .{ext} is not in the allowlist {UPLOAD_EXTENSIONS:?}"
        )));
    }
    match std::fs::metadata(input) {
        Ok(m) if m.len() > MAX_UPLOAD_BYTES => {
            return fail(RunClass::OverCap(format!(
                "prepare-size: {} bytes over the {MAX_UPLOAD_BYTES}-byte upload cap",
                m.len()
            )));
        }
        Ok(_) => {}
        Err(e) => return fail(RunClass::Infra(format!("upload stat failed: {e}"))),
    }
    let out_glb = job_dir.join("reference.glb");
    let status = Command::new(&cfg.python)
        .arg(&cfg.prepare_script)
        .arg(&job_dir)
        .arg(input)
        .arg(&out_glb)
        .env_clear()
        .env("PATH", "/usr/local/bin:/usr/bin:/bin")
        .env("HOME", &job_dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output();
    let out = match status {
        Ok(o) => o,
        Err(e) => return fail(RunClass::Infra(format!("prepare spawn failed: {e}"))),
    };
    let _ = std::fs::write(job_dir.join("prepare-stderr.tail"), tail(&out.stderr, 4000));
    let record: serde_json::Value = std::fs::read_to_string(job_dir.join("prepare_record.json"))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_else(|| serde_json::json!({"ok": false, "error": "prepare wrote no record"}));
    let cls = record.get("class").and_then(|c| c.as_str()).unwrap_or("infra").to_string();
    let error = record.get("error").and_then(|c| c.as_str()).unwrap_or("").to_string();
    let class = match cls.as_str() {
        "ok" => RunClass::Ok,
        "refusal" => RunClass::Refusal(slim(&error)),
        "over-cap" => RunClass::OverCap(slim(&error)),
        _ => RunClass::Infra(slim(&error)),
    };
    let glb = if class == RunClass::Ok && out_glb.exists() {
        Some(out_glb)
    } else {
        None
    };
    PrepareOutcome { class, record, glb, job_dir }
}

/// The verdict of the pre-parse output cap check.
#[derive(Debug, PartialEq, Eq)]
pub enum CapVerdict {
    Ok { faces: u64, bytes: u64 },
    OverCap(String),
    NotGlb(String),
}

/// Read a GLB's file size and face count from its header and JSON-chunk
/// accessor counts — without materialising geometry (the G4 cure). The
/// face count sums, over every mesh primitive, the index accessor's count
/// (or the position accessor's, for unindexed primitives) divided by 3.
pub fn glb_cap_check(path: &Path) -> CapVerdict {
    let bytes = match std::fs::metadata(path) {
        Ok(m) => m.len(),
        Err(e) => return CapVerdict::NotGlb(format!("stat: {e}")),
    };
    if bytes > MAX_OUTPUT_BYTES {
        return CapVerdict::OverCap(format!(
            "file-size: {bytes} bytes over the {MAX_OUTPUT_BYTES}-byte cap"
        ));
    }
    let data = match std::fs::read(path) {
        Ok(d) => d,
        Err(e) => return CapVerdict::NotGlb(format!("read: {e}")),
    };
    if data.len() < 20 || &data[0..4] != b"glTF" {
        return CapVerdict::NotGlb("bad magic".to_string());
    }
    let json_len = u32::from_le_bytes([data[12], data[13], data[14], data[15]]) as usize;
    if &data[16..20] != b"JSON" || 20 + json_len > data.len() {
        return CapVerdict::NotGlb("bad JSON chunk header".to_string());
    }
    let doc: serde_json::Value = match serde_json::from_slice(&data[20..20 + json_len]) {
        Ok(v) => v,
        Err(e) => return CapVerdict::NotGlb(format!("JSON chunk does not parse: {e}")),
    };
    let accessors = doc.get("accessors").and_then(|a| a.as_array());
    let count_of = |idx: u64| -> Option<u64> {
        accessors?
            .get(idx as usize)?
            .get("count")?
            .as_u64()
    };
    let mut faces: u64 = 0;
    if let Some(meshes) = doc.get("meshes").and_then(|m| m.as_array()) {
        for mesh in meshes {
            if let Some(prims) = mesh.get("primitives").and_then(|p| p.as_array()) {
                for prim in prims {
                    let n = if let Some(idx) = prim.get("indices").and_then(|i| i.as_u64()) {
                        count_of(idx)
                    } else if let Some(pos) = prim
                        .get("attributes")
                        .and_then(|a| a.get("POSITION"))
                        .and_then(|i| i.as_u64())
                    {
                        count_of(pos)
                    } else {
                        None
                    };
                    faces += n.unwrap_or(0) / 3;
                }
            }
        }
    }
    if faces > MAX_OUTPUT_FACES {
        return CapVerdict::OverCap(format!(
            "face-count: {faces} faces over the {MAX_OUTPUT_FACES}-face cap"
        ));
    }
    CapVerdict::Ok { faces, bytes }
}

/// sha256 hex of a file's bytes.
pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = [0_u8; 65536];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(format!("{:x}", h.finalize()))
}

/// Slim a caller-facing error (section 6.7): at most 600 chars, and when
/// the text carries a traceback, its last line rides along.
pub fn slim(text: &str) -> String {
    let text = text.trim();
    if text.chars().count() <= 600 {
        return text.to_string();
    }
    let last_line = text.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("");
    let head: String = text.chars().take(600 - last_line.chars().count().min(200)).collect();
    format!("{head} ... {last_line}").chars().take(600).collect()
}

fn tail(bytes: &[u8], max: usize) -> Vec<u8> {
    if bytes.len() <= max {
        bytes.to_vec()
    } else {
        bytes[bytes.len() - max..].to_vec()
    }
}

/// Create `<work_root>/jobs/<utc>-<rand>/`, mode 0700.
fn make_job_dir(cfg: &BridgeConfig) -> Result<PathBuf, String> {
    let jobs = cfg.work_root.join("jobs");
    std::fs::create_dir_all(&jobs).map_err(|e| e.to_string())?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let stamp = utc_stamp(now.as_secs());
    let mut rand = [0_u8; 8];
    let mut f = std::fs::File::open("/dev/urandom").map_err(|e| e.to_string())?;
    f.read_exact(&mut rand).map_err(|e| e.to_string())?;
    let suffix: String = rand.iter().map(|b| format!("{b:02x}")).collect();
    let dir = jobs.join(format!("{stamp}-{suffix}"));
    std::fs::create_dir(&dir).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| e.to_string())?;
    }
    Ok(dir)
}

/// `YYYYMMDDThhmmssZ` for a unix timestamp (civil-from-days algorithm).
fn utc_stamp(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let tod = secs % 86_400;
    let (h, m, s) = (tod / 3600, (tod % 3600) / 60, tod % 60);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let yr = if mo <= 2 { y + 1 } else { y };
    format!("{yr:04}{mo:02}{d:02}T{h:02}{m:02}{s:02}Z")
}

/// The outcome of a parts-mode run (DESIGN section 10): the fused GLB
/// (the determinism gate's artefact, produced by the same build), the
/// parts GLB, and the loss ledger.
#[derive(Debug)]
pub struct PartsOutcome {
    pub class: RunClass,
    pub record: serde_json::Value,
    pub glb: Option<PathBuf>,
    pub parts_glb: Option<PathBuf>,
    pub ledger_path: Option<PathBuf>,
    pub job_dir: PathBuf,
}

/// Execute one programme in parts mode: the census runs first (a
/// programme the census cannot resolve exactly is refused by name —
/// the ledger's accuracy is the gate, and a guessed census would
/// certify the guess), then the bridge driver runs the parts path.
/// On success the ledger is built here, from the census joined with
/// the runtime's decomposition report and the parts GLB's actual
/// nodes, and verified by [`crate::ledger::verify_ledger`] before the
/// outcome is allowed to call itself Ok.
pub fn run_parts(
    cfg: &BridgeConfig,
    programme_text: &str,
    seed_key: &str,
    namespace: Namespace,
) -> PartsOutcome {
    let seed = crate::registry::seed_for(seed_key);
    let job_dir = match make_job_dir(cfg) {
        Ok(d) => d,
        Err(e) => {
            return PartsOutcome {
                class: RunClass::Infra(format!("job dir: {e}")),
                record: serde_json::json!({"ok": false, "error": e}),
                glb: None,
                parts_glb: None,
                ledger_path: None,
                job_dir: cfg.work_root.clone(),
            };
        }
    };
    let fail = |class: RunClass| -> PartsOutcome {
        let detail = class.detail().unwrap_or("").to_string();
        PartsOutcome {
            record: serde_json::json!({
                "ok": false, "class": class.name(), "error": detail,
                "seed_key": seed_key, "seed_literal": seed,
            }),
            class,
            glb: None,
            parts_glb: None,
            ledger_path: None,
            job_dir: job_dir.clone(),
        }
    };

    if let Err(e) = std::fs::write(job_dir.join("program.py"), programme_text) {
        return fail(RunClass::Infra(format!("write programme: {e}")));
    }
    let program = crate::program::Program::parse(programme_text);
    let census = match crate::partcensus::census_programme(&program) {
        Ok(c) => c,
        Err(cause) => {
            return fail(RunClass::Refusal(format!("parts-census: {cause}")));
        }
    };
    // The node names the parts export carries, in order.
    let node_names: Vec<String> = match census.shape {
        crate::partcensus::RootShape::Assembly => {
            census.parts.iter().map(|p| p.name.clone()).collect()
        }
        crate::partcensus::RootShape::WeldAssembly | crate::partcensus::RootShape::Boolean => {
            vec![census.result_name.clone()]
        }
        crate::partcensus::RootShape::Single => {
            vec![census.parts[0].name.clone()]
        }
    };
    let census_json = serde_json::json!({
        "shape": census.shape.as_str(),
        "result_name": census.result_name,
        "result_source": census.result_source,
        "node_names": node_names,
        "parts": census.parts.iter().map(|p| serde_json::json!({
            "name": p.name,
            "source": p.source,
            "status": p.status,
            "notes": p.notes,
        })).collect::<Vec<_>>(),
    });
    let job = serde_json::json!({
        "seed_key": seed_key,
        "seed": seed,
        "namespace": namespace.as_str(),
        "export": "parts",
        "timeout_s": cfg.timeout_s,
        "mem_gb": cfg.mem_gb,
        "registry_sha256": crate::registry::REGISTRY_DATA_SHA256,
        "extra_objects": cfg.extra_objects,
        "blender": cfg.blender.to_string_lossy(),
        "census": census_json,
    });
    if let Err(e) = std::fs::write(
        job_dir.join("job.json"),
        serde_json::to_string_pretty(&job).unwrap_or_default(),
    ) {
        return fail(RunClass::Infra(format!("write job: {e}")));
    }

    // One programme per process; the wall clock is the host's own cap
    // on top of the executor's (as in fused mode).
    let spawned = Command::new(&cfg.python)
        .arg(&cfg.driver)
        .arg(&job_dir)
        .env_clear()
        .env("PATH", "/usr/local/bin:/usr/bin:/bin")
        .env("HOME", &job_dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match spawned {
        Ok(c) => c,
        Err(e) => return fail(RunClass::Infra(format!("driver spawn failed: {e}"))),
    };
    let deadline = std::time::Instant::now() + Duration::from_secs(cfg.timeout_s + 30);
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Ok(s),
            Ok(None) => {
                if std::time::Instant::now() > deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return fail(RunClass::OverCap(format!(
                        "wall-clock timeout {}s",
                        cfg.timeout_s + 30
                    )));
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(e) => break Err(e),
        }
    };
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    if let Some(mut so) = child.stdout.take() {
        let _ = so.read_to_end(&mut stdout);
    }
    if let Some(mut se) = child.stderr.take() {
        let _ = se.read_to_end(&mut stderr);
    }
    let _ = std::fs::write(job_dir.join("stdout.log"), &stdout);
    let _ = std::fs::write(job_dir.join("stderr.tail"), tail(&stderr, 4000));
    if let Err(e) = status {
        return fail(RunClass::Infra(format!("driver wait failed: {e}")));
    }

    let record_text = match std::fs::read_to_string(job_dir.join("record.json")) {
        Ok(t) => t,
        Err(_) => {
            return fail(RunClass::Infra(format!(
                "driver wrote no record; stderr tail: {}",
                slim(&String::from_utf8_lossy(&stderr))
            )));
        }
    };
    let mut record: serde_json::Value = match serde_json::from_str(&record_text) {
        Ok(v) => v,
        Err(e) => {
            return fail(RunClass::Infra(format!("record does not parse: {e}")));
        }
    };
    let driver_class = record.get("class").and_then(|c| c.as_str()).unwrap_or("").to_string();
    let error = record.get("error").and_then(|c| c.as_str()).unwrap_or("").to_string();
    let class = match driver_class.as_str() {
        "ok" => RunClass::Ok,
        "refusal" => RunClass::Refusal(slim(&error)),
        "infra" => RunClass::Infra(slim(&error)),
        "programme" => RunClass::Programme(slim(&error)),
        _ => RunClass::Infra(format!("driver reported unknown class {driver_class:?}")),
    };
    if class != RunClass::Ok {
        if let Some(obj) = record.as_object_mut() {
            obj.insert("class".to_string(), serde_json::json!(class.name()));
        }
        return PartsOutcome {
            class,
            record,
            glb: None,
            parts_glb: None,
            ledger_path: None,
            job_dir,
        };
    }

    // Caps on both artefacts, read from their headers before any
    // downstream parse (the G4 cure, applied to the parts GLB too).
    let glb_path = job_dir.join("out.glb");
    let fused_faces = match glb_cap_check(&glb_path) {
        CapVerdict::Ok { faces, bytes } => {
            if let Some(obj) = record.as_object_mut() {
                obj.insert("glb_bytes".to_string(), serde_json::json!(bytes));
                obj.insert("glb_faces_counted".to_string(), serde_json::json!(faces));
                obj.insert(
                    "glb_sha256".to_string(),
                    serde_json::json!(sha256_file(&glb_path).unwrap_or_default()),
                );
            }
            faces
        }
        CapVerdict::OverCap(why) => {
            return PartsOutcome {
                class: RunClass::OverCap(why),
                record,
                glb: None,
                parts_glb: None,
                ledger_path: None,
                job_dir,
            };
        }
        CapVerdict::NotGlb(why) => {
            return PartsOutcome {
                class: RunClass::Programme(format!(
                    "executor produced a non-GLB artefact: {why}"
                )),
                record,
                glb: None,
                parts_glb: None,
                ledger_path: None,
                job_dir,
            };
        }
    };
    let parts_path = job_dir.join("parts.glb");
    match glb_cap_check(&parts_path) {
        CapVerdict::Ok { faces, bytes } => {
            if let Some(obj) = record.as_object_mut() {
                obj.insert("parts_glb_bytes".to_string(), serde_json::json!(bytes));
                obj.insert("parts_glb_faces_counted".to_string(), serde_json::json!(faces));
                obj.insert(
                    "parts_glb_sha256".to_string(),
                    serde_json::json!(sha256_file(&parts_path).unwrap_or_default()),
                );
            }
        }
        CapVerdict::OverCap(why) => {
            return PartsOutcome {
                class: RunClass::OverCap(format!("parts export: {why}")),
                record,
                glb: Some(glb_path),
                parts_glb: None,
                ledger_path: None,
                job_dir,
            };
        }
        CapVerdict::NotGlb(why) => {
            return PartsOutcome {
                class: RunClass::Programme(format!(
                    "executor produced a non-GLB parts artefact: {why}"
                )),
                record,
                glb: Some(glb_path),
                parts_glb: None,
                ledger_path: None,
                job_dir,
            };
        }
    }

    // The ledger: census joined with the runtime's decomposition
    // report and the parts GLB's actual nodes.
    let report: crate::ledger::PartsReport = match std::fs::read_to_string(job_dir.join("parts.json"))
        .map_err(|e| e.to_string())
        .and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string()))
    {
        Ok(r) => r,
        Err(e) => {
            return PartsOutcome {
                class: RunClass::Infra(format!("parts report unreadable: {e}")),
                record,
                glb: Some(glb_path),
                parts_glb: Some(parts_path),
                ledger_path: None,
                job_dir,
            };
        }
    };
    let node_faces = match crate::ledger::glb_node_faces(&parts_path) {
        Ok(n) => n,
        Err(e) => {
            return PartsOutcome {
                class: RunClass::Infra(format!("parts GLB nodes unreadable: {e}")),
                record,
                glb: Some(glb_path),
                parts_glb: Some(parts_path),
                ledger_path: None,
                job_dir,
            };
        }
    };
    let mut cursor = node_faces.iter();
    let mut consumed: Vec<Option<u64>> = Vec::new();
    for part in &census.parts {
        match &part.status {
            crate::ledger::PartStatus::Preserved | crate::ledger::PartStatus::SingleMesh => {
                let faces = match cursor.clone().next() {
                    Some(node) if node.name == part.name => {
                        cursor.next();
                        Some(node.faces)
                    }
                    _ => Some(0),
                };
                consumed.push(faces);
            }
            _ => consumed.push(None),
        }
    }
    let ledger = crate::ledger::Ledger {
        entries: census
            .parts
            .iter()
            .zip(consumed.iter())
            .map(|(p, faces)| crate::ledger::LedgerEntry {
                name: p.name.clone(),
                source: p.source.clone(),
                faces: *faces,
                status: p.status.clone(),
                notes: p.notes.clone(),
            })
            .collect(),
        result: Some(crate::ledger::ResultInfo {
            name: census.result_name.clone(),
            source: census.result_source.clone(),
            faces: Some(fused_faces),
        }),
    };
    if let Err(e) =
        crate::ledger::verify_ledger(&census, &report, &ledger, &node_faces, fused_faces)
    {
        if let Some(obj) = record.as_object_mut() {
            obj.insert("class".to_string(), serde_json::json!("PROGRAMME"));
        }
        return PartsOutcome {
            class: RunClass::Programme(format!("ledger-accuracy: {e}")),
            record,
            glb: Some(glb_path),
            parts_glb: Some(parts_path),
            ledger_path: None,
            job_dir,
        };
    }
    let ledger_path = job_dir.join("ledger.json");
    let ledger_text = serde_json::to_string_pretty(&ledger).unwrap_or_default();
    if let Err(e) = std::fs::write(&ledger_path, ledger_text + "\n") {
        return PartsOutcome {
            class: RunClass::Infra(format!("write ledger: {e}")),
            record,
            glb: Some(glb_path),
            parts_glb: Some(parts_path),
            ledger_path: None,
            job_dir,
        };
    }
    if let Some(obj) = record.as_object_mut() {
        obj.insert("class".to_string(), serde_json::json!("OK"));
        obj.insert(
            "ledger_sha256".to_string(),
            serde_json::json!(sha256_file(&ledger_path).unwrap_or_default()),
        );
        obj.insert(
            "parts_accounted".to_string(),
            serde_json::json!(ledger.accounted()),
        );
    }
    PartsOutcome {
        class: RunClass::Ok,
        record,
        glb: Some(glb_path),
        parts_glb: Some(parts_path),
        ledger_path: Some(ledger_path),
        job_dir,
    }
}
