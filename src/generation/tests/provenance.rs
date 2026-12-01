//! `generation-record/1` gates (dual-usability rewrite #8):
//! every manifest carries the uniform provenance block, a
//! generation re-run from its record reproduces the artefact,
//! and a tampered record is refused by name.

use super::fixture::{Behavior, FakeGpu, StartMode, Tree, atelier, txt_request};
use crate::generation::provenance::{RECORD_FORMAT, reproducibility, verify_manifest};
use crate::generation::service::Txt2ImgRequest;

fn read_manifest(result: &crate::generation::service::GenerationResult) -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(&result.manifest_path).expect("manifest")).expect("json")
}

#[test]
fn reproducibility_classes_are_derived_from_the_backend() {
    let (class, residue) = reproducibility("comfyui");
    assert_eq!(class, "external_engine");
    assert!(residue.expect("residue").contains("ComfyUI"));
    // An unclassified backend gets no re-run claim at all.
    let (class, residue) = reproducibility("something-else");
    assert_eq!(class, "unclassified");
    assert!(residue.expect("residue").contains("no reproducibility"));
}

#[tokio::test]
async fn manifest_carries_the_uniform_provenance_block() {
    let tree = Tree::new();
    let (core, _seen) = atelier(
        &tree,
        "qompass",
        Behavior::default(),
        StartMode::Normal,
        FakeGpu::default(),
    );
    let result = core.txt2img(txt_request()).await.expect("generation");
    let manifest = read_manifest(&result);
    let provenance = &manifest["provenance"];
    // The four fields of record, mechanically censused.
    assert_eq!(provenance["record"], RECORD_FORMAT);
    assert_eq!(provenance["seat"], "lumen");
    assert_eq!(provenance["models"][0]["id"], "iris");
    assert_eq!(provenance["models"][0]["role"], "checkpoint");
    assert_eq!(provenance["models"][0]["sha256"], tree.checkpoint_sha256);
    assert_eq!(provenance["workflow"]["id"], "iris_txt2img");
    assert_eq!(
        provenance["workflow"]["sha256"],
        manifest["template"]["sha256"]
    );
    assert_eq!(provenance["seed"], manifest["parameters"]["seed"]);
    assert_eq!(provenance["parameters"], manifest["parameters"]);
    assert_eq!(provenance["artefacts"][0]["sha256"], result.output.sha256);
    assert_eq!(provenance["reproducibility"]["class"], "external_engine");
    assert!(
        provenance["reproducibility"]["residue"]
            .as_str()
            .expect("residue named")
            .contains("ComfyUI")
    );
    assert_eq!(provenance["origin_lane"], "qompass");
    assert_eq!(provenance["content_label"], "sfw");
    // And the block verifies against the admitted hash, the
    // template's own hash, and the output bytes on disk.
    verify_manifest(
        &manifest,
        &tree.checkpoint_sha256,
        manifest["template"]["sha256"]
            .as_str()
            .expect("template sha"),
    )
    .expect("manifest verifies");
}

#[tokio::test]
async fn rerun_from_the_record_reproduces_the_artefact() {
    let tree = Tree::new();
    let (core, _seen) = atelier(
        &tree,
        "qompass",
        Behavior::default(),
        StartMode::Normal,
        FakeGpu::default(),
    );
    let first = core.txt2img(txt_request()).await.expect("first run");
    let manifest = read_manifest(&first);
    let params = &manifest["provenance"]["parameters"];
    // The second run is built from the record alone: the model,
    // the seed and the full effective parameter set it carries.
    let rerun: Txt2ImgRequest = serde_json::from_value(serde_json::json!({
        "model": manifest["provenance"]["models"][0]["id"],
        "prompt": params["prompt"],
        "negative_prompt": params["negative_prompt"],
        "width": params["width"],
        "height": params["height"],
        "seed": params["seed"],
        "steps": params["steps"],
        "cfg": params["cfg"],
        "sampler_name": params["sampler_name"],
        "scheduler": params["scheduler"],
    }))
    .expect("record-driven request");
    let second = core.txt2img(rerun).await.expect("re-run");
    assert_eq!(second.output.sha256, first.output.sha256);
    let second_manifest = read_manifest(&second);
    assert_eq!(
        second_manifest["provenance"]["models"],
        manifest["provenance"]["models"]
    );
    assert_eq!(
        second_manifest["provenance"]["workflow"],
        manifest["provenance"]["workflow"]
    );
    assert_eq!(
        second_manifest["provenance"]["seed"],
        manifest["provenance"]["seed"]
    );
    assert_eq!(
        second_manifest["provenance"]["parameters"],
        manifest["provenance"]["parameters"]
    );
}

#[tokio::test]
async fn tampered_model_hash_is_refused_by_name() {
    let tree = Tree::new();
    let (core, _seen) = atelier(
        &tree,
        "qompass",
        Behavior::default(),
        StartMode::Normal,
        FakeGpu::default(),
    );
    let result = core.txt2img(txt_request()).await.expect("generation");
    let mut manifest = read_manifest(&result);
    let template_sha = manifest["template"]["sha256"]
        .as_str()
        .expect("template sha")
        .to_string();
    // Tamper with the provenance block's model hash only.
    manifest["provenance"]["models"][0]["sha256"] = serde_json::Value::String("0".repeat(64));
    let err = verify_manifest(&manifest, &tree.checkpoint_sha256, &template_sha)
        .expect_err("tampered record refused");
    assert!(
        err.contains("models[0].sha256"),
        "refusal names the field: {err}"
    );
    // Tamper with the manifest's own model hash instead.
    let mut manifest = read_manifest(&result);
    manifest["model"]["sha256"] = serde_json::Value::String("0".repeat(64));
    let err = verify_manifest(&manifest, &tree.checkpoint_sha256, &template_sha)
        .expect_err("tampered manifest refused");
    assert!(err.contains("sha256"), "refusal names the field: {err}");
}
