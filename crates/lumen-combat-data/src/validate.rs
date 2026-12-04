//! Binding validation: a record's references resolved against the
//! registries it will run with.
//!
//! Shape validation (in [`crate::attack::validate_shape`]) needs only
//! the record. Binding validation answers the dangling-reference
//! questions: does the bound clip exist, does the collider set exist
//! and contain every preset the windows name, does the state template
//! exist in the library. Every failure is a named refusal.

use std::collections::BTreeSet;

use crate::collider::ColliderSet;
use crate::error::CombatError;
use crate::model::AttackRecord;
use crate::templates::StateTemplateLibrary;

/// The registries a record binds against.
pub struct Registry<'a> {
    /// Known motion-clip/2 clip ids.
    pub clip_ids: &'a BTreeSet<String>,
    /// Known collider sets, by set id.
    pub collider_sets: &'a [ColliderSet],
    /// The state-template library in force.
    pub templates: &'a StateTemplateLibrary,
}

/// Validate every reference on `record` against `registry`.
/// # Errors
///
/// Returns a [`CombatError`] naming the first dangling reference.
pub fn validate_bindings(record: &AttackRecord, registry: &Registry) -> Result<(), CombatError> {
    if !registry.clip_ids.contains(&record.clip_ref) {
        return Err(CombatError::DanglingClipRef {
            clip_ref: record.clip_ref.clone(),
        });
    }
    let set = registry
        .collider_sets
        .iter()
        .find(|s| s.id == record.collider_set_ref)
        .ok_or_else(|| CombatError::DanglingColliderSetRef {
            collider_set_ref: record.collider_set_ref.clone(),
        })?;
    for window in &record.hit_windows {
        if set.preset(&window.hitbox_preset).is_none() {
            return Err(CombatError::DanglingHitboxPreset {
                preset: window.hitbox_preset.clone(),
                collider_set_ref: record.collider_set_ref.clone(),
            });
        }
    }
    if registry.templates.get(&record.state_template_ref).is_none() {
        return Err(CombatError::DanglingStateTemplateRef {
            state_template_ref: record.state_template_ref.clone(),
        });
    }
    Ok(())
}
