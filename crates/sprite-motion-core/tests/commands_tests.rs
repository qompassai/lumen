//! Lane L4 gate battery: the clip-editing command stack
//! (design §5; SPEC-RE §6.3–6.5). Every refusal fires by name on
//! its adversarial fixture and leaves the bank byte-identical;
//! undo/redo round-trips restore byte-identical bank state; a
//! session commits as one stack entry or not at all.

use sprite_motion_core::commands::{Command, Editor, onion_skin};
use sprite_motion_core::pose::Clip;

fn clip(name: &str, frames: usize, channels: usize) -> Clip {
    Clip {
        source: None,
        name: name.to_string(),
        fps: 12.0,
        frames: vec![vec![0.0; channels]; frames],
        start: 0,
        end: frames - 1,
        blend: 0,
    }
}

fn valued_clip(name: &str, values: &[f64]) -> Clip {
    let mut out = clip(name, values.len(), 21);
    for (i, v) in values.iter().enumerate() {
        out.frames[i][0] = *v;
    }
    out
}

fn refusal(editor: &mut Editor, command: &Command) -> String {
    let before = editor.bank_bytes();
    let err = editor
        .execute(command)
        .expect_err("command must refuse")
        .to_string();
    assert_eq!(
        editor.bank_bytes(),
        before,
        "a refused command leaves the bank byte-identical"
    );
    err
}

#[test]
fn undo_redo_round_trip_is_byte_identical() {
    let mut editor = Editor::new(vec![clip("Wave", 4, 21), clip("Idle", 2, 21)]);
    let original = editor.bank_bytes();
    editor
        .execute(&Command::RenameClip {
            clip: 0,
            name: "WaveBig".to_string(),
        })
        .unwrap();
    editor
        .execute(&Command::PoseFrameJoint {
            clip: 0,
            frame: 1,
            channel: 4,
            value: 0.5,
        })
        .unwrap();
    editor
        .execute(&Command::SetClipFps { clip: 1, fps: 24.0 })
        .unwrap();
    let executed = editor.bank_bytes();
    assert_ne!(executed, original);
    assert_eq!(
        editor.history(),
        ["RenameClip", "PoseFrameJoint", "SetClipFps"]
    );
    editor.undo().unwrap();
    editor.undo().unwrap();
    editor.undo().unwrap();
    assert_eq!(
        editor.bank_bytes(),
        original,
        "undo restores the bank bytes"
    );
    assert_eq!(
        editor.undo().unwrap_err().to_string(),
        "edit error: nothing to undo"
    );
    editor.redo().unwrap();
    editor.redo().unwrap();
    editor.redo().unwrap();
    assert_eq!(
        editor.bank_bytes(),
        executed,
        "redo restores the executed bytes"
    );
    assert_eq!(
        editor.redo().unwrap_err().to_string(),
        "edit error: nothing to redo"
    );
}

#[test]
fn duplicate_clip_undo_removes_the_copy() {
    let mut editor = Editor::new(vec![clip("Wave", 3, 21)]);
    let original = editor.bank_bytes();
    editor.execute(&Command::DuplicateClip { clip: 0 }).unwrap();
    assert_eq!(editor.clips().len(), 2);
    assert_eq!(editor.clips()[1].name, "Wave");
    let duplicated = editor.bank_bytes();
    editor.undo().unwrap();
    assert_eq!(editor.clips().len(), 1);
    assert_eq!(editor.bank_bytes(), original);
    editor.redo().unwrap();
    assert_eq!(editor.bank_bytes(), duplicated);
}

#[test]
fn refusals_fire_by_name() {
    let mut editor = Editor::new(vec![clip("Wave", 4, 21)]);
    assert!(
        refusal(
            &mut editor,
            &Command::RenameClip {
                clip: 9,
                name: "X".to_string()
            }
        )
        .contains("no clip at index 9 (bank holds 1)")
    );
    assert!(
        refusal(
            &mut editor,
            &Command::RenameClip {
                clip: 0,
                name: "  ".to_string()
            }
        )
        .contains("clip name must not be empty")
    );
    assert!(
        refusal(&mut editor, &Command::SetClipFps { clip: 0, fps: 0.5 })
            .contains("fps 0.5 outside [1, 60]")
    );
    assert!(
        refusal(&mut editor, &Command::SetClipFps { clip: 0, fps: 61.0 })
            .contains("outside [1, 60]")
    );
    assert!(
        refusal(
            &mut editor,
            &Command::SetTrim {
                clip: 0,
                start: 0,
                end: 4
            }
        )
        .contains("trim end 4 outside the clip's 4 frames")
    );
    assert!(
        refusal(
            &mut editor,
            &Command::SetTrim {
                clip: 0,
                start: 3,
                end: 1
            }
        )
        .contains("Choose a valid range and blend at most half of it.")
    );
    assert!(
        refusal(&mut editor, &Command::SetLoopBlend { clip: 0, blend: 3 })
            .contains("Choose a valid range and blend at most half of it.")
    );
}

#[test]
fn frame_refusals_fire_by_name() {
    let mut editor = Editor::new(vec![clip("Wave", 4, 21)]);
    assert!(
        refusal(
            &mut editor,
            &Command::SetFramePose {
                clip: 0,
                frame: 4,
                pose: vec![0.0; 21]
            }
        )
        .contains("no frame 4 in clip of 4 frames")
    );
    assert!(
        refusal(
            &mut editor,
            &Command::SetFramePose {
                clip: 0,
                frame: 0,
                pose: vec![0.0; 19]
            }
        )
        .contains("pose has 19 channels, clip frames carry 21")
    );
    assert!(
        refusal(
            &mut editor,
            &Command::PoseFrameJoint {
                clip: 0,
                frame: 0,
                channel: 21,
                value: 0.0
            }
        )
        .contains("no channel 21 in a 21-channel pose")
    );
    assert!(
        refusal(
            &mut editor,
            &Command::PoseFrameJoint {
                clip: 0,
                frame: 0,
                channel: 0,
                value: f64::NAN
            }
        )
        .contains("channel value must be finite")
    );
    assert!(
        refusal(
            &mut editor,
            &Command::DeleteFrames {
                clip: 0,
                index: 0,
                anchor: 3
            }
        )
        .contains("delete would empty the trim window")
    );
    assert!(
        refusal(
            &mut editor,
            &Command::SmoothFrames {
                clip: 0,
                index: 0,
                anchor: 2
            }
        )
        .contains("smooth needs at least two frames outside the selection")
    );
}

#[test]
fn range_refusals_respect_the_trim_window() {
    let mut windowed = clip("Wave", 6, 21);
    windowed.start = 2;
    windowed.end = 4;
    let mut editor = Editor::new(vec![windowed]);
    assert!(
        refusal(
            &mut editor,
            &Command::DeleteFrames {
                clip: 0,
                index: 0,
                anchor: 2
            }
        )
        .contains("selection 0..=2 outside the trim window 2..=4")
    );
    // Inside the window the same op lands: window 2..=4, delete 2..=3.
    editor
        .execute(&Command::DeleteFrames {
            clip: 0,
            index: 2,
            anchor: 3,
        })
        .unwrap();
    assert_eq!(editor.clips()[0].frames.len(), 4);
    assert_eq!(editor.clips()[0].end, 2);
}

#[test]
fn duplicate_frames_refuses_past_the_cap() {
    let mut editor = Editor::new(vec![clip("Big", 3599, 21)]);
    assert!(
        refusal(
            &mut editor,
            &Command::DuplicateFrames {
                clip: 0,
                index: 0,
                anchor: 1
            }
        )
        .contains("duplication would exceed the 3600-frame cap")
    );
    // Exactly at the cap is admitted.
    editor
        .execute(&Command::DuplicateFrames {
            clip: 0,
            index: 0,
            anchor: 0,
        })
        .unwrap();
    assert_eq!(editor.clips()[0].frames.len(), 3600);
}

#[test]
fn frame_ops_land_with_upstream_semantics() {
    let mut editor = Editor::new(vec![valued_clip("Ramp", &[0.0, 99.0, 99.0, 30.0])]);
    editor
        .execute(&Command::SmoothFrames {
            clip: 0,
            index: 1,
            anchor: 2,
        })
        .unwrap();
    let frames = &editor.clips()[0].frames;
    assert!(
        (frames[1][0] - 10.0).abs() < 1e-9,
        "ramp third: {}",
        frames[1][0]
    );
    assert!(
        (frames[2][0] - 20.0).abs() < 1e-9,
        "ramp two-thirds: {}",
        frames[2][0]
    );
    assert_eq!(frames[0][0], 0.0, "neighbours are unchanged");
    assert_eq!(frames[3][0], 30.0);

    editor
        .execute(&Command::DuplicateFrames {
            clip: 0,
            index: 3,
            anchor: 3,
        })
        .unwrap();
    assert_eq!(editor.clips()[0].frames.len(), 5);
    assert_eq!(editor.clips()[0].end, 4);
    editor
        .execute(&Command::DeleteFrames {
            clip: 0,
            index: 4,
            anchor: 4,
        })
        .unwrap();
    assert_eq!(editor.clips()[0].frames.len(), 4);
    assert_eq!(editor.clips()[0].end, 3);
}

#[test]
fn trim_and_blend_are_non_destructive() {
    let mut editor = Editor::new(vec![clip("Wave", 6, 21)]);
    editor
        .execute(&Command::SetLoopBlend { clip: 0, blend: 2 })
        .unwrap();
    editor
        .execute(&Command::SetTrim {
            clip: 0,
            start: 1,
            end: 4,
        })
        .unwrap();
    let out = &editor.clips()[0];
    assert_eq!(out.frames.len(), 6, "trim never destroys frames");
    assert_eq!((out.start, out.end, out.blend), (1, 4, 2));
    // Re-trimming wider recovers the frames (SPEC-RE §6.3).
    editor
        .execute(&Command::SetTrim {
            clip: 0,
            start: 0,
            end: 5,
        })
        .unwrap();
    assert_eq!((editor.clips()[0].start, editor.clips()[0].end), (0, 5));
}

#[test]
fn session_cancel_discards_and_apply_commits_as_one_entry() {
    let mut blended = clip("Glide", 4, 21);
    blended.frames[0][1] = 0.25;
    blended.blend = 2;
    let mut editor = Editor::new(vec![blended]);
    let original = editor.bank_bytes();

    editor.open_session(0).unwrap();
    assert_eq!(editor.session_clip(), Some(0));
    assert_eq!(
        editor.bank_bytes(),
        original,
        "the blend bake lives in the working copy only"
    );
    editor
        .session_execute(&Command::SetFramePose {
            clip: 0,
            frame: 1,
            pose: vec![1.0; 21],
        })
        .unwrap();
    editor.cancel_session().unwrap();
    assert_eq!(
        editor.bank_bytes(),
        original,
        "cancel leaves the clip untouched"
    );
    assert_eq!(editor.stack_depth(), 0);

    editor.open_session(0).unwrap();
    editor
        .session_execute(&Command::SetFramePose {
            clip: 0,
            frame: 1,
            pose: vec![1.0; 21],
        })
        .unwrap();
    editor
        .session_execute(&Command::PoseFrameJoint {
            clip: 0,
            frame: 2,
            channel: 0,
            value: 3.0,
        })
        .unwrap();
    editor.apply_session().unwrap();
    assert_eq!(editor.stack_depth(), 1, "the session is ONE stack entry");
    let detail = editor.history_detail();
    assert_eq!(detail[0].0, "ApplyEdits");
    assert_eq!(detail[0].1, ["SetFramePose", "PoseFrameJoint"]);
    let applied = editor.bank_bytes();
    assert_ne!(applied, original);
    assert_eq!(editor.clips()[0].blend, 0, "the bake is committed on apply");
    editor.undo().unwrap();
    assert_eq!(
        editor.bank_bytes(),
        original,
        "one undo restores the pre-session bank"
    );
    editor.redo().unwrap();
    assert_eq!(editor.bank_bytes(), applied);
}

#[test]
fn session_guards_refuse_by_name() {
    let mut editor = Editor::new(vec![clip("A", 3, 21), clip("B", 3, 21)]);
    assert!(
        editor
            .session_execute(&Command::RenameClip {
                clip: 0,
                name: "X".to_string()
            })
            .unwrap_err()
            .to_string()
            .contains("no edit session is open")
    );
    editor.open_session(0).unwrap();
    assert!(
        editor
            .execute(&Command::RenameClip {
                clip: 1,
                name: "X".to_string()
            })
            .unwrap_err()
            .to_string()
            .contains("an edit session is open on clip 0")
    );
    assert!(
        editor
            .session_execute(&Command::RenameClip {
                clip: 1,
                name: "X".to_string()
            })
            .unwrap_err()
            .to_string()
            .contains("session commands target the session clip 0")
    );
    assert!(
        editor
            .session_execute(&Command::DuplicateClip { clip: 0 })
            .unwrap_err()
            .to_string()
            .contains("DuplicateClip is a bank command, not a session edit")
    );
    assert!(
        editor
            .open_session(1)
            .unwrap_err()
            .to_string()
            .contains("an edit session is already open on clip 0")
    );
    editor.cancel_session().unwrap();
}

#[test]
fn history_is_capped_at_eighty() {
    let mut editor = Editor::new(vec![clip("Wave", 2, 21)]);
    for i in 0..85 {
        editor
            .execute(&Command::RenameClip {
                clip: 0,
                name: format!("Wave{i}"),
            })
            .unwrap();
    }
    assert_eq!(editor.stack_depth(), 80);
    editor.undo().unwrap();
    assert_eq!(editor.clips()[0].name, "Wave83");
}

#[test]
fn onion_skin_wraps_and_gates_by_window() {
    let mut c = clip("Wave", 5, 21);
    // One-frame window: no ghosts.
    c.start = 2;
    c.end = 2;
    let ghosts = onion_skin(&c, 2);
    assert_eq!((ghosts.previous, ghosts.next), (None, None));
    // Two-frame window: previous only.
    c.end = 3;
    let ghosts = onion_skin(&c, 2);
    assert_eq!(
        ghosts.previous,
        Some((3, 0.21)),
        "at start the previous ghost wraps to end"
    );
    assert_eq!(ghosts.next, None);
    // Full window: both ghosts, wrapping at both edges.
    c.start = 0;
    c.end = 4;
    let ghosts = onion_skin(&c, 0);
    assert_eq!(ghosts.previous, Some((4, 0.21)));
    assert_eq!(ghosts.next, Some((1, 0.15)));
    let ghosts = onion_skin(&c, 4);
    assert_eq!(ghosts.previous, Some((3, 0.21)));
    assert_eq!(
        ghosts.next,
        Some((0, 0.15)),
        "at end the next ghost wraps to start"
    );
    // Outside the window: no ghosts.
    c.start = 1;
    c.end = 3;
    let ghosts = onion_skin(&c, 4);
    assert_eq!((ghosts.previous, ghosts.next), (None, None));
}
