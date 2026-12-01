//! Command builders: associated constructors that capture
//! before-values from the document, so callers (the Slint
//! surface, automation, tests) name the edit they want and
//! the builder assembles the data-carrying command the
//! stack executes. A builder refuses — naming the missing
//! element — when its target does not exist.

use crate::EditorError;
use lumen_rig_core::{Deformer, Mesh, Parameter, Part, Particle, PhysicsGroup, Texture};

use crate::{Command, Document, missing};

/// Finds an element's index by id, or refuses by name.
fn position_of<T>(
    items: &[T],
    id: &str,
    id_of: impl Fn(&T) -> &str,
    code: &'static str,
    what: &str,
) -> Result<usize, EditorError> {
    items
        .iter()
        .position(|item| id_of(item) == id)
        .ok_or_else(|| missing(code, what, id))
}

impl Command {
    /// Builds the remove-parameter command for `id`,
    /// capturing the parameter and its index.
    ///
    /// # Errors
    /// Returns `missing_parameter` when `id` is absent.
    pub fn remove_parameter(doc: &Document, id: &str) -> Result<Command, EditorError> {
        let index = position_of(
            &doc.parameters,
            id,
            Parameter::id,
            "missing_parameter",
            "parameter",
        )?;
        Ok(Command::RemoveParameter {
            parameter: doc.parameters[index].clone(),
            index,
        })
    }

    /// Builds the replace-parameter command for `id`,
    /// capturing the current parameter as the before-value.
    ///
    /// # Errors
    /// Returns `missing_parameter` when `id` is absent.
    pub fn replace_parameter(
        doc: &Document,
        id: &str,
        after: Parameter,
    ) -> Result<Command, EditorError> {
        let Some(found) = doc.parameters.iter().find(|p| p.id() == id) else {
            return Err(missing("missing_parameter", "parameter", id));
        };
        Ok(Command::ReplaceParameter {
            id: id.to_string(),
            before: found.clone(),
            after,
        })
    }

    /// Builds the remove-part command for `id`, capturing
    /// the part and its index.
    ///
    /// # Errors
    /// Returns `missing_part` when `id` is absent.
    pub fn remove_part(doc: &Document, id: &str) -> Result<Command, EditorError> {
        let index = position_of(&doc.parts, id, |p| p.id.as_str(), "missing_part", "part")?;
        Ok(Command::RemovePart {
            part: doc.parts[index].clone(),
            index,
        })
    }

    /// Builds the replace-part command for `id`, capturing
    /// the current part as the before-value.
    ///
    /// # Errors
    /// Returns `missing_part` when `id` is absent.
    pub fn replace_part(doc: &Document, id: &str, after: Part) -> Result<Command, EditorError> {
        let Some(found) = doc.parts.iter().find(|p| p.id == id) else {
            return Err(missing("missing_part", "part", id));
        };
        Ok(Command::ReplacePart {
            id: id.to_string(),
            before: found.clone(),
            after,
        })
    }

    /// Builds the remove-texture command for `id`, capturing
    /// the texture and its index.
    ///
    /// # Errors
    /// Returns `missing_texture` when `id` is absent.
    pub fn remove_texture(doc: &Document, id: &str) -> Result<Command, EditorError> {
        let index = position_of(
            &doc.textures,
            id,
            |t| t.id.as_str(),
            "missing_texture",
            "texture",
        )?;
        Ok(Command::RemoveTexture {
            texture: doc.textures[index].clone(),
            index,
        })
    }

    /// Builds the replace-texture command for `id`,
    /// capturing the current texture as the before-value.
    ///
    /// # Errors
    /// Returns `missing_texture` when `id` is absent.
    pub fn replace_texture(
        doc: &Document,
        id: &str,
        after: Texture,
    ) -> Result<Command, EditorError> {
        let Some(found) = doc.textures.iter().find(|t| t.id == id) else {
            return Err(missing("missing_texture", "texture", id));
        };
        Ok(Command::ReplaceTexture {
            id: id.to_string(),
            before: found.clone(),
            after,
        })
    }

    /// Builds the remove-deformer command for `id`,
    /// capturing the deformer and its index.
    ///
    /// # Errors
    /// Returns `missing_deformer` when `id` is absent.
    pub fn remove_deformer(doc: &Document, id: &str) -> Result<Command, EditorError> {
        let index = position_of(
            &doc.deformers,
            id,
            Deformer::id,
            "missing_deformer",
            "deformer",
        )?;
        Ok(Command::RemoveDeformer {
            deformer: doc.deformers[index].clone(),
            index,
        })
    }

    /// Builds the replace-deformer command for `id`,
    /// capturing the current deformer as the before-value.
    ///
    /// # Errors
    /// Returns `missing_deformer` when `id` is absent.
    pub fn replace_deformer(
        doc: &Document,
        id: &str,
        after: Deformer,
    ) -> Result<Command, EditorError> {
        let Some(found) = doc.deformers.iter().find(|d| d.id() == id) else {
            return Err(missing("missing_deformer", "deformer", id));
        };
        Ok(Command::ReplaceDeformer {
            id: id.to_string(),
            before: found.clone(),
            after,
        })
    }

    /// Builds the remove-mesh command for `id`, capturing
    /// the mesh and its index.
    ///
    /// # Errors
    /// Returns `missing_mesh` when `id` is absent.
    pub fn remove_mesh(doc: &Document, id: &str) -> Result<Command, EditorError> {
        let index = position_of(&doc.meshes, id, |m| m.id.as_str(), "missing_mesh", "mesh")?;
        Ok(Command::RemoveMesh {
            mesh: doc.meshes[index].clone(),
            index,
        })
    }

    /// Builds the replace-mesh command for `id`, capturing
    /// the current mesh as the before-value.
    ///
    /// # Errors
    /// Returns `missing_mesh` when `id` is absent.
    pub fn replace_mesh(doc: &Document, id: &str, after: Mesh) -> Result<Command, EditorError> {
        let Some(found) = doc.meshes.iter().find(|m| m.id == id) else {
            return Err(missing("missing_mesh", "mesh", id));
        };
        Ok(Command::ReplaceMesh {
            id: id.to_string(),
            before: found.clone(),
            after,
        })
    }

    /// Builds the set-mesh-vertex command, capturing the
    /// vertex's current position as the before-value.
    ///
    /// # Errors
    /// Returns `missing_mesh` or `index_out_of_range` when
    /// the mesh or vertex is absent.
    pub fn set_mesh_vertex(
        doc: &Document,
        mesh_id: &str,
        vertex_index: usize,
        after: [f32; 2],
    ) -> Result<Command, EditorError> {
        let Some(mesh) = doc.meshes.iter().find(|m| m.id == mesh_id) else {
            return Err(missing("missing_mesh", "mesh", mesh_id));
        };
        let Some(before) = mesh.vertices.get(vertex_index) else {
            return Err(crate::index_out_of_range(
                "vertex",
                vertex_index,
                mesh.vertices.len(),
            ));
        };
        Ok(Command::SetMeshVertex {
            mesh_id: mesh_id.to_string(),
            vertex_index,
            before: *before,
            after,
        })
    }

    /// Builds the remove-physics-group command for `id`,
    /// capturing the group and its index.
    ///
    /// # Errors
    /// Returns `missing_physics_group` when `id` is absent.
    pub fn remove_physics_group(doc: &Document, id: &str) -> Result<Command, EditorError> {
        let index = position_of(
            &doc.physics,
            id,
            |g| g.id.as_str(),
            "missing_physics_group",
            "physics group",
        )?;
        Ok(Command::RemovePhysicsGroup {
            group: doc.physics[index].clone(),
            index,
        })
    }

    /// Builds the replace-physics-group command for `id`,
    /// capturing the current group as the before-value.
    ///
    /// # Errors
    /// Returns `missing_physics_group` when `id` is absent.
    pub fn replace_physics_group(
        doc: &Document,
        id: &str,
        after: PhysicsGroup,
    ) -> Result<Command, EditorError> {
        let Some(found) = doc.physics.iter().find(|g| g.id == id) else {
            return Err(missing("missing_physics_group", "physics group", id));
        };
        Ok(Command::ReplacePhysicsGroup {
            id: id.to_string(),
            before: found.clone(),
            after,
        })
    }

    /// Builds the set-particle command, capturing the
    /// particle's current value as the before-value.
    ///
    /// # Errors
    /// Returns `missing_physics_group`, `missing_strand`, or
    /// `index_out_of_range`, naming the missing link.
    pub fn set_particle(
        doc: &Document,
        group_id: &str,
        strand_id: &str,
        particle_index: usize,
        after: Particle,
    ) -> Result<Command, EditorError> {
        let Some(group) = doc.physics.iter().find(|g| g.id == group_id) else {
            return Err(missing("missing_physics_group", "physics group", group_id));
        };
        let Some(strand) = group.strands.iter().find(|s| s.id == strand_id) else {
            return Err(missing("missing_strand", "strand", strand_id));
        };
        let Some(before) = strand.particles.get(particle_index) else {
            return Err(crate::index_out_of_range(
                "particle",
                particle_index,
                strand.particles.len(),
            ));
        };
        Ok(Command::SetParticle {
            group_id: group_id.to_string(),
            strand_id: strand_id.to_string(),
            particle_index,
            before: before.clone(),
            after,
        })
    }
}
