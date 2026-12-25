//! The shared scripted-task language every face speaks, one
//! command per line:
//!   capabilities
//!   rig-variant <bone> <parent|->
//!   gizmo <bone> <dx> <dy> <dz>
//!   paint <vertex> <bone> <weight_milli>
//!   corrective <pose> <channel> <delta_milli>
//!   ik-author <name> <x> <y> <z>
//!   retime <track> <start_us>
//!   undo | redo
//!   doc-hash | op-log | viewport
//! Blank lines and `#` comments are ignored.

use crate::editor::{Editor, EditorCommand};

fn num<T: std::str::FromStr>(s: &str, what: &str) -> Result<T, String> {
    s.parse::<T>().map_err(|_| format!("EditorBadNumber: {what} {s:?} does not parse"))
}

/// Execute one script line; returns the line the face prints.
pub fn run_line(ed: &mut Editor, line: &str) -> Option<Result<String, String>> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let parts: Vec<&str> = line.split_whitespace().collect();
    let result = (|| -> Result<String, String> {
        let need = |n: usize| -> Result<(), String> {
            if parts.len() == n {
                Ok(())
            } else {
                Err(format!("EditorBadArity: {:?} takes {} args", parts[0], n - 1))
            }
        };
        match parts[0] {
            "capabilities" => Ok(ed.capabilities().join(",")),
            "op-log" => Ok(ed.op_log.join(";")),
            "doc-hash" => Ok(ed.doc.hash()),
            "viewport" => Ok(ed.doc.viewport_model()),
            "undo" => ed.execute(&EditorCommand::Undo),
            "redo" => ed.execute(&EditorCommand::Redo),
            "rig-variant" => {
                need(3)?;
                let parent = if parts[2] == "-" { None } else { Some(parts[2].to_string()) };
                ed.execute(&EditorCommand::RigVariant { bone: parts[1].into(), parent })
            }
            "gizmo" => {
                need(5)?;
                ed.execute(&EditorCommand::GizmoTransform {
                    bone: parts[1].into(),
                    delta_milli: [num(parts[2], "dx")?, num(parts[3], "dy")?, num(parts[4], "dz")?],
                })
            }
            "paint" => {
                need(4)?;
                ed.execute(&EditorCommand::WeightPaint {
                    vertex: num(parts[1], "vertex")?,
                    bone: parts[2].into(),
                    weight_milli: num(parts[3], "weight")?,
                })
            }
            "corrective" => {
                need(4)?;
                ed.execute(&EditorCommand::CorrectiveAuthor {
                    pose: parts[1].into(),
                    channel: parts[2].into(),
                    delta_milli: num(parts[3], "delta")?,
                })
            }
            "ik-author" => {
                need(5)?;
                ed.execute(&EditorCommand::IkAuthor {
                    name: parts[1].into(),
                    target_milli: [num(parts[2], "x")?, num(parts[3], "y")?, num(parts[4], "z")?],
                })
            }
            "retime" => {
                need(3)?;
                ed.execute(&EditorCommand::BlendRetime {
                    track: num(parts[1], "track")?,
                    start_us: num(parts[2], "start_us")?,
                })
            }
            other => Err(format!("EditorUnknownCommand: {other:?}")),
        }
    })();
    Some(result)
}

pub fn run_script(ed: &mut Editor, script: &str) -> Vec<Result<String, String>> {
    script.lines().filter_map(|l| run_line(ed, l)).collect()
}

/// Map an MCP tool call (name + JSON args) onto the same stack.
pub fn mcp_call(ed: &mut Editor, name: &str, args: &serde_json::Value) -> Result<String, String> {
    let g = |k: &str| args.get(k).ok_or_else(|| format!("EditorMissingArg: {k}"));
    let gs = |k: &str| -> Result<String, String> {
        Ok(g(k)?.as_str().ok_or("EditorBadArgType")?.to_string())
    };
    let gi = |k: &str| -> Result<i64, String> { Ok(g(k)?.as_i64().ok_or("EditorBadArgType")?) };
    let cmd = match name {
        "editor.rig-variant" => EditorCommand::RigVariant {
            bone: gs("bone")?,
            parent: args.get("parent").and_then(|v| v.as_str()).map(|s| s.to_string()),
        },
        "editor.gizmo-transform" => EditorCommand::GizmoTransform {
            bone: gs("bone")?,
            delta_milli: [gi("dx")?, gi("dy")?, gi("dz")?],
        },
        "editor.weight-paint" => EditorCommand::WeightPaint {
            vertex: gi("vertex")? as u32,
            bone: gs("bone")?,
            weight_milli: gi("weight_milli")?,
        },
        "editor.corrective-author" => EditorCommand::CorrectiveAuthor {
            pose: gs("pose")?,
            channel: gs("channel")?,
            delta_milli: gi("delta_milli")?,
        },
        "editor.ik-author" => EditorCommand::IkAuthor {
            name: gs("name")?,
            target_milli: [gi("x")?, gi("y")?, gi("z")?],
        },
        "editor.blend-retime" => EditorCommand::BlendRetime {
            track: gi("track")? as usize,
            start_us: gi("start_us")?,
        },
        "editor.undo" => EditorCommand::Undo,
        "editor.redo" => EditorCommand::Redo,
        other => return Err(format!("EditorUnknownTool: {other:?}")),
    };
    ed.execute(&cmd)
}
