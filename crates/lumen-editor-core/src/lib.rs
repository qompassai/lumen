//! The shared command-stack machinery for lumen's editor
//! surfaces, built to the estate editor command-stack
//! standard (2026-11-30): **all mutations flow through named
//! commands; no direct-mutation path exists.**
//!
//! The standard's protocol is factored here, once, so an
//! editor surface supplies only the two things that are
//! genuinely its own — its document type and its command
//! vocabulary — and inherits the rest:
//!
//! - **Execution is clone-validate-commit.** A command is
//!   applied to a clone of the document; the result must
//!   pass the document's own validation before it is
//!   committed. A refused command leaves the document and
//!   the stack exactly as they were — there is no partial
//!   application to roll back.
//! - **Undo restores the exact prior state.** A command
//!   carries the data its apply and revert need — targets,
//!   before-values, after-values — as plain serialisable
//!   values, never closures over live editor state. Undo
//!   and redo run through the same clone-validate-commit
//!   path as execute.
//! - **The stack is an artefact.** [`CommandStack::view`]
//!   returns every entry's name, in order, with the
//!   undo/redo cursor visible as the applied boundary —
//!   the read-back a stack viewer renders.
//! - **Editing thaws.** An execute, undo, or redo drops the
//!   document's freeze block (the document's own
//!   [`Document::thaw`]) as part of the edit itself, before
//!   the result is validated: the invariant is checked over
//!   the working document the edit produces, and a frozen
//!   document's freeze — which no longer matches the moment
//!   anything changes — is re-taken explicitly, outside the
//!   stack. The freeze block is a pipeline seal over the
//!   document, not part of the edited state, so undo
//!   restores the working document exactly and never
//!   resurrects a seal.
//!
//! Composite acts (one user-level act made of several
//! commands) are a command-vocabulary concern: an editor's
//! command enum carries a composite variant whose apply
//! runs its members in order and whose revert runs them in
//! reverse, so a group is one stack entry and one undo
//! step, exactly as the standard's grouping rule requires.
//!
//! Surfaces that predate this crate (the exposure, composite,
//! and plastic editors) carry their own stack implementations
//! and adopt this core at their next material revision, per
//! the standard's adoption posture — no retrofit campaign.

#![forbid(unsafe_code)]

use std::marker::PhantomData;

/// A document an editor edits. The document owns its
/// invariant: [`Document::validate`] is the check every
/// committed state must pass, and [`Document::thaw`] drops
/// whatever freeze or seal block the format carries.
pub trait Document: Clone {
    /// The document layer's typed refusal.
    type Error;

    /// Checks the document's invariant over its current
    /// state. An `Err` refuses the edit that produced it.
    fn validate(&self) -> Result<(), Self::Error>;

    /// Drops the freeze block: an edited document is a
    /// working document until it is re-frozen.
    fn thaw(&mut self);
}

/// One named edit, carried as data. `apply` performs the
/// edit; `revert` restores the exact document state that
/// preceded it — not an approximation, not a recompute.
pub trait Command<D: Document> {
    /// The command's stable, human-readable name — its
    /// identity in the stack viewer, briefs, and session
    /// logs.
    fn name(&self) -> String;

    /// Applies the edit to `doc`.
    fn apply(&self, doc: &mut D) -> Result<(), D::Error>;

    /// Restores the exact state that preceded `apply`.
    fn revert(&self, doc: &mut D) -> Result<(), D::Error>;
}

/// One row of the stack read-back: the command's name and
/// whether it is currently in effect (below the cursor).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StackEntry {
    /// The command's display name.
    pub name: String,
    /// Whether the command is currently in effect.
    pub applied: bool,
}

/// The command stack: a session's edit history as an
/// artefact. Entries below the cursor are in effect;
/// entries at or above it are undone and redoable.
/// Executing a new command truncates the redo tail.
#[derive(Debug, Clone)]
pub struct CommandStack<D, C>
where
    D: Document,
    C: Command<D>,
{
    entries: Vec<C>,
    cursor: usize,
    marker: PhantomData<fn() -> D>,
}

impl<D, C> PartialEq for CommandStack<D, C>
where
    D: Document,
    C: Command<D> + PartialEq,
{
    fn eq(&self, other: &Self) -> bool {
        self.entries == other.entries && self.cursor == other.cursor
    }
}

impl<D, C> Default for CommandStack<D, C>
where
    D: Document,
    C: Command<D> + Clone,
{
    fn default() -> CommandStack<D, C> {
        CommandStack::new()
    }
}

impl<D, C> CommandStack<D, C>
where
    D: Document,
    C: Command<D> + Clone,
{
    /// An empty stack.
    pub fn new() -> CommandStack<D, C> {
        CommandStack {
            entries: Vec::new(),
            cursor: 0,
            marker: PhantomData,
        }
    }

    /// Executes a command against the document through the
    /// one public path: apply to a clone, thaw, validate,
    /// commit. A command whose result fails validation is
    /// refused with the validation error; the document and
    /// the stack are left exactly as they were.
    pub fn execute(&mut self, doc: &mut D, command: C) -> Result<(), D::Error> {
        let mut next = doc.clone();
        command.apply(&mut next)?;
        next.thaw();
        next.validate()?;
        *doc = next;
        self.entries.truncate(self.cursor);
        self.entries.push(command);
        self.cursor += 1;
        Ok(())
    }

    /// Undoes the most recent in-effect command, restoring
    /// the exact document state that preceded it. Returns
    /// `false` when there is nothing to undo.
    pub fn undo(&mut self, doc: &mut D) -> Result<bool, D::Error> {
        if self.cursor == 0 {
            return Ok(false);
        }
        let command = self.entries[self.cursor - 1].clone();
        let mut next = doc.clone();
        command.revert(&mut next)?;
        next.thaw();
        next.validate()?;
        *doc = next;
        self.cursor -= 1;
        Ok(true)
    }

    /// Re-applies the most recently undone command.
    /// Returns `false` when there is nothing to redo.
    pub fn redo(&mut self, doc: &mut D) -> Result<bool, D::Error> {
        if self.cursor >= self.entries.len() {
            return Ok(false);
        }
        let command = self.entries[self.cursor].clone();
        let mut next = doc.clone();
        command.apply(&mut next)?;
        next.thaw();
        next.validate()?;
        *doc = next;
        self.cursor += 1;
        Ok(true)
    }

    /// The stack as a viewer shows it: every entry's name,
    /// in order, with whether it is currently in effect.
    pub fn view(&self) -> Vec<StackEntry> {
        self.entries
            .iter()
            .enumerate()
            .map(|(index, command)| StackEntry {
                name: command.name(),
                applied: index < self.cursor,
            })
            .collect()
    }

    /// Whether there is a command to undo.
    pub fn can_undo(&self) -> bool {
        self.cursor > 0
    }

    /// Whether there is an undone command to redo.
    pub fn can_redo(&self) -> bool {
        self.cursor < self.entries.len()
    }

    /// How many commands are on the stack.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the stack is empty.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}
