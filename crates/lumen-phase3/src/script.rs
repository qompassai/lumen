//! Shared scripted language every face speaks, one command per line:
//!   capabilities | doc-hash | op-log | viewport
//!   fixture <target_verts>
//!   set_level <n>
//!   stroke <tool> <cx> <cy> <cz> <radius> <strength> [level <n>]
//!   undo | redo
//! A `stroke` line builds a one-centre stroke (samples along a
//! short deterministic path) — the same data on every face.
use crate::mesh::{MeshCommand, MeshEditor, Stroke, StrokeSample, Tool, sphere_fixture};

fn num<T: std::str::FromStr>(s: &str, what: &str) -> Result<T, String> {
    s.parse::<T>()
        .map_err(|_| format!("MeshBadNumber: {what} {s:?}"))
}
pub fn tool_from(name: &str) -> Result<Tool, String> {
    Ok(match name {
        "draw" => Tool::Draw,
        "smooth" => Tool::Smooth,
        "grab" => Tool::Grab,
        "pinch" => Tool::Pinch,
        "inflate" => Tool::Inflate,
        "scrape" => Tool::Scrape,
        "mask" => Tool::Mask,
        other => return Err(format!("MeshUnknownTool: {other:?}")),
    })
}
pub fn run_line(ed: &mut Option<MeshEditor>, line: &str) -> Option<Result<String, String>> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let parts: Vec<&str> = line.split_whitespace().collect();
    let result = (|| -> Result<String, String> {
        match parts[0] {
            "capabilities" => Ok(crate::mesh::CAPABILITIES.join(",")),
            "fixture" => {
                if parts.len() != 2 {
                    return Err("MeshBadArity: fixture <target>".into());
                }
                let target: usize = num(parts[1], "target")?;
                let e = MeshEditor::new(sphere_fixture(target));
                let h = e.doc.hash();
                *ed = Some(e);
                Ok(h)
            }
            "doc-hash" => Ok(ed.as_ref().ok_or("MeshNoDocument")?.doc.hash()),
            "op-log" => Ok(ed.as_ref().ok_or("MeshNoDocument")?.op_log.join(";")),
            "viewport" => Ok(ed.as_ref().ok_or("MeshNoDocument")?.viewport_model()),
            "set_level" => {
                if parts.len() != 2 {
                    return Err("MeshBadArity: set_level <n>".into());
                }
                let lvl: u8 = num(parts[1], "level")?;
                ed.as_mut()
                    .ok_or("MeshNoDocument")?
                    .execute(&MeshCommand::SetLevel(lvl))
            }
            "undo" => ed
                .as_mut()
                .ok_or("MeshNoDocument")?
                .execute(&MeshCommand::Undo),
            "redo" => ed
                .as_mut()
                .ok_or("MeshNoDocument")?
                .execute(&MeshCommand::Redo),
            "stroke" => {
                if parts.len() < 7 {
                    return Err(
                        "MeshBadArity: stroke <tool> <cx> <cy> <cz> <radius> <strength>".into(),
                    );
                }
                let tool = tool_from(parts[1])?;
                let c = [
                    num(parts[2], "cx")?,
                    num(parts[3], "cy")?,
                    num(parts[4], "cz")?,
                ];
                let radius: f32 = num(parts[5], "radius")?;
                let strength: f32 = num(parts[6], "strength")?;
                let mut level: u8 = 0;
                if parts.len() >= 9 && parts[7] == "level" {
                    level = num(parts[8], "level")?;
                }
                let mut samples = Vec::new();
                for i in 0..4 {
                    let t = i as f32 * 0.03;
                    samples.push(StrokeSample {
                        pos: [c[0] + t, c[1] + t * 0.5, c[2]],
                        radius,
                        strength,
                    });
                }
                let mut s = Stroke::simple(tool, samples);
                s.level = level;
                if tool == Tool::Grab {
                    s.samples = {
                        let mut v = vec![StrokeSample {
                            pos: c,
                            radius,
                            strength,
                        }];
                        v.push(StrokeSample {
                            pos: [c[0] + 0.1, c[1], c[2]],
                            radius,
                            strength,
                        });
                        v
                    };
                }
                ed.as_mut()
                    .ok_or("MeshNoDocument")?
                    .execute(&MeshCommand::Sculpt(s))
            }
            other => Err(format!("MeshUnknownCommand: {other:?}")),
        }
    })();
    Some(result)
}
pub fn mcp_call(
    ed: &mut Option<MeshEditor>,
    name: &str,
    args: &serde_json::Value,
) -> Result<String, String> {
    if name == "mesh.undo" {
        return ed
            .as_mut()
            .ok_or("MeshNoDocument")?
            .execute(&MeshCommand::Undo);
    }
    if name == "mesh.redo" {
        return ed
            .as_mut()
            .ok_or("MeshNoDocument")?
            .execute(&MeshCommand::Redo);
    }
    if name == "mesh.sculpt.set_level" {
        let lvl = args
            .get("level")
            .and_then(|v| v.as_u64())
            .ok_or("MeshBadLevel: arguments.level (u8) required")?;
        if lvl > u8::MAX as u64 {
            return Err(format!("MeshBadLevel: {lvl}"));
        }
        return ed
            .as_mut()
            .ok_or("MeshNoDocument")?
            .execute(&MeshCommand::SetLevel(lvl as u8));
    }
    let tool = match name {
        "mesh.sculpt.draw" => Tool::Draw,
        "mesh.sculpt.smooth" => Tool::Smooth,
        "mesh.sculpt.grab" => Tool::Grab,
        "mesh.sculpt.pinch" => Tool::Pinch,
        "mesh.sculpt.inflate" => Tool::Inflate,
        "mesh.sculpt.scrape" => Tool::Scrape,
        "mesh.sculpt.mask" => Tool::Mask,
        other => return Err(format!("MeshUnknownTool: {other:?}")),
    };
    // Arguments carry a full stroke as data (SPEC SS3.1).
    let stroke: Stroke = serde_json::from_value(
        args.get("stroke")
            .cloned()
            .unwrap_or(serde_json::Value::Null),
    )
    .map_err(|e| format!("MeshBadStroke: {e}"))?;
    if stroke.tool != tool {
        return Err(format!(
            "MeshToolMismatch: call {name} with tool {:?}",
            stroke.tool
        ));
    }
    ed.as_mut()
        .ok_or("MeshNoDocument")?
        .execute(&MeshCommand::Sculpt(stroke))
}
