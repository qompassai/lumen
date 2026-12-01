//! lumen-composite-editor — the command-stack core of the
//! Slint schematic editor for `lumen-composite/1` graphs.
//!
//! Built under the estate editor command-stack standard
//! (EDITOR-COMMAND-STACK-STANDARD.md):
//!
//! - **All mutations flow through named commands.** The
//!   [`Document`] has no public mutation path except
//!   [`Command::execute`]; the Slint surface issues commands
//!   through [`Stack::execute`] exactly as scripted automation
//!   would. There is no back door.
//! - **Commands carry data, not closures** — targets,
//!   before-values, after-values — so the stack is inspectable
//!   and serialisable, and undo restores the exact prior state.
//! - **Parity (dual-usability doctrine):** the vocabulary covers
//!   every operation the format exposes — add/remove any of the
//!   ten ops with full parameters, connect/disconnect any edge,
//!   set the output node, and replace a node's op wholesale
//!   (which is how parameter edits exist: the op IS its
//!   parameter set, as plain data). Hand authoring is not a
//!   subset of code authoring.
//!
//! The document under edit is work-in-progress data and may be
//! structurally incomplete (a node added before its edges are
//! connected). [`Document::freeze`] is the gate: it builds the
//! validated [`lumen_composite::graph::Graph`] or refuses with
//! the composite crate's typed error.

#![forbid(unsafe_code)]

use std::fmt;

use lumen_composite::CompositeError;
use lumen_composite::graph::{Edge, Graph, Node, Op};
use serde::{Deserialize, Serialize};

/// A typed refusal from the editor core: a stable code plus a
/// human message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditorError {
    code: &'static str,
    message: String,
}

impl EditorError {
    /// Builds a refusal with a stable code.
    pub fn new(code: &'static str, message: impl Into<String>) -> EditorError {
        EditorError {
            code,
            message: message.into(),
        }
    }

    /// The stable machine-readable code.
    pub fn code(&self) -> &'static str {
        self.code
    }
}

impl fmt::Display for EditorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for EditorError {}

impl From<CompositeError> for EditorError {
    fn from(e: CompositeError) -> EditorError {
        EditorError::new(e.code(), e.to_string())
    }
}

/// The document under edit: plain data, mutated only through
/// [`Command::execute`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Document {
    nodes: Vec<NodeData>,
    edges: Vec<Edge>,
    output: String,
}

/// One node as document data (the composite crate's [`Node`]
/// with a serialisable shape).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodeData {
    /// The node id.
    pub id: String,
    /// The node's op (all parameters, as data).
    pub op: Op,
}

impl Document {
    /// An empty document whose output names no node yet;
    /// freezing it refuses until commands build a real graph.
    pub fn empty() -> Document {
        Document {
            nodes: Vec::new(),
            edges: Vec::new(),
            output: String::new(),
        }
    }

    /// Loads a document from graph JSON WITHOUT the freeze
    /// validation — an editor must be able to open
    /// work-in-progress. Op kinds and parameter types are still
    /// checked (an unknown op is a format error, not a state).
    ///
    /// # Errors
    /// Returns `graph_format` / `unknown_op` via the composite
    /// crate's codes, wrapped as [`EditorError`].
    pub fn from_json_lenient(text: &str) -> Result<Document, EditorError> {
        #[derive(Deserialize)]
        struct RawDoc {
            format: String,
            nodes: Vec<RawNode>,
            #[serde(default)]
            edges: Vec<Edge>,
            output: String,
        }
        #[derive(Deserialize)]
        struct RawNode {
            id: String,
            #[serde(flatten)]
            op: serde_json::Value,
        }
        let raw: RawDoc = serde_json::from_str(text).map_err(|e| {
            EditorError::new("graph_format", format!("graph JSON does not parse: {e}"))
        })?;
        if raw.format != lumen_composite::graph::FORMAT_ID {
            return Err(EditorError::new(
                "graph_format",
                format!(
                    "format id {:?} is not {:?}",
                    raw.format,
                    lumen_composite::graph::FORMAT_ID
                ),
            ));
        }
        let mut nodes = Vec::with_capacity(raw.nodes.len());
        for raw_node in raw.nodes {
            let op: Op = serde_json::from_value(raw_node.op).map_err(|e| {
                EditorError::new(
                    "unknown_op",
                    format!("node {:?}: op does not type-check: {e}", raw_node.id),
                )
            })?;
            nodes.push(NodeData {
                id: raw_node.id,
                op,
            });
        }
        Ok(Document {
            nodes,
            edges: raw.edges,
            output: raw.output,
        })
    }

    /// Serializes the document to graph JSON (same shape as the
    /// composite format; a frozen document's JSON parses through
    /// [`Graph::from_json`] unchanged).
    ///
    /// # Errors
    /// Returns `graph_format` if serialization fails.
    pub fn to_json(&self) -> Result<String, EditorError> {
        let mut nodes = Vec::with_capacity(self.nodes.len());
        for node in &self.nodes {
            let mut value = serde_json::to_value(&node.op).map_err(|e| {
                EditorError::new("graph_format", format!("op does not serialize: {e}"))
            })?;
            value
                .as_object_mut()
                .expect("an op serializes to a JSON object")
                .insert("id".to_string(), serde_json::Value::String(node.id.clone()));
            nodes.push(value);
        }
        let doc = serde_json::json!({
            "format": lumen_composite::graph::FORMAT_ID,
            "nodes": nodes,
            "edges": self.edges,
            "output": self.output,
        });
        serde_json::to_string(&doc).map_err(|e| {
            EditorError::new("graph_format", format!("document does not serialize: {e}"))
        })
    }

    /// The freeze gate: builds the validated graph or refuses.
    ///
    /// # Errors
    /// Propagates the composite crate's validation codes.
    pub fn freeze(&self) -> Result<Graph, EditorError> {
        let nodes = self
            .nodes
            .iter()
            .map(|n| Node {
                id: n.id.clone(),
                op: n.op.clone(),
            })
            .collect();
        Ok(Graph::build(
            nodes,
            self.edges.clone(),
            self.output.clone(),
        )?)
    }

    /// The nodes, in document order.
    pub fn nodes(&self) -> &[NodeData] {
        &self.nodes
    }

    /// The edges, in document order.
    pub fn edges(&self) -> &[Edge] {
        &self.edges
    }

    /// The output node id (possibly empty in a fresh document).
    pub fn output(&self) -> &str {
        &self.output
    }

    fn node_mut(&mut self, id: &str) -> Option<&mut NodeData> {
        self.nodes.iter_mut().find(|n| n.id == id)
    }
}

/// One named edit. Every variant carries the data its execute,
/// undo, and redo need — before-values included — as plain
/// serialisable values.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command", rename_all = "snake_case")]
pub enum Command {
    /// Adds a node. Refuses when the id already exists.
    AddNode {
        /// The node to add.
        node: NodeData,
    },
    /// Removes a node and every edge touching it. The removed
    /// edges ride in the command so undo restores them exactly.
    RemoveNode {
        /// The removed node (before-value).
        node: NodeData,
        /// The node's index in the document (before-value), so
        /// undo restores the exact document, order included.
        node_index: usize,
        /// Every edge that touched the node (before-values).
        edges: Vec<Edge>,
        /// The removed edges' indices, parallel to `edges`.
        edge_indices: Vec<usize>,
    },
    /// Connects `edge.from`'s output into `edge.to`'s slot
    /// `edge.input`. Refuses when either node is missing or the
    /// slot is already fed.
    ConnectEdge {
        /// The edge to add.
        edge: Edge,
    },
    /// Disconnects an existing edge.
    DisconnectEdge {
        /// The edge to remove (before-value).
        edge: Edge,
    },
    /// Sets the output node id.
    SetOutput {
        /// The previous output id.
        before: String,
        /// The new output id.
        after: String,
    },
    /// Replaces a node's op wholesale — the parameter edit.
    /// Every parameter of every op is reachable through this
    /// command, which is what makes hand authoring complete.
    ReplaceOp {
        /// The node whose op changes.
        id: String,
        /// The previous op (before-value).
        before: Op,
        /// The new op.
        after: Op,
    },
    /// A composite: several commands executed as one stack
    /// entry and undone as one step.
    Composite {
        /// The user-level name of the grouped act.
        label: String,
        /// The grouped commands, in execution order.
        commands: Vec<Command>,
    },
}

impl Command {
    /// The stable command name, for the stack viewer and logs.
    pub fn name(&self) -> String {
        match self {
            Command::AddNode { .. } => "add-node".to_string(),
            Command::RemoveNode { .. } => "remove-node".to_string(),
            Command::ConnectEdge { .. } => "connect-edge".to_string(),
            Command::DisconnectEdge { .. } => "disconnect-edge".to_string(),
            Command::SetOutput { .. } => "set-output".to_string(),
            Command::ReplaceOp { .. } => "replace-op".to_string(),
            Command::Composite { label, .. } => format!("composite:{label}"),
        }
    }

    /// Applies the edit to the document.
    ///
    /// # Errors
    /// Returns `duplicate_id`, `missing_node`, `slot_fed`, or
    /// `missing_edge` when the edit does not apply to the
    /// document's current state. A refused command changes
    /// nothing.
    pub fn execute(&self, doc: &mut Document) -> Result<(), EditorError> {
        match self {
            Command::AddNode { node } => {
                if doc.nodes.iter().any(|n| n.id == node.id) {
                    return Err(EditorError::new(
                        "duplicate_id",
                        format!("node id {:?} already exists", node.id),
                    ));
                }
                doc.nodes.push(node.clone());
                Ok(())
            }
            Command::RemoveNode { node, .. } => {
                let Some(pos) = doc.nodes.iter().position(|n| n.id == node.id) else {
                    return Err(EditorError::new(
                        "missing_node",
                        format!("node {:?} does not exist", node.id),
                    ));
                };
                doc.nodes.remove(pos);
                doc.edges.retain(|e| e.from != node.id && e.to != node.id);
                Ok(())
            }
            Command::ConnectEdge { edge } => {
                if !doc.nodes.iter().any(|n| n.id == edge.from)
                    || !doc.nodes.iter().any(|n| n.id == edge.to)
                {
                    return Err(EditorError::new(
                        "missing_node",
                        format!(
                            "edge {:?} -> {:?} names a node that does not exist",
                            edge.from, edge.to
                        ),
                    ));
                }
                if doc
                    .edges
                    .iter()
                    .any(|e| e.to == edge.to && e.input == edge.input)
                {
                    return Err(EditorError::new(
                        "slot_fed",
                        format!("slot {} of node {:?} is already fed", edge.input, edge.to),
                    ));
                }
                doc.edges.push(edge.clone());
                Ok(())
            }
            Command::DisconnectEdge { edge } => {
                let Some(pos) = doc.edges.iter().position(|e| e == edge) else {
                    return Err(EditorError::new(
                        "missing_edge",
                        format!(
                            "edge {:?} -> {:?} slot {} does not exist",
                            edge.from, edge.to, edge.input
                        ),
                    ));
                };
                doc.edges.remove(pos);
                Ok(())
            }
            Command::SetOutput { after, .. } => {
                doc.output = after.clone();
                Ok(())
            }
            Command::ReplaceOp { id, after, .. } => {
                let Some(node) = doc.node_mut(id) else {
                    return Err(EditorError::new(
                        "missing_node",
                        format!("node {id:?} does not exist"),
                    ));
                };
                node.op = after.clone();
                Ok(())
            }
            Command::Composite { commands, .. } => {
                // Execute against a scratch copy first so a
                // refused composite changes nothing.
                let mut scratch = doc.clone();
                for command in commands {
                    command.execute(&mut scratch)?;
                }
                *doc = scratch;
                Ok(())
            }
        }
    }

    /// Restores the exact document state that preceded
    /// [`Command::execute`].
    ///
    /// # Errors
    /// Returns the same codes as execute when the document is
    /// not in the state this command expects (a stack used out
    /// of order); the stack itself never produces that state.
    pub fn undo(&self, doc: &mut Document) -> Result<(), EditorError> {
        match self {
            Command::AddNode { node } => {
                doc.nodes.retain(|n| n.id != node.id);
                Ok(())
            }
            Command::RemoveNode {
                node,
                node_index,
                edges,
                edge_indices,
            } => {
                let at = (*node_index).min(doc.nodes.len());
                doc.nodes.insert(at, node.clone());
                for (index, edge) in edge_indices.iter().zip(edges) {
                    let at = (*index).min(doc.edges.len());
                    doc.edges.insert(at, edge.clone());
                }
                Ok(())
            }
            Command::ConnectEdge { edge } => {
                doc.edges.retain(|e| e != edge);
                Ok(())
            }
            Command::DisconnectEdge { edge } => {
                doc.edges.push(edge.clone());
                Ok(())
            }
            Command::SetOutput { before, .. } => {
                doc.output = before.clone();
                Ok(())
            }
            Command::ReplaceOp { id, before, .. } => {
                let Some(node) = doc.node_mut(id) else {
                    return Err(EditorError::new(
                        "missing_node",
                        format!("node {id:?} does not exist"),
                    ));
                };
                node.op = before.clone();
                Ok(())
            }
            Command::Composite { commands, .. } => {
                for command in commands.iter().rev() {
                    command.undo(doc)?;
                }
                Ok(())
            }
        }
    }

    /// Builds the remove-node command for `id`, capturing the
    /// node and its edges as before-values.
    ///
    /// # Errors
    /// Returns `missing_node` when `id` is absent.
    pub fn remove_node(doc: &Document, id: &str) -> Result<Command, EditorError> {
        let Some(node) = doc.nodes.iter().find(|n| n.id == id) else {
            return Err(EditorError::new(
                "missing_node",
                format!("node {id:?} does not exist"),
            ));
        };
        let node_index = doc
            .nodes
            .iter()
            .position(|n| n.id == id)
            .expect("the node was found above");
        let mut edges = Vec::new();
        let mut edge_indices = Vec::new();
        for (index, edge) in doc.edges.iter().enumerate() {
            if edge.from == id || edge.to == id {
                edges.push(edge.clone());
                edge_indices.push(index);
            }
        }
        Ok(Command::RemoveNode {
            node: node.clone(),
            node_index,
            edges,
            edge_indices,
        })
    }

    /// Builds the replace-op command for `id`, capturing the
    /// current op as the before-value.
    ///
    /// # Errors
    /// Returns `missing_node` when `id` is absent.
    pub fn replace_op(doc: &Document, id: &str, after: Op) -> Result<Command, EditorError> {
        let Some(node) = doc.nodes.iter().find(|n| n.id == id) else {
            return Err(EditorError::new(
                "missing_node",
                format!("node {id:?} does not exist"),
            ));
        };
        Ok(Command::ReplaceOp {
            id: id.to_string(),
            before: node.op.clone(),
            after,
        })
    }
}

/// The inspectable command stack: executed commands, the
/// undo/redo cursor, and the redo tail.
#[derive(Debug, Clone, Default)]
pub struct Stack {
    done: Vec<Command>,
    undone: Vec<Command>,
}

impl Stack {
    /// An empty stack.
    pub fn new() -> Stack {
        Stack::default()
    }

    /// Executes a command through the stack — the one public
    /// path by which anything (user gesture or automation)
    /// edits the document. Clears the redo tail.
    ///
    /// # Errors
    /// Propagates [`Command::execute`]'s refusal; a refused
    /// command is not pushed.
    pub fn execute(&mut self, doc: &mut Document, command: Command) -> Result<(), EditorError> {
        command.execute(doc)?;
        self.done.push(command);
        self.undone.clear();
        Ok(())
    }

    /// Undoes the most recent command, restoring the exact
    /// prior state. Returns false when there is nothing to undo.
    ///
    /// # Errors
    /// Propagates [`Command::undo`]'s refusal.
    pub fn undo(&mut self, doc: &mut Document) -> Result<bool, EditorError> {
        let Some(command) = self.done.pop() else {
            return Ok(false);
        };
        command.undo(doc)?;
        self.undone.push(command);
        Ok(true)
    }

    /// Redoes the most recently undone command, reproducing the
    /// post-execute state exactly. Returns false when there is
    /// nothing to redo.
    ///
    /// # Errors
    /// Propagates [`Command::execute`]'s refusal.
    pub fn redo(&mut self, doc: &mut Document) -> Result<bool, EditorError> {
        let Some(command) = self.undone.pop() else {
            return Ok(false);
        };
        command.execute(doc)?;
        self.done.push(command);
        Ok(true)
    }

    /// The stack as the viewer shows it: executed command names
    /// in order, then the redo tail's names in the order they
    /// would redo. The cursor sits at `executed_count`.
    pub fn view(&self) -> (Vec<String>, usize) {
        let mut names: Vec<String> = self.done.iter().map(Command::name).collect();
        let cursor = names.len();
        names.extend(self.undone.iter().rev().map(Command::name));
        (names, cursor)
    }

    /// How many commands are currently executed.
    pub fn executed_count(&self) -> usize {
        self.done.len()
    }
}
