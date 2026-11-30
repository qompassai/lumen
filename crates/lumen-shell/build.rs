//! Build script: compiles the shell's Slint UI (estate pin
//! Slint 1.19.1) into the `lumen-shell` binary.

fn main() {
    slint_build::compile("ui/shell.slint").expect("ui/shell.slint compiles");
}
