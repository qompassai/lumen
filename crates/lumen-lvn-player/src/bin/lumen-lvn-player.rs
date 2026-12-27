//! lumen-lvn-player — play an `lvn-script/1` build on
//! lumen-runtime.
//!
//! Usage:
//!   lumen-lvn-player [--script FILE] SOURCE.lvn [SOURCE.lvn ...]
//!   lumen-lvn-player --frozen BUILD.json [--script FILE]
//!
//! Without `--script`, commands are read from stdin (all of
//! it, then played). The transcript goes to stdout; a refusal
//! prints `REFUSED <name>` and exits 2.

use std::io::Read;
use std::process::ExitCode;

use lumen_lvn::FrozenDoc;
use lumen_lvn_player::LvnGame;
use lumen_lvn_player::play::run_script;
use lumen_runtime::Session;

fn main() -> ExitCode {
    match run() {
        Ok(transcript) => {
            print!("{transcript}");
            ExitCode::SUCCESS
        }
        Err(refusal) => {
            println!("REFUSED {refusal}");
            ExitCode::from(2)
        }
    }
}

fn run() -> Result<String, String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut frozen_path: Option<String> = None;
    let mut script_path: Option<String> = None;
    let mut sources: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--frozen" => {
                i += 1;
                frozen_path = Some(
                    args.get(i)
                        .ok_or_else(|| "MissingArgument: --frozen PATH".to_string())?
                        .clone(),
                );
            }
            "--script" => {
                i += 1;
                script_path = Some(
                    args.get(i)
                        .ok_or_else(|| "MissingArgument: --script FILE".to_string())?
                        .clone(),
                );
            }
            other => sources.push(other.to_string()),
        }
        i += 1;
    }

    let game = match &frozen_path {
        Some(path) => {
            let bytes = std::fs::read_to_string(path)
                .map_err(|e| format!("LoadFailed: cannot read {path}: {e}"))?;
            let build_hash = lumen_lvn::eval::verify_build_bytes(&bytes)
                .map_err(|e| format!("{}: {}", e.name, e.context))?;
            let doc = lumen_lvn::canon::parse_document(&bytes)
                .map_err(|e| format!("{}: {}", e.name, e.context))?;
            let frozen = FrozenDoc {
                doc,
                bytes,
                build_hash,
            };
            LvnGame::new(&frozen).map_err(|e| e.to_string())?
        }
        None => {
            if sources.is_empty() {
                return Err(
                    "MissingArgument: name at least one .lvn source or --frozen BUILD.json"
                        .to_string(),
                );
            }
            let mut files: Vec<(String, String)> = Vec::new();
            for path in &sources {
                let text = std::fs::read_to_string(path)
                    .map_err(|e| format!("LoadFailed: cannot read {path}: {e}"))?;
                files.push((path.clone(), text));
            }
            let refs: Vec<(&str, &str)> = files
                .iter()
                .map(|(name, text)| (name.as_str(), text.as_str()))
                .collect();
            LvnGame::compile(&refs).map_err(|e| e.to_string())?
        }
    };

    let command_text = match &script_path {
        Some(path) => std::fs::read_to_string(path)
            .map_err(|e| format!("LoadFailed: cannot read {path}: {e}"))?,
        None => {
            let mut buf = String::new();
            std::io::stdin()
                .read_to_string(&mut buf)
                .map_err(|e| format!("LoadFailed: cannot read stdin: {e}"))?;
            buf
        }
    };
    let commands: Vec<&str> = command_text.lines().collect();

    let mut session = Session::new(game);
    run_script(&mut session, &commands).map_err(|e| e.refusal())
}
