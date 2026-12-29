//! `lumen-layerdecomp` — validate, compile, complete, verify, and
//! export authored layer-decomposition packages.
//!
//! Exit codes: 0 = pass, 1 = named refusal / gate fail, 2 = usage.

use std::io::Write;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut out = std::io::stdout().lock();
    let code = lumen_layerdecomp::cmd::run(&args, &mut out);
    let _ = out.flush();
    ExitCode::from(code)
}
