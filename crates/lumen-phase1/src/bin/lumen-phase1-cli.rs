//! Headless face (DESIGN §3.1): CLI verbs over the Phase 1
//! command stack. This is the headless face of record for this
//! landing; the MCP gap is recorded in the parity ledger.
use lumen_phase1::core::CommandStack;
use lumen_phase1::script::run_script;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let verb = args.first().map(|s| s.as_str()).unwrap_or("");
    let mut stack = CommandStack::new();
    let code = match verb {
        "capabilities" => {
            println!("{}", stack.capabilities().join("\n"));
            0
        }
        "validate-spec" | "register-check" | "compile-blend" | "solve-ik" => {
            let Some(path) = args.get(1) else {
                eprintln!("usage: lumen-phase1-cli {verb} <path>");
                std::process::exit(2);
            };
            let line = format!("{verb} {path}");
            match run_script(&mut stack, &line).into_iter().next() {
                Some(Ok(out)) => {
                    println!("{out}");
                    0
                }
                Some(Err(e)) => {
                    eprintln!("REFUSED {e}");
                    1
                }
                None => 1,
            }
        }
        "run-script" => {
            let Some(path) = args.get(1) else {
                eprintln!("usage: lumen-phase1-cli run-script <path>");
                std::process::exit(2);
            };
            let text = std::fs::read_to_string(path).unwrap_or_else(|e| {
                eprintln!("read {path}: {e}");
                std::process::exit(2);
            });
            let mut bad = 0;
            for r in run_script(&mut stack, &text) {
                match r {
                    Ok(out) => println!("{out}"),
                    Err(e) => {
                        eprintln!("REFUSED {e}");
                        bad = 1;
                    }
                }
            }
            bad
        }
        _ => {
            eprintln!(
                "lumen-phase1-cli — headless face. Verbs: capabilities | validate-spec <p> | register-check <p> | compile-blend <p> | solve-ik <p> | run-script <p>"
            );
            2
        }
    };
    std::process::exit(code);
}
