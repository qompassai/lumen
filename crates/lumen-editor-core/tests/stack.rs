//! The shared stack's own battery, over a toy document:
//! execute/undo/redo round-trips, the refusal protocol (a
//! command whose result fails validation leaves the
//! document and the stack untouched), redo-tail truncation,
//! thawing, and the stack read-back.

use lumen_editor_core::{Command, CommandStack, Document};

/// A toy document: a value with an invariant (0..=10) and
/// a freeze flag.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Counter {
    value: i64,
    frozen: bool,
}

impl Document for Counter {
    type Error = String;

    fn validate(&self) -> Result<(), String> {
        if (0..=10).contains(&self.value) {
            Ok(())
        } else {
            Err(format!("value {} is outside 0..=10", self.value))
        }
    }

    fn thaw(&mut self) {
        self.frozen = false;
    }
}

/// A toy command vocabulary.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ToyCommand {
    Add {
        amount: i64,
    },
    Set {
        before: i64,
        after: i64,
    },
    Group {
        label: String,
        members: Vec<ToyCommand>,
    },
}

impl Command<Counter> for ToyCommand {
    fn name(&self) -> String {
        match self {
            ToyCommand::Add { .. } => "add".to_string(),
            ToyCommand::Set { .. } => "set".to_string(),
            ToyCommand::Group { label, .. } => label.clone(),
        }
    }

    fn apply(&self, doc: &mut Counter) -> Result<(), String> {
        match self {
            ToyCommand::Add { amount } => {
                doc.value += amount;
                Ok(())
            }
            ToyCommand::Set { after, .. } => {
                doc.value = *after;
                Ok(())
            }
            ToyCommand::Group { members, .. } => {
                for member in members {
                    member.apply(doc)?;
                }
                Ok(())
            }
        }
    }

    fn revert(&self, doc: &mut Counter) -> Result<(), String> {
        match self {
            ToyCommand::Add { amount } => {
                doc.value -= amount;
                Ok(())
            }
            ToyCommand::Set { before, .. } => {
                doc.value = *before;
                Ok(())
            }
            ToyCommand::Group { members, .. } => {
                for member in members.iter().rev() {
                    member.revert(doc)?;
                }
                Ok(())
            }
        }
    }
}

fn counter(value: i64) -> Counter {
    Counter {
        value,
        frozen: true,
    }
}

#[test]
fn execute_undo_redo_round_trip_restores_exactly() {
    let mut doc = counter(3);
    let mut stack = CommandStack::new();
    stack
        .execute(&mut doc, ToyCommand::Add { amount: 4 })
        .expect("executes");
    assert_eq!(doc.value, 7);
    assert!(!doc.frozen, "a successful edit thaws the document");
    assert!(stack.undo(&mut doc).expect("undoes"));
    assert_eq!(doc.value, 3, "undo restores the exact prior value");
    assert!(!doc.frozen, "undo thaws as well");
    assert!(stack.redo(&mut doc).expect("redoes"));
    assert_eq!(doc.value, 7);
    assert!(!stack.redo(&mut doc).expect("redo at the head is a no-op"));
}

#[test]
fn refused_command_leaves_document_and_stack_untouched() {
    let mut doc = counter(8);
    let mut stack = CommandStack::new();
    let error = stack
        .execute(&mut doc, ToyCommand::Add { amount: 5 })
        .expect_err("over the invariant cap refuses");
    assert!(error.contains("outside 0..=10"), "got: {error}");
    assert_eq!(doc, counter(8), "the document is exactly as it was");
    assert!(stack.is_empty(), "nothing was pushed");
    assert!(!stack.can_undo());
}

#[test]
fn executing_after_undo_truncates_the_redo_tail() {
    let mut doc = counter(0);
    let mut stack = CommandStack::new();
    stack
        .execute(&mut doc, ToyCommand::Add { amount: 1 })
        .expect("executes");
    stack
        .execute(&mut doc, ToyCommand::Add { amount: 2 })
        .expect("executes");
    assert!(stack.undo(&mut doc).expect("undoes"));
    stack
        .execute(
            &mut doc,
            ToyCommand::Set {
                before: 1,
                after: 9,
            },
        )
        .expect("executes over the tail");
    assert_eq!(doc.value, 9);
    assert!(!stack.can_redo(), "the undone add is gone");
    assert_eq!(stack.len(), 2);
}

#[test]
fn composite_is_one_stack_entry_and_one_undo_step() {
    let mut doc = counter(0);
    let mut stack = CommandStack::new();
    stack
        .execute(
            &mut doc,
            ToyCommand::Group {
                label: "add-three".to_string(),
                members: vec![ToyCommand::Add { amount: 1 }, ToyCommand::Add { amount: 2 }],
            },
        )
        .expect("executes");
    assert_eq!(doc.value, 3);
    assert_eq!(stack.len(), 1, "the group is a single entry");
    assert!(stack.undo(&mut doc).expect("undoes as one step"));
    assert_eq!(doc.value, 0);
}

#[test]
fn view_reports_names_and_the_applied_boundary() {
    let mut doc = counter(0);
    let mut stack = CommandStack::new();
    stack
        .execute(&mut doc, ToyCommand::Add { amount: 1 })
        .expect("executes");
    stack
        .execute(
            &mut doc,
            ToyCommand::Set {
                before: 1,
                after: 5,
            },
        )
        .expect("executes");
    assert!(stack.undo(&mut doc).expect("undoes"));
    let view = stack.view();
    assert_eq!(view.len(), 2);
    assert_eq!(view[0].name, "add");
    assert!(view[0].applied);
    assert_eq!(view[1].name, "set");
    assert!(!view[1].applied, "the undone entry reads as redoable");
}

#[test]
fn undo_and_redo_on_an_empty_stack_are_no_ops() {
    let mut doc = counter(5);
    let mut stack: CommandStack<Counter, ToyCommand> = CommandStack::new();
    assert!(!stack.undo(&mut doc).expect("nothing to undo"));
    assert!(!stack.redo(&mut doc).expect("nothing to redo"));
    assert_eq!(doc, counter(5));
}
