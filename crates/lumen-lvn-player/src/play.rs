//! The player's command loop, shared by the interactive
//! binary and scripted play. One command vocabulary, one
//! transcript form; twin runs over the same commands are
//! byte-identical.
//!
//! Commands (one per line; `#` starts a comment):
//!
//! - `advance` or an empty line — advance past a say line
//! - `choose N` or a bare `N` — take the Nth offered choice
//!   (1-based, as presented)
//! - `save PATH` — write the session's save envelope to PATH
//! - `load PATH` — restore from a save envelope at PATH
//! - `backlog` — print the read history
//! - `quit` — stop
//!
//! The transcript prints every frame as its lines, a
//! `>> save-point:` marker when saving is valid, and a
//! `>> wait:` line; the final line is `== head <sha256>`,
//! the session's chain head. No timestamps, no paths, no
//! terminal control codes.

use std::fmt;

use lumen_runtime::{Frame, HostError, Input, Session, Waiting};

use crate::LvnGame;

/// A failure of a play run: a host/game refusal, or a
/// malformed script command.
#[derive(Debug)]
pub enum PlayError {
    /// A host or game refusal (its Display is the named
    /// refusal with context).
    Host(HostError),
    /// A malformed or out-of-turn script command.
    Command(String),
}

impl PlayError {
    /// The refusal text, exactly as the binary prints it
    /// after `REFUSED `.
    pub fn refusal(&self) -> String {
        match self {
            PlayError::Host(err) => err.to_string(),
            PlayError::Command(text) => text.clone(),
        }
    }
}

impl fmt::Display for PlayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.refusal())
    }
}

impl std::error::Error for PlayError {}

impl From<HostError> for PlayError {
    fn from(err: HostError) -> PlayError {
        PlayError::Host(err)
    }
}

fn command_err(text: impl Into<String>) -> PlayError {
    PlayError::Command(text.into())
}

fn push_frame(out: &mut String, frame: &Frame) {
    for line in &frame.lines {
        out.push_str(line);
        out.push('\n');
    }
    if let Some(point) = &frame.save_point {
        out.push_str(">> save-point: ");
        out.push_str(point);
        out.push('\n');
    }
    out.push_str(match frame.waiting {
        Waiting::Advance => ">> wait: advance\n",
        Waiting::Choice => ">> wait: choice\n",
        Waiting::Ended => ">> wait: ended\n",
    });
}

/// Run a command sequence against a hosted session,
/// returning the full transcript. Opens by advancing once —
/// the evaluator's first-call contract — so the opening
/// frame precedes the first command's frame.
pub fn run_script(session: &mut Session<LvnGame>, commands: &[&str]) -> Result<String, PlayError> {
    let mut out = String::new();
    let mut frame = session.step(Input::Advance)?;
    push_frame(&mut out, &frame);

    for raw in commands {
        let line = raw.trim();
        if line.starts_with('#') {
            continue;
        }
        if frame.waiting == Waiting::Ended && line != "quit" && !line.is_empty() {
            return Err(command_err(format!(
                "InputMismatch: command {line:?} after the story ended"
            )));
        }
        let mut parts = line.splitn(2, char::is_whitespace);
        let word = parts.next().unwrap_or("");
        let rest = parts.next().unwrap_or("").trim();
        match word {
            "" | "advance" => {
                if frame.waiting == Waiting::Choice {
                    return Err(command_err(
                        "InputMismatch: advance while choices are offered",
                    ));
                }
                frame = session.step(Input::Advance)?;
                push_frame(&mut out, &frame);
            }
            "choose" => {
                let n: u32 = rest
                    .parse()
                    .map_err(|_| command_err(format!("MalformedCommand: choose {rest:?}")))?;
                frame = choose(session, n)?;
                push_frame(&mut out, &frame);
            }
            _ if word.chars().all(|c| c.is_ascii_digit()) && !word.is_empty() => {
                let n: u32 = word
                    .parse()
                    .map_err(|_| command_err(format!("MalformedCommand: {word:?}")))?;
                frame = choose(session, n)?;
                push_frame(&mut out, &frame);
            }
            "save" => {
                if rest.is_empty() {
                    return Err(command_err("MalformedCommand: save needs a path"));
                }
                let envelope = session.save_envelope()?;
                std::fs::write(rest, envelope)
                    .map_err(|e| command_err(format!("SaveFailed: cannot write {rest}: {e}")))?;
                out.push_str(">> saved\n");
            }
            "load" => {
                if rest.is_empty() {
                    return Err(command_err("MalformedCommand: load needs a path"));
                }
                let text = std::fs::read_to_string(rest)
                    .map_err(|e| command_err(format!("LoadFailed: cannot read {rest}: {e}")))?;
                session.restore_envelope(&text)?;
                frame = session.game().current_frame();
                push_frame(&mut out, &frame);
                out.push_str(">> loaded\n");
            }
            "backlog" => {
                out.push_str("-- backlog --\n");
                for entry in session.game().backlog() {
                    match &entry.speaker {
                        Some(name) => {
                            out.push_str(&format!("{}: {}\n", name, entry.text));
                        }
                        None => {
                            out.push_str(&entry.text);
                            out.push('\n');
                        }
                    }
                }
                out.push_str("-- end backlog --\n");
            }
            "quit" => break,
            other => {
                return Err(command_err(format!(
                    "MalformedCommand: unknown command {other:?}"
                )));
            }
        }
    }

    out.push_str("== head ");
    out.push_str(session.head());
    out.push('\n');
    Ok(out)
}

fn choose(session: &mut Session<LvnGame>, n: u32) -> Result<Frame, PlayError> {
    if n == 0 {
        return Err(command_err("MalformedCommand: choices are numbered from 1"));
    }
    // The evaluator refuses an out-of-range index by name
    // (ChoiceOutOfRange); a choose at the wrong time is a
    // script error, caught by the caller's wait-state check
    // through the evaluator's own refusal.
    Ok(session.step(Input::Choose(n - 1))?)
}
