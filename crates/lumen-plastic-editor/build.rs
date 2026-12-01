//! Build script: compiles the editor's Slint UI (estate pin
//! Slint 1.19.1) into the `lumen-plastic-editor` binary — the
//! same arrangement as `lumen-shell`.

fn main() {
    slint_build::compile("ui/plastic.slint").expect("ui/plastic.slint compiles");
}
