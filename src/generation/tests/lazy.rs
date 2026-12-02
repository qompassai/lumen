//! F18 lazy-admission tests: half validation (a lazy core serves
//! read-only faces and valid generations, admitting only the model a
//! job selects), half adversarial (invalid arguments and a tampered
//! checkpoint refuse by name with no generation executed, and no
//! admission computed for anything the job did not select).

use std::sync::atomic::Ordering;

use serde_json::json;

use super::fixture::{Behavior, FakeGpu, StartMode, Tree, atelier_lazy, txt_request};
use crate::generation::error::ErrorCode;
use crate::generation::service::{ModelsRequest, Txt2ImgRequest};

fn txt(value: serde_json::Value) -> Txt2ImgRequest {
    serde_json::from_value(value).expect("request")
}

#[tokio::test]
async fn lazy_read_only_faces_compute_no_admission() {
    let tree = Tree::new();
    let (core, _seen) = atelier_lazy(
        &tree,
        "qompass",
        Behavior::default(),
        StartMode::Normal,
        FakeGpu::default(),
    );
    let models = core.models(&ModelsRequest { lane: None }).expect("models");
    assert_eq!(models["models"][0]["hash_check"], "not_checked");
    assert_eq!(models["models"][1]["hash_check"], "not_checked");
    assert!(models["not_admitted"].as_array().expect("array").is_empty());
    let status = core.status().await;
    assert_eq!(status["admission_mode"], "lazy");
    assert_eq!(status["admitted_models"], json!([]));
    // Neither face hashed anything.
    assert!(core.admission_checked("iris").is_none());
    assert!(core.admission_checked("wai").is_none());
}

#[tokio::test]
async fn lazy_invalid_width_refuses_without_admission_or_launch() {
    let tree = Tree::new();
    let (core, seen) = atelier_lazy(
        &tree,
        "qompass",
        Behavior::default(),
        StartMode::Normal,
        FakeGpu::default(),
    );
    let error = core
        .txt2img(txt(
            json!({"model": "iris", "prompt": "a stage", "width": 100, "height": 512}),
        ))
        .await
        .expect_err("invalid width must refuse");
    assert_eq!(error.code, ErrorCode::ArgumentInvalid);
    assert!(error.message.contains("width"), "{error}");
    assert!(core.admission_checked("iris").is_none());
    assert_eq!(seen.launches.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn lazy_unknown_model_refuses_without_admission_or_launch() {
    let tree = Tree::new();
    let (core, seen) = atelier_lazy(
        &tree,
        "qompass",
        Behavior::default(),
        StartMode::Normal,
        FakeGpu::default(),
    );
    let error = core
        .txt2img(txt(json!({"model": "no-such-model", "prompt": "a stage"})))
        .await
        .expect_err("unknown model must refuse");
    assert_eq!(error.code, ErrorCode::ModelUnknown);
    assert_eq!(seen.launches.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn lazy_tampered_checkpoint_refuses_by_name_before_generation() {
    let tree = Tree::new();
    // Planted control: flip one byte of the iris checkpoint on disk.
    let checkpoint = tree.path("models/Illustrious-XL-v1.1.safetensors");
    let mut bytes = std::fs::read(&checkpoint).expect("read ckpt");
    bytes[0] ^= 0x01;
    std::fs::write(&checkpoint, bytes).expect("tamper ckpt");
    let (core, seen) = atelier_lazy(
        &tree,
        "qompass",
        Behavior::default(),
        StartMode::Normal,
        FakeGpu::default(),
    );
    let error = core
        .txt2img(txt_request())
        .await
        .expect_err("tampered checkpoint must refuse");
    assert_eq!(error.code, ErrorCode::ModelNotAdmitted);
    assert!(error.message.contains("iris"), "{error}");
    let admission = core.admission_checked("iris").expect("computed");
    assert!(!admission.admitted);
    assert_eq!(
        admission.refusal_code,
        Some(ErrorCode::CheckpointHashMismatch.as_str())
    );
    // No generation executed: the engine was never launched.
    assert_eq!(seen.launches.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn lazy_valid_generation_admits_only_the_selected_model() {
    let tree = Tree::new();
    let (core, _seen) = atelier_lazy(
        &tree,
        "qompass",
        Behavior::default(),
        StartMode::Normal,
        FakeGpu::default(),
    );
    let result = core
        .txt2img(txt_request())
        .await
        .expect("valid generation on a lazy core");
    assert_eq!(result.model, "iris");
    let admission = core.admission_checked("iris").expect("computed");
    assert!(admission.admitted);
    // The unselected model was never hashed.
    assert!(core.admission_checked("wai").is_none());
    let status = core.status().await;
    assert_eq!(status["admitted_models"], json!(["iris"]));
}
