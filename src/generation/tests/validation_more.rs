//! Validation tests, second set: contract pieces used as intended.

use serde_json::json;

use super::fixture::{
    Behavior, FakeGpu, StartMode, Tree, atelier, img_request, test_png, txt_request,
};
use crate::generation::admission::{Lane, sha256_bytes, sha256_file};
use crate::generation::backend::{QueueInfo, parse_system_info};
use crate::generation::config::{Profile, overlaps, resolve_path};
use crate::generation::error::{AtelierError, ErrorClass, ErrorCode};
use crate::generation::lifecycle::parse_nvidia_smi;
use crate::generation::paths::{
    admit_source, create_job_dir, decode_png, safe_output_name, write_new,
};
use crate::generation::service::{ModelsRequest, img2img_params};
use crate::generation::template::{IRIS_IMG2IMG, Template};

#[test]
fn resolve_path_prefers_env() {
    let path = resolve_path(Some("/etc/x.toml"), Some("/home/u"), None).expect("path");
    assert_eq!(path, std::path::PathBuf::from("/etc/x.toml"));
}

#[test]
fn resolve_path_defaults_under_home() {
    // Neither config present: the current (lumen) default is named.
    let path = resolve_path(None, Some("/home/u"), None).expect("path");
    assert_eq!(
        path,
        std::path::PathBuf::from("/home/u/.config/lumen/lumen.toml")
    );
    // D-1041 fallback: a home carrying only the pre-rename config
    // resolves to it; once the lumen config exists, it wins.
    let tree = Tree::new();
    let home = tree.path("home");
    let legacy = home.join(".config/atelier/atelier.toml");
    std::fs::create_dir_all(legacy.parent().expect("parent")).expect("mkdir legacy");
    std::fs::write(&legacy, b"").expect("write legacy");
    let home_str = home.to_str().expect("home utf8");
    assert_eq!(
        resolve_path(None, Some(home_str), None).expect("path"),
        legacy
    );
    let current = home.join(".config/lumen/lumen.toml");
    std::fs::create_dir_all(current.parent().expect("parent")).expect("mkdir current");
    std::fs::write(&current, b"").expect("write current");
    assert_eq!(
        resolve_path(None, Some(home_str), None).expect("path"),
        current
    );
}

#[test]
fn resolve_path_xdg_absolute_wins_over_home() {
    // An absolute $XDG_CONFIG_HOME alone names the config home:
    // with nothing under it, the XDG current default is named even
    // when the home config exists.
    let tree = Tree::new();
    let home = tree.path("home");
    let current = home.join(".config/lumen/lumen.toml");
    std::fs::create_dir_all(current.parent().expect("parent")).expect("mkdir current");
    std::fs::write(&current, b"").expect("write current");
    let xdg = tree.path("xdg");
    std::fs::create_dir_all(&xdg).expect("mkdir xdg");
    let home_str = home.to_str().expect("home utf8");
    let xdg_str = xdg.to_str().expect("xdg utf8");
    assert_eq!(
        resolve_path(None, Some(home_str), Some(xdg_str)).expect("path"),
        xdg.join("lumen/lumen.toml")
    );
    // A legacy-only XDG tree resolves to the legacy path, and once
    // the XDG current config exists it wins, exactly as under home.
    let legacy = xdg.join("atelier/atelier.toml");
    std::fs::create_dir_all(legacy.parent().expect("parent")).expect("mkdir legacy");
    std::fs::write(&legacy, b"").expect("write legacy");
    assert_eq!(
        resolve_path(None, Some(home_str), Some(xdg_str)).expect("path"),
        legacy
    );
    let xdg_current = xdg.join("lumen/lumen.toml");
    std::fs::create_dir_all(xdg_current.parent().expect("parent")).expect("mkdir xdg current");
    std::fs::write(&xdg_current, b"").expect("write xdg current");
    assert_eq!(
        resolve_path(None, Some(home_str), Some(xdg_str)).expect("path"),
        xdg_current
    );
}

#[test]
fn resolve_path_xdg_relative_is_ignored() {
    // The XDG rule: a relative $XDG_CONFIG_HOME is ignored and the
    // home fallback governs, for both default paths.
    let path = resolve_path(None, Some("/home/u"), Some("relative/dir")).expect("path");
    assert_eq!(
        path,
        std::path::PathBuf::from("/home/u/.config/lumen/lumen.toml")
    );
    let home = std::path::Path::new("/home/u");
    assert_eq!(
        crate::generation::config::default_path(home, Some("relative/dir")),
        std::path::PathBuf::from("/home/u/.config/lumen/lumen.toml")
    );
    assert_eq!(
        crate::generation::config::legacy_default_path(home, Some("/xdg")),
        std::path::PathBuf::from("/xdg/atelier/atelier.toml")
    );
}

#[test]
fn resolve_path_xdg_absolute_needs_no_home() {
    // With an absolute $XDG_CONFIG_HOME, $HOME is not needed to
    // name the default config path.
    let path = resolve_path(None, None, Some("/xdg-lumen-test")).expect("path");
    assert_eq!(
        path,
        std::path::PathBuf::from("/xdg-lumen-test/lumen/lumen.toml")
    );
    // And with neither, resolution still fails closed.
    assert!(resolve_path(None, None, None).is_err());
    assert!(resolve_path(None, None, Some("relative/dir")).is_err());
}

#[test]
fn profiles_parse_with_fixed_classes() {
    assert_eq!(Profile::parse("qompass").expect("q").content_class(), "sfw");
    assert_eq!(
        Profile::parse("ntranch").expect("n").content_class(),
        "adult"
    );
}

#[test]
fn sibling_roots_do_not_overlap() {
    assert!(!overlaps("/a/qompass".as_ref(), "/a/ntranch".as_ref()));
    assert!(!overlaps("/a/out".as_ref(), "/a/outer".as_ref()));
}

#[test]
fn error_codes_are_unique_and_classed() {
    let codes = [
        ErrorCode::ConfigMissing,
        ErrorCode::ProfileRootOverlap,
        ErrorCode::CheckpointHashMismatch,
        ErrorCode::SourceOutsideRoots,
        ErrorCode::EngineUnownedPresent,
        ErrorCode::TemplateNotApiFormat,
        ErrorCode::ExecutionFailed,
        ErrorCode::OutputEscapeRefused,
        ErrorCode::CleanupFailed,
        ErrorCode::ArgumentInvalid,
    ];
    let mut names: Vec<_> = codes.iter().map(|code| code.as_str()).collect();
    names.dedup();
    assert_eq!(names.len(), codes.len());
    assert_eq!(ErrorCode::CleanupFailed.class(), ErrorClass::Cleanup);
    assert_eq!(ErrorCode::OutputEscapeRefused.class(), ErrorClass::Output);
}

#[test]
fn error_json_shape_and_bound() {
    let error = AtelierError::new(ErrorCode::ExecutionFailed, "x".repeat(10_000));
    assert!(error.message.len() <= crate::generation::error::ERROR_MESSAGE_BYTES_MAX + 4);
    let value = error.to_json();
    assert_eq!(value["error"]["code"], "execution_failed");
    assert_eq!(value["error"]["class"], "execution");
}

#[test]
fn file_hash_matches_bytes_hash() {
    let tree = Tree::new();
    let path = tree.path("h.bin");
    std::fs::write(&path, b"abc").expect("write");
    assert_eq!(sha256_file(&path, 16).expect("hash"), sha256_bytes(b"abc"));
    assert_eq!(
        sha256_bytes(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn lanes_parse() {
    assert_eq!(Lane::parse("image").ok(), Some(Lane::Image));
    assert_eq!(Lane::parse("video").ok(), Some(Lane::Video));
}

#[test]
fn img2img_template_node_classes() {
    let classes = Template::embedded(&IRIS_IMG2IMG).node_classes();
    for class in [
        "LoadImage",
        "VAEEncode",
        "ImageScale",
        "KSampler",
        "SaveImage",
    ] {
        assert!(classes.iter().any(|name| name == class), "{class}");
    }
}

#[test]
fn img2img_default_denoise_comes_from_template() {
    let tree = Tree::new();
    let config = tree.config("ntranch");
    let template = Template::embedded(&IRIS_IMG2IMG);
    let mut request = img_request("/x");
    request.denoise = None;
    request.width = None;
    request.height = None;
    let params = img2img_params(&config, &template, &request).expect("params");
    assert_eq!(params.denoise, 0.6);
    assert_eq!((params.width, params.height), (1280, 720));
}

#[test]
fn system_info_parses_device_and_version() {
    let info = parse_system_info(&json!({"system": {"comfyui_version": "0.39.0"},
        "devices": [{"name": "cuda:0 NVIDIA RTX A6000 : cudaMallocAsync", "vram_total": 10, "vram_free": 5}]}))
    .expect("info");
    assert_eq!(info.engine_version.as_deref(), Some("0.39.0"));
    assert_eq!(info.devices[0].vram_free_bytes, 5);
}

#[test]
fn nvidia_smi_line_parses() {
    let snapshot = parse_nvidia_smi(1, "NVIDIA RTX A6000, 7, 45533\n").expect("parse");
    assert_eq!(snapshot.name, "NVIDIA RTX A6000");
    assert_eq!(
        (snapshot.memory_used_mib, snapshot.memory_free_mib),
        (7, 45533)
    );
}

#[test]
fn queue_contains_running_and_pending() {
    let queue = QueueInfo {
        running: vec!["a".into()],
        pending: vec!["b".into()],
    };
    assert!(queue.contains("a") && queue.contains("b") && !queue.contains("c"));
}

#[test]
fn decode_reports_dimensions_and_blank_measure() {
    let blank = decode_png(&test_png(16, 8, false)).expect("blank");
    assert_eq!((blank.width, blank.height), (16, 8));
    assert_eq!(blank.pixel_stddev, 0.0);
    assert!(
        decode_png(&test_png(16, 8, true))
            .expect("varied")
            .pixel_stddev
            > 1.0
    );
}

#[test]
fn comfy_style_output_names_accepted() {
    for name in ["lumen-j1_00001_.png", "ComfyUI_00042_.png", "a b (1).png"] {
        assert_eq!(safe_output_name(name, "").expect("ok"), name);
    }
}

#[test]
fn job_dir_and_new_file_land_inside_root() {
    let tree = Tree::new();
    let root = tree.path("qompass/out").canonicalize().expect("c");
    let dir = create_job_dir(&root, "j-ok-1").expect("dir");
    let path = write_new(&root, &dir, "x.png", b"bytes").expect("write");
    assert!(path.starts_with(&root));
    assert_eq!(std::fs::read(path).expect("read"), b"bytes");
}

#[test]
fn source_admission_labels_root_and_reads_dims() {
    let tree = Tree::new();
    std::fs::create_dir_all(tree.path("ntranch/src/scene")).expect("mkdir");
    let bytes = test_png(24, 16, true);
    std::fs::write(tree.path("ntranch/src/scene/a.png"), &bytes).expect("write");
    let config = tree.config("ntranch");
    let source = admit_source(
        &tree.p("ntranch/src/scene/a.png"),
        &config.ntranch.source_roots,
        1 << 20,
    )
    .expect("admit");
    assert_eq!(source.label, "source_root[0]:scene/a.png");
    assert_eq!((source.width, source.height), (24, 16));
    assert_eq!(source.sha256, sha256_bytes(&bytes));
}

#[tokio::test]
async fn models_lane_music_lists_only_aria() {
    let tree = Tree::new();
    let (core, _) = atelier(
        &tree,
        "ntranch",
        Behavior::default(),
        StartMode::Normal,
        FakeGpu::default(),
    );
    let music = core
        .models(&ModelsRequest {
            lane: Some("music".into()),
        })
        .expect("music");
    assert_eq!(music["profile"], "ntranch");
    assert_eq!(music["models"].as_array().map(Vec::len), Some(0));
    assert_eq!(music["unimplemented"][0]["model"], "aria");
    assert_eq!(music["unimplemented"].as_array().map(Vec::len), Some(1));
}

#[tokio::test]
async fn status_reports_last_job_after_success() {
    let tree = Tree::new();
    let (core, _) = atelier(
        &tree,
        "qompass",
        Behavior::default(),
        StartMode::Normal,
        FakeGpu::default(),
    );
    let result = core.txt2img(txt_request()).await.expect("job");
    let status = core.status().await;
    assert_eq!(status["last_job"]["job_id"], result.job_id);
    assert_eq!(status["last_job"]["ok"], true);
    assert_eq!(status["queue_depth"], 0);
    assert_eq!(
        status["last_engine_evidence"]["engine_version"],
        "0.39.0-fake"
    );
}

#[test]
fn rfc3339_epoch_zero() {
    assert_eq!(
        crate::generation::log::rfc3339(0),
        "1970-01-01T00:00:00.000Z"
    );
}
