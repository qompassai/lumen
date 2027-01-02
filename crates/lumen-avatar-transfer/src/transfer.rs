//! The transfer pipeline (SPEC §1–§9), in the specification's
//! order: match, remove extras, add missing, copy transforms /
//! active state / components, copy renderer data and blendshape
//! weights, remap references, adapt animation controllers.
//! Implemented in-tree from the specification.

use std::collections::{HashMap, HashSet};

use crate::humanoid::{ScaleDiagnosis, armature_scale_diagnosis};
use crate::matching::{Matches, build_matches, invert};
use crate::model::{
    Assets, Avatar, Clip, ClipId, CompKind, Component, Controller, ControllerId, FieldValue,
    MeshOrigin, Motion, Node, NodeId, Ref, StateMachine,
};

#[derive(Clone, Debug)]
pub struct Options {
    pub copy_transforms: bool,
    pub add_extra_objects: bool,
    pub remove_extra_objects: bool,
    pub copy_components: bool,
    pub copy_active_state: bool,
    pub copy_materials: bool,
    pub copy_blendshapes: bool,
    /// Safe mode: count broken components instead of removing them.
    pub copy_missing_components: bool,
    pub remove_extra_components: bool,
    /// Asset folder the adapted animation assets are written under.
    pub save_folder: String,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            copy_transforms: true,
            add_extra_objects: true,
            remove_extra_objects: true,
            copy_components: true,
            copy_active_state: true,
            copy_materials: true,
            copy_blendshapes: true,
            copy_missing_components: false,
            remove_extra_components: false,
            save_folder: "Assets".to_string(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TransferReport {
    pub transforms_copied: usize,
    pub components_copied: usize,
    pub components_removed: usize,
    pub renderers_updated: usize,
    pub blendshape_weights_copied: usize,
    pub missing_removed: usize,
    pub missing_counted: usize,
    pub created_nodes: Vec<String>,
    pub deleted_nodes: Vec<String>,
    pub produced_assets: Vec<String>,
    pub scale_diagnosis: Option<ScaleDiagnosis>,
}

/// A copied component, identified stably (node, kind, occurrence
/// among non-missing components of that kind on the node) so later
/// removals cannot stale the handle. `created` distinguishes a
/// component cloned wholesale onto the target (all its references
/// are source-space) from one whose values were pasted into an
/// existing target component (its bindings are the target's own;
/// only its plain fields are source-space). Reference remapping
/// depends on the distinction.
#[derive(Clone, Debug)]
struct CopiedRef {
    node: NodeId,
    kind: CompKind,
    occurrence: usize,
    created: bool,
}

pub fn transfer(
    source: &Avatar,
    target: &mut Avatar,
    assets: &mut Assets,
    options: &Options,
) -> TransferReport {
    let mut report = TransferReport {
        scale_diagnosis: armature_scale_diagnosis(source, target),
        ..TransferReport::default()
    };

    let mut matches = build_matches(source, target);

    if options.remove_extra_objects {
        report.deleted_nodes = remove_extra_objects(target, &matches);
        matches = build_matches(source, target);
    }

    let mut created: HashSet<NodeId> = HashSet::new();
    if options.add_extra_objects {
        created = add_missing_objects(source, target, &mut matches);
        for &id in &created {
            report.created_nodes.push(target.path_of(id));
        }
        report.created_nodes.sort();
    }

    let (target_order, _) = target.path_map();
    let mut copied: Vec<CopiedRef> = Vec::new();

    // Main pass.
    for (_, target_id) in &target_order {
        let target_id = *target_id;
        if options.copy_components && !options.copy_missing_components {
            report.missing_removed += remove_missing_components(target, target_id);
        }
        let Some(&source_id) = matches.get(&target_id) else {
            continue;
        };
        let is_root = target_id == target.root;
        if options.copy_transforms {
            let (sp, sr, ss) = {
                let s = source.node(source_id);
                (s.position, s.rotation, s.scale)
            };
            let t = target.node_mut(target_id);
            if is_root {
                t.scale = ss;
            } else {
                t.position = sp;
                t.rotation = sr;
                t.scale = ss;
            }
            report.transforms_copied += 1;
        }
        if options.copy_active_state {
            let active = source.node(source_id).active;
            target.node_mut(target_id).active = active;
        }
        if options.copy_components {
            let ctx = CopyCtx {
                source,
                assets: &*assets,
                source_id,
                target_id,
                remove_extra: options.remove_extra_components,
                is_created_node: created.contains(&target_id),
            };
            let (n_copied, n_removed) = copy_components_at(target, &ctx, &mut copied);
            report.components_copied += n_copied;
            report.components_removed += n_removed;
        }
    }

    if options.copy_components && options.copy_missing_components {
        for (_, target_id) in &target_order {
            report.missing_counted += count_missing_components(target, *target_id);
        }
    }

    // Renderer / blendshape pass.
    for (_, target_id) in &target_order {
        let target_id = *target_id;
        let Some(&source_id) = matches.get(&target_id) else {
            continue;
        };
        if options.copy_materials && copy_renderer_data(source, target, source_id, target_id) {
            report.renderers_updated += 1;
        }
        if options.copy_blendshapes {
            report.blendshape_weights_copied +=
                copy_blendshape_weights(source, target, assets, source_id, target_id);
        }
    }

    if options.copy_components {
        remap_copied_references(source, target, &copied, &matches);
        let produced = adapt_copied_controllers(source, target, assets, &copied, &matches, options);
        report.produced_assets = produced;
    }

    report
}

// ---------------------------------------------------------------------
// Structural reconciliation (SPEC §3)
// ---------------------------------------------------------------------

/// Nodes named by any skinned renderer's root bone or bone list,
/// plus their ancestors up to and including the root.
fn collect_rig_protected(avatar: &Avatar) -> HashSet<NodeId> {
    let mut protected: HashSet<NodeId> = HashSet::new();
    for slot in &avatar.nodes {
        let Some(node) = slot else { continue };
        for comp in &node.components {
            if comp.kind != CompKind::SkinnedMeshRenderer {
                continue;
            }
            let mut seeds: Vec<NodeId> = comp.bones.clone();
            if let Some(root_bone) = comp.root_bone {
                seeds.push(root_bone);
            }
            for seed in seeds {
                let mut current = Some(seed);
                while let Some(id) = current {
                    if !avatar.is_live(id) {
                        break;
                    }
                    protected.insert(id);
                    if id == avatar.root {
                        break;
                    }
                    current = avatar.node(id).parent;
                }
            }
        }
    }
    protected
}

/// Delete unmatched, unprotected, non-root target nodes. Only the
/// roots of extra subtrees are named (and deleted); deleting a
/// subtree root deletes the subtree. Returns the deleted roots'
/// paths, sorted.
fn remove_extra_objects(target: &mut Avatar, matches: &Matches) -> Vec<String> {
    let protected = collect_rig_protected(target);
    let (order, _) = target.path_map();
    let path_of: HashMap<NodeId, String> = order.iter().map(|(p, id)| (*id, p.clone())).collect();
    let is_extra = |id: NodeId| -> bool {
        id != target.root && !matches.contains_key(&id) && !protected.contains(&id)
    };
    let mut roots: Vec<NodeId> = Vec::new();
    for (_, id) in &order {
        if !is_extra(*id) {
            continue;
        }
        let parent_is_extra = target
            .node(*id)
            .parent
            .map(|p| p != target.root && is_extra(p))
            .unwrap_or(false);
        if !parent_is_extra {
            roots.push(*id);
        }
    }
    let mut deleted: Vec<String> = roots.iter().map(|id| path_of[id].clone()).collect();
    deleted.sort();
    for id in roots {
        target.delete_subtree(id);
    }
    deleted
}

/// Walk unmatched source nodes in increasing path depth; a node
/// whose parent is matched is created under the matched parent,
/// carrying name and local transform and no components, and is
/// registered as matched. Returns the created target ids.
fn add_missing_objects(
    source: &Avatar,
    target: &mut Avatar,
    matches: &mut Matches,
) -> HashSet<NodeId> {
    let mut inverse = invert(matches);
    let (source_order, _) = source.path_map();
    let mut by_depth: Vec<&(String, NodeId)> = source_order.iter().collect();
    by_depth.sort_by_key(|(path, _)| path.matches('/').count() + usize::from(!path.is_empty()));
    let mut created: HashSet<NodeId> = HashSet::new();
    for (_, source_id) in by_depth {
        let source_id = *source_id;
        if inverse.contains_key(&source_id) {
            continue;
        }
        let Some(parent) = source.node(source_id).parent else {
            continue;
        };
        let Some(&target_parent) = inverse.get(&parent) else {
            continue;
        };
        let s = source.node(source_id);
        let mut node = Node::new(&s.name);
        node.position = s.position;
        node.rotation = s.rotation;
        node.scale = s.scale;
        let new_id = target.add_node(target_parent, node);
        matches.insert(new_id, source_id);
        inverse.insert(source_id, new_id);
        created.insert(new_id);
    }
    created
}

// ---------------------------------------------------------------------
// Missing (broken) components (SPEC §5)
// ---------------------------------------------------------------------

fn remove_missing_components(target: &mut Avatar, node_id: NodeId) -> usize {
    let node = target.node_mut(node_id);
    let before = node.components.len();
    node.components.retain(|c| !c.missing);
    before - node.components.len()
}

fn count_missing_components(target: &Avatar, node_id: NodeId) -> usize {
    target
        .node(node_id)
        .components
        .iter()
        .filter(|c| c.missing)
        .count()
}

// ---------------------------------------------------------------------
// Component copy (SPEC §6)
// ---------------------------------------------------------------------

struct CopyCtx<'a> {
    source: &'a Avatar,
    assets: &'a Assets,
    source_id: NodeId,
    target_id: NodeId,
    remove_extra: bool,
    is_created_node: bool,
}

/// Non-missing components of one kind on a node, in list order.
fn occurrences<'a>(node: &'a crate::model::Node, kind: &CompKind) -> Vec<&'a Component> {
    node.components
        .iter()
        .filter(|c| !c.missing && c.kind == *kind)
        .collect()
}

fn copy_components_at(
    target: &mut Avatar,
    ctx: &CopyCtx<'_>,
    copied: &mut Vec<CopiedRef>,
) -> (usize, usize) {
    let source_node = ctx.source.node(ctx.source_id);
    // Does any source geometry component on this node reference the
    // source base's own mesh library?
    let src_geo = source_node.components.iter().any(|c| {
        c.kind.is_geometry()
            && !c.missing
            && c.mesh
                .and_then(|m| ctx.assets.meshes.get(m))
                .map(|mesh| mesh.origin == MeshOrigin::SourceBase)
                .unwrap_or(false)
    });

    // Kinds in first-appearance order on the source node.
    let mut kinds: Vec<CompKind> = Vec::new();
    for comp in &source_node.components {
        if !comp.missing && !kinds.contains(&comp.kind) {
            kinds.push(comp.kind.clone());
        }
    }

    let mut n_copied = 0usize;
    let mut n_removed = 0usize;

    for kind in &kinds {
        let source_comps = occurrences(source_node, kind);
        let target_count = occurrences(target.node(ctx.target_id), kind).len();
        for (i, source_comp) in source_comps.iter().enumerate() {
            if i < target_count {
                // Pair exists: copy values, preserve target bindings.
                let target_node = target.node_mut(ctx.target_id);
                let mut slot_index: Option<usize> = None;
                let mut seen = 0usize;
                for (idx, comp) in target_node.components.iter().enumerate() {
                    if !comp.missing && comp.kind == *kind {
                        if seen == i {
                            slot_index = Some(idx);
                            break;
                        }
                        seen += 1;
                    }
                }
                let slot = slot_index.expect("occurrence counted above");
                let preserved = {
                    let t = &target_node.components[slot];
                    (
                        t.mesh,
                        t.root_bone,
                        t.bones.clone(),
                        t.blend_weights.clone(),
                        t.materials.clone(),
                        t.avatar_asset,
                    )
                };
                let mut new_comp = (*source_comp).clone();
                new_comp.mesh = preserved.0;
                new_comp.root_bone = preserved.1;
                new_comp.bones = preserved.2;
                new_comp.blend_weights = preserved.3;
                new_comp.materials = preserved.4;
                new_comp.avatar_asset = preserved.5;
                target_node.components[slot] = new_comp;
                copied.push(CopiedRef {
                    node: ctx.target_id,
                    kind: kind.clone(),
                    occurrence: i,
                    created: false,
                });
                n_copied += 1;
            } else {
                // No pair: create, subject to the geometry rules.
                let is_geometry = kind.is_geometry();
                if is_geometry && !(ctx.is_created_node && !src_geo) {
                    continue;
                }
                let occurrence = occurrences(target.node(ctx.target_id), kind).len();
                target
                    .node_mut(ctx.target_id)
                    .components
                    .push((*source_comp).clone());
                copied.push(CopiedRef {
                    node: ctx.target_id,
                    kind: kind.clone(),
                    occurrence,
                    created: true,
                });
                n_copied += 1;
            }
        }

        if ctx.remove_extra && !kind.is_geometry() {
            // Remove target occurrences beyond the source's count.
            loop {
                let count = occurrences(target.node(ctx.target_id), kind).len();
                if count <= source_comps.len() {
                    break;
                }
                let node = target.node_mut(ctx.target_id);
                let mut last: Option<usize> = None;
                for (idx, comp) in node.components.iter().enumerate() {
                    if !comp.missing && comp.kind == *kind {
                        last = Some(idx);
                    }
                }
                let Some(idx) = last else { break };
                node.components.remove(idx);
                n_removed += 1;
            }
        }
    }

    (n_copied, n_removed)
}

// ---------------------------------------------------------------------
// Renderer data and blendshape weights (SPEC §7)
// ---------------------------------------------------------------------

fn first_renderer(node: &crate::model::Node) -> Option<usize> {
    node.components
        .iter()
        .position(|c| !c.missing && c.kind.is_renderer())
}

fn copy_renderer_data(
    source: &Avatar,
    target: &mut Avatar,
    source_id: NodeId,
    target_id: NodeId,
) -> bool {
    let Some(s_idx) = first_renderer(source.node(source_id)) else {
        return false;
    };
    let Some(t_idx) = first_renderer(target.node(target_id)) else {
        return false;
    };
    let materials = source.node(source_id).components[s_idx].materials.clone();
    target.node_mut(target_id).components[t_idx].materials = materials;
    true
}

fn copy_blendshape_weights(
    source: &Avatar,
    target: &mut Avatar,
    assets: &Assets,
    source_id: NodeId,
    target_id: NodeId,
) -> usize {
    let Some(s_idx) = first_renderer(source.node(source_id)) else {
        return 0;
    };
    let Some(t_idx) = first_renderer(target.node(target_id)) else {
        return 0;
    };
    let s_comp = &source.node(source_id).components[s_idx];
    let Some(s_mesh_id) = s_comp.mesh else {
        return 0;
    };
    let Some(t_mesh_id) = target.node(target_id).components[t_idx].mesh else {
        return 0;
    };
    let (Some(s_mesh), Some(t_mesh)) = (assets.meshes.get(s_mesh_id), assets.meshes.get(t_mesh_id))
    else {
        return 0;
    };
    let s_weights = s_comp.blend_weights.clone();
    let t_node = target.node_mut(target_id);
    let t_comp = &mut t_node.components[t_idx];
    if t_comp.blend_weights.len() < t_mesh.blendshapes.len() {
        t_comp.blend_weights.resize(t_mesh.blendshapes.len(), 0.0);
    }
    let mut count = 0usize;
    for (name, &weight) in s_mesh.blendshapes.iter().zip(s_weights.iter()) {
        if let Some(t_pos) = t_mesh.blendshape_index(name) {
            t_comp.blend_weights[t_pos] = weight;
            count += 1;
        }
    }
    count
}

// ---------------------------------------------------------------------
// Reference remapping (SPEC §8)
// ---------------------------------------------------------------------

/// Locate the component a CopiedRef names: the occurrence-th
/// non-missing component of its kind on the node.
fn locate_copied(target: &Avatar, copied_ref: &CopiedRef) -> Option<usize> {
    let node = target.node(copied_ref.node);
    let mut seen = 0usize;
    for (idx, comp) in node.components.iter().enumerate() {
        if !comp.missing && comp.kind == copied_ref.kind {
            if seen == copied_ref.occurrence {
                return Some(idx);
            }
            seen += 1;
        }
    }
    None
}

fn remap_ref(r: &Ref, source: &Avatar, inverse: &HashMap<NodeId, NodeId>, target: &Avatar) -> Ref {
    match r {
        Ref::Node(src_node) => match inverse.get(src_node) {
            Some(&t) => Ref::Node(t),
            None => r.clone(),
        },
        Ref::Component { node, index } => {
            let Some(&target_node) = inverse.get(node) else {
                return r.clone();
            };
            let Some(src_node_obj) = source.nodes.get(*node).and_then(|n| n.as_ref()) else {
                return r.clone();
            };
            let Some(src_comp) = src_node_obj.components.get(*index) else {
                return r.clone();
            };
            let kind = src_comp.kind.clone();
            // Occurrence of the referenced component among its kind
            // on the source node.
            let occurrence = src_node_obj
                .components
                .iter()
                .take(*index)
                .filter(|c| c.kind == kind)
                .count();
            let t_node = target.node(target_node);
            let mut by_kind: Vec<usize> = t_node
                .components
                .iter()
                .enumerate()
                .filter(|(_, c)| !c.missing && c.kind == kind)
                .map(|(idx, _)| idx)
                .collect();
            if by_kind.is_empty() {
                return r.clone();
            }
            let chosen = if occurrence < by_kind.len() {
                by_kind[occurrence]
            } else {
                by_kind.remove(0)
            };
            Ref::Component {
                node: target_node,
                index: chosen,
            }
        }
        Ref::Controller(_) | Ref::Asset(_) => r.clone(),
    }
}

fn remap_copied_references(
    source: &Avatar,
    target: &mut Avatar,
    copied: &[CopiedRef],
    matches: &Matches,
) {
    let inverse = invert(matches);
    for copied_ref in copied {
        let Some(slot) = locate_copied(target, copied_ref) else {
            continue;
        };
        let node_id = copied_ref.node;
        // Plain fields: remapped on every copied component.
        let fields = target.node(node_id).components[slot].fields.clone();
        let new_fields: Vec<(String, FieldValue)> = fields
            .into_iter()
            .map(|(name, value)| {
                let value = match value {
                    FieldValue::Ref(r) => FieldValue::Ref(remap_ref(&r, source, &inverse, target)),
                    FieldValue::RefList(list) => FieldValue::RefList(
                        list.iter()
                            .map(|r| remap_ref(r, source, &inverse, target))
                            .collect(),
                    ),
                    other => other,
                };
                (name, value)
            })
            .collect();
        target.node_mut(node_id).components[slot].fields = new_fields;
        // Binding slots: remapped only on created components.
        if copied_ref.created {
            let comp = &mut target.node_mut(node_id).components[slot];
            if let Some(rb) = comp.root_bone
                && let Some(&t) = inverse.get(&rb)
            {
                comp.root_bone = Some(t);
            }
            for bone in &mut comp.bones {
                if let Some(&t) = inverse.get(bone) {
                    *bone = t;
                }
            }
        }
    }
}

// ---------------------------------------------------------------------
// Animation controller adaptation (SPEC §9)
// ---------------------------------------------------------------------

struct ControllerAdapter {
    path_remap: HashMap<String, String>,
    folder: String,
    produced: Vec<String>,
    controller_cache: HashMap<ControllerId, ControllerId>,
    clip_cache: HashMap<ClipId, ClipId>,
}

impl ControllerAdapter {
    fn clone_clip(&mut self, assets: &mut Assets, id: ClipId) -> ClipId {
        if let Some(&cached) = self.clip_cache.get(&id) {
            return cached;
        }
        let original = assets.clips[id].clone();
        let mut bindings = Vec::with_capacity(original.bindings.len());
        for binding in &original.bindings {
            let mut b = binding.clone();
            if let Some(new_path) = self.path_remap.get(&binding.path)
                && *new_path != binding.path
            {
                b.path = new_path.clone();
            }
            bindings.push(b);
        }
        let cloned = Clip {
            name: format!("{}_ADT", original.name),
            bindings,
        };
        let new_id = assets.add_clip(cloned);
        self.clip_cache.insert(id, new_id);
        self.produced.push(format!(
            "{}/{}.anim",
            self.folder, assets.clips[new_id].name
        ));
        new_id
    }

    fn remap_motion(&mut self, assets: &mut Assets, motion: &Motion) -> Motion {
        match motion {
            Motion::None => Motion::None,
            Motion::Clip(id) => Motion::Clip(self.clone_clip(assets, *id)),
            Motion::BlendTree(children) => {
                let remapped: Vec<Motion> = children
                    .iter()
                    .map(|m| self.remap_motion(assets, m))
                    .collect();
                Motion::BlendTree(remapped)
            }
        }
    }

    fn remap_state_machine(&mut self, assets: &mut Assets, sm: &StateMachine) -> StateMachine {
        StateMachine {
            states: sm
                .states
                .iter()
                .map(|s| crate::model::State {
                    name: s.name.clone(),
                    motion: self.remap_motion(assets, &s.motion),
                })
                .collect(),
            children: sm
                .children
                .iter()
                .map(|c| self.remap_state_machine(assets, c))
                .collect(),
        }
    }

    fn clone_controller(&mut self, assets: &mut Assets, id: ControllerId) -> ControllerId {
        if let Some(&cached) = self.controller_cache.get(&id) {
            return cached;
        }
        let original = assets.controllers[id].clone();
        if !original.has_asset {
            self.controller_cache.insert(id, id);
            return id;
        }
        let new_id = if let Some(base) = original.override_base {
            let new_base = self.clone_controller(assets, base);
            let mut overrides = Vec::with_capacity(original.overrides.len());
            for (base_clip, replacement) in &original.overrides {
                let new_key = self.clone_clip(assets, *base_clip);
                let new_value = replacement.map(|c| self.clone_clip(assets, c));
                overrides.push((new_key, new_value));
            }
            let mut rebuilt = Controller::new(&format!("{}_ADT", original.name));
            rebuilt.override_base = Some(new_base);
            rebuilt.overrides = overrides;
            assets.add_controller(rebuilt)
        } else {
            let mut cloned = original.clone();
            cloned.name = format!("{}_ADT", original.name);
            cloned.layers = original
                .layers
                .iter()
                .map(|layer| crate::model::Layer {
                    state_machine: self.remap_state_machine(assets, &layer.state_machine),
                })
                .collect();
            assets.add_controller(cloned)
        };
        self.controller_cache.insert(id, new_id);
        self.produced.push(format!(
            "{}/{}.controller",
            self.folder, assets.controllers[new_id].name
        ));
        new_id
    }
}

fn adapt_copied_controllers(
    source: &Avatar,
    target: &mut Avatar,
    assets: &mut Assets,
    copied: &[CopiedRef],
    matches: &Matches,
    options: &Options,
) -> Vec<String> {
    // Path remap: source path -> matched target node's path.
    let mut path_remap: HashMap<String, String> = HashMap::new();
    for (&target_id, &source_id) in matches {
        path_remap.insert(source.path_of(source_id), target.path_of(target_id));
    }
    if path_remap.iter().all(|(k, v)| k == v) {
        return Vec::new();
    }
    let folder = format!(
        "{}/AvatarDataTransfer/{}",
        options.save_folder.trim_end_matches('/'),
        target.node(target.root).name
    );
    // Collect (node, component index, controller) slots first.
    let mut slots: Vec<(NodeId, usize, ControllerId)> = Vec::new();
    for copied_ref in copied {
        if let Some(slot) = locate_copied(target, copied_ref)
            && let Some(controller) = target.node(copied_ref.node).components[slot].controller
        {
            slots.push((copied_ref.node, slot, controller));
        }
    }
    let mut adapter = ControllerAdapter {
        path_remap,
        folder,
        produced: Vec::new(),
        controller_cache: HashMap::new(),
        clip_cache: HashMap::new(),
    };
    for (node_id, slot, controller) in slots {
        let new_id = adapter.clone_controller(assets, controller);
        target.node_mut(node_id).components[slot].controller = Some(new_id);
    }
    adapter.produced
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Mesh;

    fn smr(mesh: usize, root_bone: usize, bones: &[usize]) -> Component {
        let mut c = Component::new(CompKind::SkinnedMeshRenderer);
        c.mesh = Some(mesh);
        c.root_bone = Some(root_bone);
        c.bones = bones.to_vec();
        c
    }

    #[test]
    fn missing_components_removed_unless_safe_mode() {
        let mut assets = Assets::new();
        let m = assets.add_mesh(Mesh::new("M", MeshOrigin::External(1), &[]));
        let mut source = Avatar::new("S", "S");
        let s_root = source.root;
        let s_head = source.add_node(s_root, Node::new("Head"));
        source.node_mut(s_head).components.push(smr(m, s_root, &[]));
        let mut target = Avatar::new("T", "T");
        let t_root = target.root;
        let t_head = target.add_node(t_root, Node::new("Head"));
        target.node_mut(t_head).components.push(smr(m, t_root, &[]));
        let mut broken = Component::generic("Broken");
        broken.missing = true;
        target.node_mut(t_head).components.push(broken);

        let mut t2 = target.clone();
        let report = transfer(&source, &mut t2, &mut assets, &Options::default());
        assert_eq!(report.missing_removed, 1);
        assert_eq!(t2.node(t_head).components.len(), 1);

        let opts = Options {
            copy_missing_components: true,
            ..Options::default()
        };
        let report = transfer(&source, &mut target, &mut assets, &opts);
        assert_eq!(report.missing_removed, 0);
        assert_eq!(report.missing_counted, 1);
        assert_eq!(target.node(t_head).components.len(), 2);
    }

    #[test]
    fn geometry_created_only_on_created_nodes_with_external_mesh() {
        // Source has an extra node "Prop" (child of root) carrying a
        // MeshRenderer over an external mesh, and a "Body" node whose
        // renderer the target already has. The target lacks "Prop".
        let mut assets = Assets::new();
        let external = assets.add_mesh(Mesh::new("Ext", MeshOrigin::External(7), &[]));
        let base = assets.add_mesh(Mesh::new("Base", MeshOrigin::SourceBase, &[]));

        let mut source = Avatar::new("S", "S");
        let s_root = source.root;
        let prop = source.add_node(s_root, Node::new("Prop"));
        let mut mr = Component::new(CompKind::MeshRenderer);
        mr.mesh = Some(external);
        source.node_mut(prop).components.push(mr);
        let body = source.add_node(s_root, Node::new("Body"));
        source
            .node_mut(body)
            .components
            .push(smr(base, s_root, &[]));
        // A second geometry kind on Body with no target pair: never
        // created on a pre-existing node.
        let mut collider = Component::new(CompKind::MeshCollider);
        collider.mesh = Some(external);
        source.node_mut(body).components.push(collider);

        let mut target = Avatar::new("T", "T");
        let t_root = target.root;
        let t_body = target.add_node(t_root, Node::new("Body"));
        target
            .node_mut(t_body)
            .components
            .push(smr(base, t_root, &[]));

        let report = transfer(&source, &mut target, &mut assets, &Options::default());
        assert!(report.created_nodes.contains(&"Prop".to_string()));
        let (_, t_idx) = target.path_map();
        let prop_t = target.node(t_idx["Prop"]);
        assert_eq!(
            prop_t.components.len(),
            1,
            "external geometry created on created node"
        );
        let body_t = target.node(t_idx["Body"]);
        assert_eq!(
            body_t.components.len(),
            1,
            "geometry never created on pre-existing node"
        );
    }

    #[test]
    fn reference_remap_uses_kind_and_occurrence() {
        let mut assets = Assets::new();
        let mut source = Avatar::new("S", "S");
        let s_head = source.add_node(source.root, Node::new("Head"));
        let mut driver = Component::generic("Driver");
        driver
            .fields
            .push(("self".into(), FieldValue::Ref(Ref::Node(s_head))));
        source.node_mut(s_head).components.push(driver);
        let mut target = Avatar::new("T", "T");
        let t_head = target.add_node(target.root, Node::new("Head"));
        target
            .node_mut(t_head)
            .components
            .push(Component::generic("Driver"));
        transfer(&source, &mut target, &mut assets, &Options::default());
        let comp = &target.node(t_head).components[0];
        assert_eq!(
            comp.get_field("self"),
            Some(&FieldValue::Ref(Ref::Node(t_head))),
            "node reference rewritten into the target tree"
        );
    }
}
