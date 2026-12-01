//! CLI surface gates for the clap migration (D2 item T6):
//! a `--help` smoke gate over the binary and every
//! subcommand, and the unknown-option adversarial gate —
//! a typo'd option must refuse, naming the option, instead
//! of passing silently the way the hand-rolled parser did.

use std::process::Command;

fn run(args: &[&str]) -> (bool, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_lumen-garment-build"))
        .args(args)
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn help_smoke_binary_and_every_subcommand() {
    let (ok, stdout, _) = run(&["--help"]);
    assert!(ok, "binary --help must exit 0");
    for verb in ["draft", "build", "verify", "hash"] {
        assert!(stdout.contains(verb), "binary --help must name `{verb}`");
    }
    // Every subcommand carries its own --help, and the help
    // enumerates the subcommand's options of record.
    let expected: [(&str, &[&str]); 4] = [
        (
            "draft",
            &[
                "--resolved",
                "--resolved-freeze",
                "--body",
                "--body-glb",
                "--out",
            ],
        ),
        (
            "build",
            &["--out-dir", "--station-bar", "0.040", "--from-draft"],
        ),
        ("verify", &["--glb", "--report"]),
        ("hash", &["--file", "--dialect"]),
    ];
    for (verb, options) in expected {
        let (ok, stdout, _) = run(&[verb, "--help"]);
        assert!(ok, "`{verb} --help` must exit 0");
        for opt in options {
            assert!(
                stdout.contains(opt),
                "`{verb} --help` must enumerate {opt}:\n{stdout}"
            );
        }
    }
}

#[test]
fn unknown_option_is_refused_and_named() {
    // Positive control first: a known option with a missing
    // value is refused for its own reason, proving the parser
    // is live on this surface.
    let (ok, _, stderr) = run(&["hash", "--file"]);
    assert!(!ok, "missing value must refuse");
    assert!(
        stderr.contains("--file"),
        "missing-value refusal must name --file:\n{stderr}"
    );
    // The adversarial case: a typo'd option on a valid verb
    // must refuse and name the typo, never run the verb.
    let (ok, stdout, stderr) = run(&["hash", "--file", "x.json", "--dialetc", "a"]);
    assert!(!ok, "typo'd option must refuse");
    assert!(
        stderr.contains("--dialetc"),
        "refusal must name the typo'd option:\n{stderr}"
    );
    assert!(
        stdout.is_empty(),
        "a refused invocation must not produce verb output:\n{stdout}"
    );
    // And on the shared input surface: a typo'd input option
    // refuses before any input is read.
    let (ok, _, stderr) = run(&["draft", "--resolvde", "x.json"]);
    assert!(!ok, "typo'd input option must refuse");
    assert!(
        stderr.contains("--resolvde"),
        "refusal must name the typo'd option:\n{stderr}"
    );
    // An unknown subcommand refuses and names it.
    let (ok, _, stderr) = run(&["biuld"]);
    assert!(!ok, "unknown subcommand must refuse");
    assert!(
        stderr.contains("biuld"),
        "refusal must name the subcommand:\n{stderr}"
    );
}
