//! The capability core (DESIGN §3.1): one pure decide() layer
//! over typed data. It owns validation, the refusals-by-name,
//! and the determinism contract, and knows nothing about any
//! surface. All three faces issue the same named commands
//! against this core over one command stack.

use serde::Serialize;

use crate::blend::BlendSpec;
use crate::ik::{ChainConstraint, TwoBoneConstraint, solve_chain, solve_two_bone};
use crate::register::ProductionSpec;

/// The Phase 1 capability set, by name. Every face must
/// enumerate exactly these names (the parity gate diffs them).
pub const CAPABILITIES: [&str; 4] = [
    "spec.validate",
    "blend.compile",
    "ik.solve",
    "register.check",
];

/// One named command on the shared stack.
#[derive(Debug, Clone)]
pub enum Command {
    ValidateSpec(ProductionSpec),
    CompileBlend(BlendSpec),
    SolveTwoBone(TwoBoneConstraint),
    SolveChain(ChainConstraint),
    CheckRegister(ProductionSpec),
}

impl Command {
    pub fn name(&self) -> &'static str {
        match self {
            Command::ValidateSpec(_) => "spec.validate",
            Command::CompileBlend(_) => "blend.compile",
            Command::SolveTwoBone(_) | Command::SolveChain(_) => "ik.solve",
            Command::CheckRegister(_) => "register.check",
        }
    }
}

/// A command outcome: the artefact bytes (canonical) and their
/// hash. Faces return these unchanged — that is what makes the
/// parity battery's byte comparison meaningful.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Outcome {
    pub command: &'static str,
    pub artefact: String,
    pub hash: String,
}

fn hash_of(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(bytes);
    format!("{:x}", h.finalize())
}

/// decide(): the pure core. Same command in -> same outcome
/// out, or a refusal by name.
pub fn decide(cmd: &Command) -> Result<Outcome, String> {
    match cmd {
        Command::ValidateSpec(spec) | Command::CheckRegister(spec) => {
            let record = spec.validate().map_err(|r| r.to_string())?;
            let artefact = serde_json::to_string(&record).expect("record serialises");
            Ok(Outcome {
                command: cmd.name(),
                hash: hash_of(artefact.as_bytes()),
                artefact,
            })
        }
        Command::CompileBlend(spec) => {
            let frozen = spec.compile().map_err(|r| r.to_string())?;
            let artefact = String::from_utf8(frozen.canonical_bytes()).expect("utf8");
            Ok(Outcome {
                command: cmd.name(),
                hash: frozen.hash(),
                artefact,
            })
        }
        Command::SolveTwoBone(c) => {
            let s = solve_two_bone(c);
            let artefact = serde_json::to_string(&s).expect("solution serialises");
            Ok(Outcome {
                command: cmd.name(),
                hash: hash_of(artefact.as_bytes()),
                artefact,
            })
        }
        Command::SolveChain(c) => {
            let p = solve_chain(c);
            let artefact = serde_json::to_string(&p).expect("solution serialises");
            Ok(Outcome {
                command: cmd.name(),
                hash: hash_of(artefact.as_bytes()),
                artefact,
            })
        }
    }
}

/// The one command stack: every face executes through here, so
/// the op-log is shared by construction.
#[derive(Debug, Default)]
pub struct CommandStack {
    pub op_log: Vec<String>,
}

impl CommandStack {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn capabilities(&self) -> [&'static str; 4] {
        CAPABILITIES
    }

    pub fn execute(&mut self, cmd: &Command) -> Result<Outcome, String> {
        let outcome = decide(cmd)?;
        self.op_log
            .push(format!("{} {}", outcome.command, outcome.hash));
        Ok(outcome)
    }
}
