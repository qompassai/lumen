//! Determinism: twin runs are byte-identical, at the library level
//! and through the CLI, and both text formats round-trip exactly.

use boneguide::{build, parse_guide, parse_rig};
use std::process::{Command, Stdio};

const GUIDE: &str = "\
boneguide-guide/1
armature=Armature
mode=create
primary=+Y
secondary=+Z
bend=0.500000
up=(0.000000,0.000000,1.000000)
joint_end=none
parent=none
symmetry=X
side_preset=SUFFIX_DOT_L_R
add_controls=true
points=4
p=(0.500000,0.000000,0.000000)
p=(0.800000,1.000000,0.000000)
p=(0.800000,2.000000,0.000000)
p=(0.500000,3.000000,0.000000)
orientation=none
";

fn run_cli(args: &[&str], input: &str) -> (String, String, i32) {
    static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let serial = COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let path = std::env::temp_dir().join(format!(
        "boneguide-determinism-{}-{}.guide",
        std::process::id(),
        serial
    ));
    std::fs::write(&path, input).expect("write temp guide");
    let output = Command::new(env!("CARGO_BIN_EXE_boneguide"))
        .args(args)
        .arg(&path)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("run boneguide CLI");
    (
        String::from_utf8(output.stdout).expect("stdout utf8"),
        String::from_utf8(output.stderr).expect("stderr utf8"),
        output.status.code().unwrap_or(-1),
    )
}

#[test]
fn twin_builds_are_byte_identical() {
    let guide = parse_guide(GUIDE).expect("guide parses");
    let first = build(&guide).expect("builds").to_text();
    let second = build(&guide).expect("builds").to_text();
    assert_eq!(first, second);
}

#[test]
fn cli_twin_runs_are_byte_identical() {
    let (out1, err1, code1) = run_cli(&["build"], GUIDE);
    let (out2, err2, code2) = run_cli(&["build"], GUIDE);
    assert_eq!(code1, 0, "stderr: {err1}");
    assert_eq!(code2, 0, "stderr: {err2}");
    assert_eq!(out1, out2);
    assert!(out1.starts_with("boneguide-rig/1\n"));
}

#[test]
fn guide_text_round_trips() {
    let guide = parse_guide(GUIDE).expect("guide parses");
    assert_eq!(guide.to_text(), GUIDE);
}

#[test]
fn rig_text_round_trips_through_emit() {
    let guide = parse_guide(GUIDE).expect("guide parses");
    let rig_text = build(&guide).expect("builds").to_text();
    let reparsed = parse_rig(&rig_text).expect("rig parses");
    assert_eq!(reparsed.to_text(), rig_text);
    let (out, err, code) = run_cli(&["emit"], &rig_text);
    assert_eq!(code, 0, "stderr: {err}");
    assert_eq!(out, rig_text);
}
