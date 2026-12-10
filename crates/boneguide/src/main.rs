//! The `boneguide` command: the code route's front end.
//!
//! `boneguide build <guide>` reads one `boneguide-guide/1` file and
//! writes the `boneguide-rig/1` specification to stdout.
//! `boneguide detect <guide>` reads a detect-mode guide (a snapshot
//! plus a selection) and writes the detected chain data.
//! `boneguide emit <rig>` re-emits a `boneguide-rig/1` file in
//! canonical form. Refusals print one named error line to stderr and
//! exit nonzero; nothing is ever half-written to stdout.

use std::process::ExitCode;

fn read_file(path: &str) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|err| format!("cannot read {path}: {err}"))
}

fn run() -> Result<String, String> {
    let args: Vec<String> = std::env::args().collect();
    let (command, path) = match (args.get(1), args.get(2)) {
        (Some(command), Some(path)) if args.len() == 3 => (command.as_str(), path.as_str()),
        _ => {
            return Err("usage: boneguide <build|detect|emit> <file>".to_string());
        }
    };
    let text = read_file(path)?;
    match command {
        "build" => {
            let guide = boneguide::parse_guide(&text).map_err(|e| e.to_string())?;
            let rig = boneguide::build(&guide).map_err(|e| e.to_string())?;
            Ok(rig.to_text())
        }
        "detect" => {
            let guide = boneguide::parse_guide(&text).map_err(|e| e.to_string())?;
            let detection = boneguide::detect_chain(&guide.existing, &guide.targets)
                .map_err(|e| e.to_string())?;
            let mut out = String::new();
            out.push_str("valid=true\n");
            out.push_str(&format!(
                "bones={}\n",
                detection
                    .bone_names
                    .iter()
                    .map(|n| boneguide::spec::escape_name(n))
                    .collect::<Vec<_>>()
                    .join(",")
            ));
            out.push_str(&format!("primary={}\n", detection.primary.to_text()));
            out.push_str(&format!("secondary={}\n", detection.secondary.to_text()));
            out.push_str(&format!("points={}\n", detection.guide_points.len()));
            for point in &detection.guide_points {
                out.push_str(&format!("p={}\n", boneguide::spec::fmt_vec3(*point)));
            }
            out.push_str(&format!("up={}\n", boneguide::spec::fmt_vec3(detection.up)));
            out.push_str(&format!(
                "chain_end={}\n",
                boneguide::spec::fmt_vec3(detection.chain_end)
            ));
            out.push_str(&format!(
                "center={}\n",
                match detection.center_index {
                    Some(index) => index.to_string(),
                    None => "none".to_string(),
                }
            ));
            out.push_str(&format!(
                "orientation={}\n",
                boneguide::spec::fmt_opt_vec3(detection.orientation_point)
            ));
            Ok(out)
        }
        "emit" => {
            let rig = boneguide::parse_rig(&text).map_err(|e| e.to_string())?;
            Ok(rig.to_text())
        }
        _ => Err("usage: boneguide <build|detect|emit> <file>".to_string()),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(text) => {
            print!("{text}");
            ExitCode::SUCCESS
        }
        Err(message) if message.starts_with("usage:") => {
            eprintln!("{message}");
            ExitCode::from(2)
        }
        Err(message) => {
            eprintln!("boneguide: {message}");
            ExitCode::FAILURE
        }
    }
}
