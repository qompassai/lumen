//! lumen-shell — the U4 game shell binary.
//!
//! Modes:
//! - window (default): the Slint shell plays the project's
//!   frozen clip with transport controls and live readouts.
//! - `--verify [--out <dir>] [--ref <file>]`: headless; plays
//!   the clip end to end through the same playback core the
//!   window uses, writes `frame_digests.txt`, `summary.json`,
//!   and `contact_sheet.png`, and optionally compares the
//!   digests against a reference file (the refcheck's).
//! - `--smoke-ticks <N> --shot <path>`: window mode that
//!   advances N timer ticks, saves the displayed frame as a
//!   PNG, and exits — the headless-display smoke path.
//!
//! Exit codes: 0 ok, 1 verify reference mismatch,
//! 2 refusal (load/evaluate/render error), 3 window error.
//!
//! No `#![forbid(unsafe_code)]` here: the Slint-generated
//! code this binary embeds carries `#[allow(unsafe_code)]`
//! items, which a crate-level forbid overrules (E0453). The
//! hand-written code in this file contains no unsafe blocks;
//! the library and refcheck crates forbid unsafe in-source.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;
use std::time::Duration;

use lumen_shell::{Playback, ShellError, contact_sheet};

slint::include_modules!();

struct Args {
    project: PathBuf,
    verify: bool,
    out: Option<PathBuf>,
    reference: Option<PathBuf>,
    smoke_ticks: Option<u32>,
    shot: Option<PathBuf>,
}

fn parse_args() -> Result<Args, ExitCode> {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    let mut args = Args {
        project: PathBuf::from("."),
        verify: false,
        out: None,
        reference: None,
        smoke_ticks: None,
        shot: None,
    };
    let next_value = |index: &mut usize| -> Result<String, ExitCode> {
        *index += 1;
        raw.get(*index).cloned().ok_or(ExitCode::from(2))
    };
    let mut index = 0;
    while index < raw.len() {
        match raw[index].as_str() {
            "--project" => {
                args.project = PathBuf::from(next_value(&mut index)?);
            }
            "--verify" => args.verify = true,
            "--out" => {
                args.out = Some(PathBuf::from(next_value(&mut index)?));
            }
            "--ref" => {
                args.reference = Some(PathBuf::from(next_value(&mut index)?));
            }
            "--smoke-ticks" => {
                let value = next_value(&mut index)?;
                args.smoke_ticks = Some(value.parse::<u32>().map_err(|_| ExitCode::from(2))?);
            }
            "--shot" => {
                args.shot = Some(PathBuf::from(next_value(&mut index)?));
            }
            other => {
                eprintln!("unknown argument {other:?}");
                return Err(ExitCode::from(2));
            }
        }
        index += 1;
    }
    Ok(args)
}

fn refused(context: &str, error: ShellError) -> ExitCode {
    eprintln!("{context}: {error}");
    ExitCode::from(2)
}

/// Headless end-to-end playback through the window's own
/// playback core (the U4 proof path).
fn verify(project: &Path, out_dir: Option<&Path>, reference: Option<&Path>) -> ExitCode {
    let mut playback = match Playback::load(project) {
        Ok(playback) => playback,
        Err(error) => return refused("verify refused", error),
    };
    let (start, end) = playback.range();
    if let Err(error) = playback.seek(start) {
        return refused("verify refused", error);
    }
    let sample_frames = [start, 30, 60, 90, end];
    let mut lines: Vec<String> = Vec::new();
    let mut checkpoints: Vec<(i64, String)> = Vec::new();
    let mut samples: Vec<lumen_render::FrameBuffer> = Vec::new();
    loop {
        let frame = playback.frame();
        if sample_frames.contains(&frame) {
            checkpoints.push((frame, playback.pose_hash()));
            match playback.render() {
                Ok(buffer) => samples.push(buffer.clone()),
                Err(error) => return refused("verify refused", error),
            }
        }
        match playback.digest_line() {
            Ok(line) => lines.push(line),
            Err(error) => return refused("verify refused", error),
        }
        if frame == end {
            break;
        }
        if let Err(error) = playback.advance() {
            return refused("verify refused", error);
        }
    }
    let sequence = Playback::sequence_digest(&lines);
    println!(
        "verify: rig={} clip={} frames={} sequence={}",
        playback.rig_name(),
        playback.clip().name,
        lines.len(),
        sequence
    );
    if let Some(out_dir) = out_dir {
        if let Err(error) = std::fs::create_dir_all(out_dir) {
            eprintln!("verify: creating {} failed: {error}", out_dir.display());
            return ExitCode::from(2);
        }
        let digests_path = out_dir.join("frame_digests.txt");
        if let Err(error) = std::fs::write(&digests_path, lines.join("\n") + "\n") {
            eprintln!("verify: writing {} failed: {error}", digests_path.display());
            return ExitCode::from(2);
        }
        let checkpoint_json: Vec<String> = checkpoints
            .iter()
            .map(|(frame, hash)| format!("\"f{frame}\": \"{hash}\""))
            .collect();
        let summary = format!(
            "{{\n  \"rig\": \"{}\",\n  \"clip\": \"{}\",\n  \"freeze_sha256\": \"{}\",\n  \"range\": [{}, {}],\n  \"frames\": {},\n  \"sequence_digest\": \"{}\",\n  \"pose_hashes\": {{{}}}\n}}\n",
            playback.rig_name(),
            playback.clip().name,
            playback.clip().freeze_sha256.clone().unwrap_or_default(),
            start,
            end,
            lines.len(),
            sequence,
            checkpoint_json.join(", ")
        );
        if let Err(error) = std::fs::write(out_dir.join("summary.json"), summary) {
            eprintln!("verify: writing summary.json failed: {error}");
            return ExitCode::from(2);
        }
        let sample_refs: Vec<&lumen_render::FrameBuffer> = samples.iter().collect();
        match contact_sheet(&sample_refs, 4, playback.stage_doc().stage.background) {
            Ok(png) => {
                if let Err(error) = std::fs::write(out_dir.join("contact_sheet.png"), png) {
                    eprintln!("verify: writing contact_sheet.png failed: {error}");
                    return ExitCode::from(2);
                }
            }
            Err(error) => return refused("verify refused", error),
        }
    }
    if let Some(reference) = reference {
        let expected = match std::fs::read_to_string(reference) {
            Ok(text) => text,
            Err(error) => {
                eprintln!(
                    "verify: reading reference {} failed: {error}",
                    reference.display()
                );
                return ExitCode::from(2);
            }
        };
        let expected_lines: Vec<&str> = expected.lines().collect();
        let matched = lines
            .iter()
            .zip(expected_lines.iter())
            .filter(|(mine, theirs)| mine.as_str() == **theirs)
            .count();
        println!(
            "ref_matched={matched}/{} (reference {} lines)",
            lines.len(),
            expected_lines.len()
        );
        if matched != lines.len() || expected_lines.len() != lines.len() {
            if let Some((index, (mine, theirs))) = lines
                .iter()
                .zip(expected_lines.iter())
                .enumerate()
                .find(|(_, (mine, theirs))| mine.as_str() != **theirs)
            {
                eprintln!("first mismatch at line {index}:\n  shell: {mine}\n  ref:   {theirs}");
            }
            return ExitCode::from(1);
        }
    }
    ExitCode::SUCCESS
}

/// Copies the playback's current frame and readouts into the
/// window. `syncing` guards the seek slider against reacting
/// to programmatic position updates.
fn refresh(
    window: &ShellWindow,
    playback: &mut Playback,
    syncing: &Cell<bool>,
) -> Result<(), ShellError> {
    let buffer = playback.render()?.clone();
    let mut pixels =
        slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(buffer.width(), buffer.height());
    for (dst, src) in pixels
        .make_mut_slice()
        .iter_mut()
        .zip(buffer.pixels().as_chunks::<4>().0)
    {
        *dst = slint::Rgba8Pixel {
            r: src[0],
            g: src[1],
            b: src[2],
            a: src[3],
        };
    }
    window.set_frame_image(slint::Image::from_rgba8(pixels));
    window.set_frame_width(buffer.width() as f32);
    window.set_frame_height(buffer.height() as f32);
    let pose = playback.pose();
    window.set_frame_text(format!("frame {} / {}", pose.frame, playback.range().1).into());
    let hash = playback.pose_hash();
    window.set_hash_text(format!("{}…", &hash[..12]).into());
    let cells: Vec<String> = pose.sprites.iter().map(|s| s.cell.to_string()).collect();
    window.set_cell_text(cells.join(", ").into());
    let face: Vec<String> = pose
        .face
        .iter()
        .map(|(id, value)| format!("{} {:.2}", id.replace("Fac_", ""), value))
        .collect();
    window.set_face_text(face.join(" · ").into());
    syncing.set(true);
    window.set_frame_pos(pose.frame as f32);
    syncing.set(false);
    Ok(())
}

fn window(project: &Path, smoke_ticks: Option<u32>, shot: Option<PathBuf>) -> ExitCode {
    let playback = match Playback::load(project) {
        Ok(playback) => playback,
        Err(error) => return refused("shell refused", error),
    };
    let window = match ShellWindow::new() {
        Ok(window) => window,
        Err(error) => {
            eprintln!("shell: window creation failed: {error}");
            return ExitCode::from(3);
        }
    };
    let clip = playback.clip().clone();
    window.set_rig_label(format!("rig {}", playback.rig_name()).into());
    let freeze = clip.freeze_sha256.clone().unwrap_or_default();
    let freeze_short = freeze.get(..12).unwrap_or(&freeze);
    window.set_clip_label(format!("clip {} · freeze {freeze_short}…", clip.name).into());
    window.set_frame_max(clip.range_end.min(i32::MAX as i64) as i32);
    window.set_playing(true);

    let playback = Rc::new(RefCell::new(playback));
    let playing = Rc::new(Cell::new(true));
    let syncing = Rc::new(Cell::new(false));
    let ticks = Rc::new(Cell::new(0u32));
    let failed = Rc::new(Cell::new(false));

    if let Err(error) = refresh(&window, &mut playback.borrow_mut(), &syncing) {
        return refused("shell refused", error);
    }

    window.on_toggle_play({
        let playing = playing.clone();
        let window = window.as_weak();
        move || {
            let now = !playing.get();
            playing.set(now);
            if let Some(window) = window.upgrade() {
                window.set_playing(now);
            }
        }
    });
    window.on_step_once({
        let playback = playback.clone();
        let playing = playing.clone();
        let syncing = syncing.clone();
        let window = window.as_weak();
        move || {
            playing.set(false);
            if let Some(window) = window.upgrade() {
                window.set_playing(false);
                let mut playback = playback.borrow_mut();
                if playback.advance().is_ok() {
                    let _ = refresh(&window, &mut playback, &syncing);
                }
            }
        }
    });
    window.on_restart({
        let playback = playback.clone();
        let syncing = syncing.clone();
        let window = window.as_weak();
        move || {
            if let Some(window) = window.upgrade() {
                let mut playback = playback.borrow_mut();
                let start = playback.range().0;
                if playback.seek(start).is_ok() {
                    let _ = refresh(&window, &mut playback, &syncing);
                }
            }
        }
    });
    window.on_seek({
        let playback = playback.clone();
        let playing = playing.clone();
        let syncing = syncing.clone();
        let window = window.as_weak();
        move |value| {
            if syncing.get() {
                return;
            }
            playing.set(false);
            if let Some(window) = window.upgrade() {
                window.set_playing(false);
                let mut playback = playback.borrow_mut();
                if playback.seek(value.round() as i64).is_ok() {
                    let _ = refresh(&window, &mut playback, &syncing);
                }
            }
        }
    });

    let frame_ms = ((clip.rate_den * 1000) / clip.rate_num).max(1);
    let timer = slint::Timer::default();
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(frame_ms),
        {
            let playback = playback.clone();
            let playing = playing.clone();
            let syncing = syncing.clone();
            let ticks = ticks.clone();
            let failed = failed.clone();
            let window = window.as_weak();
            move || {
                let Some(window) = window.upgrade() else {
                    return;
                };
                ticks.set(ticks.get() + 1);
                let mut playback = playback.borrow_mut();
                if playing.get() && playback.advance().is_err() {
                    failed.set(true);
                    let _ = slint::quit_event_loop();
                    return;
                }
                if refresh(&window, &mut playback, &syncing).is_err() {
                    failed.set(true);
                    let _ = slint::quit_event_loop();
                    return;
                }
                if let Some(limit) = smoke_ticks
                    && ticks.get() >= limit
                {
                    if let Some(shot) = &shot {
                        match playback.render() {
                            Ok(buffer) => {
                                if let Err(error) = buffer.save_png(shot) {
                                    eprintln!("smoke: saving shot failed: {error}");
                                    failed.set(true);
                                }
                            }
                            Err(error) => {
                                eprintln!("smoke: render failed: {error}");
                                failed.set(true);
                            }
                        }
                    }
                    println!("smoke: {} ticks, frame {}", ticks.get(), playback.frame());
                    let _ = slint::quit_event_loop();
                }
            }
        },
    );

    match window.run() {
        Ok(()) => {
            if failed.get() {
                ExitCode::from(2)
            } else {
                ExitCode::SUCCESS
            }
        }
        Err(error) => {
            eprintln!("shell: window run failed: {error}");
            ExitCode::from(3)
        }
    }
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(args) => args,
        Err(code) => return code,
    };
    if args.verify {
        return verify(
            &args.project,
            args.out.as_deref(),
            args.reference.as_deref(),
        );
    }
    window(&args.project, args.smoke_ticks, args.shot)
}
