//! Shared scripted language every face speaks, one command per line:
//!   capabilities | doc-hash | op-log | viewport
//!   fixture <target_verts>
//!   set_level <n>
//!   stroke <tool> <cx> <cy> <cz> <radius> <strength> [level <n>]
//!   undo | redo
//! Step 4 lines (identical on every face; they issue the
//! ordinary commands — the census does not grow):
//!   render <w> <h>            -> frame sha256/bytes/covered of the current state
//!   render-to <w> <h> <path>  -> same line; also writes the BMP frame
//!   pointer <tool> <radius> <strength> <x,y;x,y;...>   -> capture at the
//!        fixed VIEW_W x VIEW_H viewport and issue the sculpt command
//!   pointer-capture <tool> <radius> <strength> <x,y;...> -> the recorded
//!        stroke as JSON, no issuance (replay source: stroke-json)
//!   stroke-json <json>        -> issue the sculpt command from recorded
//!        stroke data alone (no pointer read)
//! A `stroke` line builds a one-centre stroke (samples along a
//! short deterministic path) — the same data on every face.
use crate::mesh::{MeshCommand, MeshEditor, RepairCommand, RetopoCommand, Stroke, StrokeSample, Tool, UvCommand, sphere_fixture};
use crate::viewport::{VIEW_H, VIEW_W, Viewport, capture_pointer_stroke, covered_pixels, frame_hash, render_frame};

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
fn parse_points(txt: &str) -> Result<Vec<(f32, f32)>, String> {
    if txt.is_empty() {
        return Ok(Vec::new());
    }
    txt.split(';')
        .map(|pair| {
            let mut it = pair.split(',');
            let x: f32 = num(it.next().unwrap_or(""), "pointer x")?;
            let y: f32 = num(it.next().unwrap_or(""), "pointer y")?;
            Ok((x, y))
        })
        .collect()
}
pub fn run_line(ed: &mut Option<MeshEditor>, line: &str) -> Option<Result<String, String>> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    // stroke-json carries a whole recorded stroke as JSON data
    // (may contain no whitespace, but take the line remainder
    // verbatim regardless).
    if let Some(json) = line.strip_prefix("stroke-json ") {
        let result = (|| -> Result<String, String> {
            let stroke: Stroke = serde_json::from_str(json.trim())
                .map_err(|e| format!("MeshBadStroke: {e}"))?;
            ed.as_mut()
                .ok_or("MeshNoDocument")?
                .execute(&MeshCommand::Sculpt(stroke))
        })();
        return Some(result);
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
            "render" | "render-to" => {
                let e = ed.as_ref().ok_or("MeshNoDocument")?;
                let w: usize = num(parts.get(1).copied().unwrap_or("320"), "render width")?;
                let h: usize = num(parts.get(2).copied().unwrap_or("320"), "render height")?;
                if w == 0 || h == 0 || w > 4096 || h > 4096 {
                    return Err(format!("RenderBadSize: {w}x{h}"));
                }
                let frame = render_frame(&e.doc, w, h);
                let line_out = format!(
                    "frame sha256={} bytes={} covered={}",
                    frame_hash(&frame),
                    frame.len(),
                    covered_pixels(&frame)
                );
                if parts[0] == "render-to" {
                    let path = parts.get(3).copied().ok_or("MeshBadArity: render-to <w> <h> <path>")?;
                    std::fs::write(path, &frame)
                        .map_err(|e2| format!("RenderWriteFailed: {path}: {e2}"))?;
                }
                Ok(line_out)
            }
            "pointer" | "pointer-capture" => {
                let e = ed.as_mut().ok_or("MeshNoDocument")?;
                if parts.len() < 5 {
                    return Err("MeshBadArity: pointer <tool> <radius> <strength> <x,y;...>".into());
                }
                let tool = tool_from(parts[1])?;
                let radius: f32 = num(parts[2], "radius")?;
                let strength: f32 = num(parts[3], "strength")?;
                let points = parse_points(parts[4])?;
                let vp = Viewport::for_doc(&e.doc, VIEW_W, VIEW_H);
                let stroke = capture_pointer_stroke(&e.doc, &vp, tool, &points, radius, strength)?;
                if parts[0] == "pointer-capture" {
                    serde_json::to_string(&stroke).map_err(|e2| format!("MeshBadStroke: {e2}"))
                } else {
                    e.execute(&MeshCommand::Sculpt(stroke))
                }
            }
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
            "head-fixture" => {
                let (e, _lvl) = crate::fixtures::base_head_fixture();
                let h = e.doc.hash();
                *ed = Some(e);
                Ok(h)
            }
            "zzz-fixture" => {
                let e = MeshEditor::new(crate::fixtures::zzz_reference());
                let h = e.doc.hash();
                *ed = Some(e);
                Ok(h)
            }
            "repair" => {
                let e = ed.as_mut().ok_or("MeshNoDocument")?;
                let cmd = match parts.get(1).copied().unwrap_or("") {
                    "merge_duplicates" => RepairCommand::MergeDuplicates { epsilon: num(parts.get(2).copied().unwrap_or("0"), "epsilon")? },
                    "weld" => RepairCommand::Weld { epsilon: num(parts.get(2).copied().unwrap_or("0"), "epsilon")? },
                    "fill_holes" => RepairCommand::FillHoles { max_loop: num(parts.get(2).copied().unwrap_or("1024"), "max_loop")? },
                    "remove_degenerate" => RepairCommand::RemoveDegenerate { epsilon: num(parts.get(2).copied().unwrap_or("0"), "epsilon")? },
                    "fix_normals" => RepairCommand::FixNormals,
                    "make_manifold" => RepairCommand::MakeManifold,
                    other => return Err(format!("MeshUnknownCommand: repair {other:?}")),
                };
                e.execute(&MeshCommand::Repair(cmd))
            }
            "retopo" => {
                let e = ed.as_mut().ok_or("MeshNoDocument")?;
                let cmd = match parts.get(1).copied().unwrap_or("") {
                    "begin" => RetopoCommand::Begin { source_name: parts.get(2).copied().unwrap_or("source").to_string() },
                    "project" => RetopoCommand::Project,
                    "quad_patch" => RetopoCommand::QuadPatch {
                        seed: [num(parts[2], "sx")?, num(parts[3], "sy")?, num(parts[4], "sz")?],
                        rows: num(parts[5], "rows")?, cols: num(parts[6], "cols")?,
                        span_u: num(parts[7], "span_u")?, span_v: num(parts[8], "span_v")?,
                    },
                    "quad_extend" => RetopoCommand::QuadExtend { rows: num(parts.get(2).copied().unwrap_or("1"), "rows")? },
                    "relax" => RetopoCommand::Relax { iterations: num(parts.get(2).copied().unwrap_or("1"), "iterations")? },
                    "commit" => RetopoCommand::Commit { max_verts: match parts.get(2).copied() {
                        None => None,
                        Some(t) => Some(num(t, "max_verts")?),
                    } },
                    other => return Err(format!("MeshUnknownCommand: retopo {other:?}")),
                };
                e.execute(&MeshCommand::Retopo(cmd))
            }
            "uv" => {
                let e = ed.as_mut().ok_or("MeshNoDocument")?;
                let parse_edges = |txt: &str| -> Result<Vec<[u32; 2]>, String> {
                    if txt.is_empty() { return Ok(Vec::new()); }
                    txt.split(',').map(|pair| {
                        let mut it = pair.split(':');
                        let a: u32 = num(it.next().unwrap_or(""), "edge a")?;
                        let b: u32 = num(it.next().unwrap_or(""), "edge b")?;
                        Ok([a, b])
                    }).collect()
                };
                let cmd = match parts.get(1).copied().unwrap_or("") {
                    "seam_mark" => UvCommand::SeamMark { edges: parse_edges(parts.get(2).copied().unwrap_or(""))? },
                    "seam_clear" => {
                        if parts.get(2).copied() == Some("all") {
                            UvCommand::SeamClear { edges: Vec::new(), all: true }
                        } else {
                            UvCommand::SeamClear { edges: parse_edges(parts.get(2).copied().unwrap_or(""))?, all: false }
                        }
                    }
                    "unwrap" => UvCommand::Unwrap { iterations: num(parts.get(2).copied().unwrap_or("0"), "iterations")? },
                    "pack" => UvCommand::Pack { margin: num(parts.get(2).copied().unwrap_or("0.01"), "margin")?,
                        target_resolution: num(parts.get(3).copied().unwrap_or("2048"), "target_resolution")? },
                    "repair" => UvCommand::Repair {
                        defects: parts.get(2).copied().unwrap_or("").split(',').filter(|x| !x.is_empty()).map(|x| x.to_string()).collect(),
                        overlap_groups: Vec::new(),
                    },
                    other => return Err(format!("MeshUnknownCommand: uv {other:?}")),
                };
                e.execute(&MeshCommand::Uv(cmd))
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
    if name.starts_with("mesh.repair.") {
        let rc: RepairCommand = serde_json::from_value(
            args.get("command").cloned().unwrap_or(serde_json::Value::Null))
            .map_err(|e| format!("MeshBadRepairCommand: {e}"))?;
        if rc.name() != name {
            return Err(format!("MeshCommandMismatch: call {name} with {:?}", rc.name()));
        }
        return ed.as_mut().ok_or("MeshNoDocument")?.execute(&MeshCommand::Repair(rc));
    }
    if name.starts_with("mesh.retopo.") {
        let rc: RetopoCommand = serde_json::from_value(
            args.get("command").cloned().unwrap_or(serde_json::Value::Null))
            .map_err(|e| format!("MeshBadRetopoCommand: {e}"))?;
        if rc.name() != name {
            return Err(format!("MeshCommandMismatch: call {name} with {:?}", rc.name()));
        }
        return ed.as_mut().ok_or("MeshNoDocument")?.execute(&MeshCommand::Retopo(rc));
    }
    if name.starts_with("mesh.uv.") {
        let uc: UvCommand = serde_json::from_value(
            args.get("command").cloned().unwrap_or(serde_json::Value::Null))
            .map_err(|e| format!("MeshBadUvCommand: {e}"))?;
        if uc.name() != name {
            return Err(format!("MeshCommandMismatch: call {name} with {:?}", uc.name()));
        }
        return ed.as_mut().ok_or("MeshNoDocument")?.execute(&MeshCommand::Uv(uc));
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
