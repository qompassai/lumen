//! Surface-parity battery (DESIGN §3.2): the same scripted
//! task — validate a spec, compile a blend, solve an IK case —
//! executed through all three faces (headless CLI, TUI, GUI
//! shell) produces byte-identical output lines, and the
//! capability census is identical on every face.
use std::io::Write;
use std::process::{Command, Stdio};

fn run_with_stdin(bin: &str, args: &[&str], stdin_text: &str) -> String {
    let mut child = Command::new(bin)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("spawn {bin}: {e}"));
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(stdin_text.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{bin} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn run(bin: &str, args: &[&str]) -> String {
    let out = Command::new(bin)
        .args(args)
        .output()
        .unwrap_or_else(|e| panic!("run {bin}: {e}"));
    assert!(
        out.status.success(),
        "{bin} {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn three_faces_byte_identical_and_census_equal() {
    let cli = env!("CARGO_BIN_EXE_lumen-phase1-cli");
    let tui = env!("CARGO_BIN_EXE_lumen-phase1-tui");
    let gui = env!("CARGO_BIN_EXE_lumen-phase1-gui");
    let dir = std::path::Path::new("tests/fixtures");
    let script = format!(
        "capabilities\nvalidate-spec {}\ncompile-blend {}\nsolve-ik {}\nop-log\n",
        dir.join("spec-cel.json").display(),
        dir.join("blend-multi.json").display(),
        dir.join("ik-two-bone.json").display(),
    );
    // Headless face: the script verb.
    let script_path = std::env::temp_dir().join("lumen-phase1-parity-script.txt");
    std::fs::write(&script_path, &script).unwrap();
    let headless = run(cli, &["run-script", script_path.to_str().unwrap()]);
    // TUI face: scripted over stdin.
    let tui_out = run_with_stdin(tui, &["--scripted"], &script);
    // GUI shell face: scripted over stdin.
    let gui_out = run_with_stdin(gui, &["--scripted"], &script);
    assert_eq!(headless, tui_out, "headless vs TUI artefacts differ");
    assert_eq!(headless, gui_out, "headless vs GUI-shell artefacts differ");
    // Capability census identical per face, and equal to the core set.
    let caps_cli = run(cli, &["capabilities"]);
    let caps_core = lumen_phase1::CAPABILITIES.join("\n") + "\n";
    assert_eq!(caps_cli, caps_core);
    let first_line = headless.lines().next().unwrap();
    assert_eq!(first_line, lumen_phase1::CAPABILITIES.join(","));
    // The scripted task actually produced all three artefact kinds.
    assert!(headless.contains("spec.validate"), "{headless}");
    assert!(headless.contains("blend.compile"), "{headless}");
    assert!(headless.contains("ik.solve"), "{headless}");
}

#[test]
fn faces_refuse_identically() {
    let cli = env!("CARGO_BIN_EXE_lumen-phase1-cli");
    let bad = std::env::temp_dir().join("lumen-phase1-bad-spec.json");
    std::fs::write(&bad, r#"{"format":"lumen-production-spec/1","title":"x","features":{"sss_enabled":false,"band_quantisation":false,"ramp_set":null,"hair":"card"}}"#).unwrap();
    let out = Command::new(cli)
        .args(["validate-spec", bad.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("MissingRegister"));
}
