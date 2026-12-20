//! lumen-sprite-motion: the SFW host adapter between lumen and the
//! shared `sprite-motion-core`.
//!
//! Thin wiring only, per the adaptation design §1: lumen project/asset
//! registry entries for sprite-motion assets, and the SFW workflow
//! entry points (freeze a candidate clip, admit it to a project,
//! register it on the meister spine). All motion semantics live in
//! the one shared core implementation; this crate holds no sampler,
//! no FK, and no export logic of its own.
//!
//! Lane law: this adapter admits **SFW-labelled** assets only. An
//! NSFW-labelled registration is refused here by name; NSFW sprite
//! assets live in the torogao-side adapter.
#![forbid(unsafe_code)]

use sprite_motion_core::frozen::{self, FrozenClip};
use sprite_motion_core::pose::Clip;
use sprite_motion_core::registration::{ContentLabel, Registration};
use sprite_motion_core::{CoreError, CoreResult};

/// A lumen project-side asset record for one admitted frozen clip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LumenSpriteAsset {
    /// Character the clip belongs to.
    pub character_id: String,
    /// Clip name from the frozen spec.
    pub clip_name: String,
    /// `sprite-motion/1` spec hash of the frozen clip.
    pub spec_hash: String,
    /// Frame count in the frozen window.
    pub frames: usize,
}

/// A lumen project: the sprite-motion assets admitted to it, in
/// admission order.
#[derive(Debug, Default)]
pub struct LumenProject {
    assets: Vec<LumenSpriteAsset>,
}

impl LumenProject {
    /// An empty project.
    #[must_use]
    pub fn new() -> Self {
        LumenProject { assets: Vec::new() }
    }

    /// The admitted assets, in admission order.
    #[must_use]
    pub fn assets(&self) -> &[LumenSpriteAsset] {
        &self.assets
    }

    /// Workflow entry point: freeze a candidate clip and admit it.
    /// Freezing is the core's named-refusal path; a candidate that
    /// fails an invariant is refused here unchanged.
    pub fn freeze_and_admit(&mut self, character_id: &str, clip: &Clip) -> CoreResult<String> {
        let frozen_clip = frozen::freeze_clip(clip)?;
        self.admit(character_id, &frozen_clip)
    }

    /// Admit an already-frozen clip. The clip is re-validated by a
    /// round trip through its canonical document form before it is
    /// recorded, so a hand-assembled `FrozenClip` that the frozen
    /// form itself would refuse is refused here too.
    pub fn admit(&mut self, character_id: &str, clip: &FrozenClip) -> CoreResult<String> {
        if character_id.trim().is_empty() {
            return Err(CoreError::Shape(
                "lumen adapter: character_id is empty".into(),
            ));
        }
        let reparsed = frozen::frozen_from_value(&frozen::frozen_document_value(clip))?;
        if reparsed != *clip {
            return Err(CoreError::Freeze(
                "lumen adapter: frozen clip does not survive its canonical round trip".into(),
            ));
        }
        let spec_hash = frozen::frozen_hash(clip);
        if self.assets.iter().any(|a| a.spec_hash == spec_hash) {
            return Err(CoreError::Shape(format!(
                "lumen adapter: clip already admitted under hash {spec_hash}"
            )));
        }
        self.assets.push(LumenSpriteAsset {
            character_id: character_id.to_string(),
            clip_name: clip.name.clone(),
            spec_hash: spec_hash.clone(),
            frames: clip.end - clip.start,
        });
        Ok(spec_hash)
    }

    /// Build the meister-spine registration for one character from
    /// this project's admitted assets. SFW only: this adapter's
    /// entries are SFW by construction.
    pub fn registration(
        &self,
        character_id: &str,
        rig_hash: &str,
        art_hashes: Vec<String>,
        provenance: &str,
    ) -> CoreResult<Registration> {
        let clips: Vec<String> = self
            .assets
            .iter()
            .filter(|a| a.character_id == character_id)
            .map(|a| a.spec_hash.clone())
            .collect();
        Registration::new(
            character_id,
            rig_hash,
            art_hashes,
            clips,
            ContentLabel::Sfw,
            provenance,
        )
    }
}

/// Refuse an NSFW-labelled registration at the lumen boundary.
/// Exists so the refusal is a named, tested behaviour of the SFW
/// adapter rather than an accident of call order.
pub fn check_label_for_lumen(label: ContentLabel) -> CoreResult<()> {
    match label {
        ContentLabel::Sfw => Ok(()),
        ContentLabel::Nsfw => Err(CoreError::Shape(
            "lumen adapter: NSFW-labelled sprite assets belong in the torogao-side registry".into(),
        )),
    }
}
