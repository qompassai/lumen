//! lumen-factory CLI.
//!
//! Contract summary:
//! - `base --out <path.glb>` builds the procedural base and writes a GLB.
//! - `blend --emotions <path> --out <path.glb>` builds the base with
//!   morph targets composed from the emotion templates at `<path>`
//!   (head primitive only) and writes a GLB.
//! - `build --identity <record.json> --emotions <path> --out <model.glb>
//!   [--toon] [--params <file.json|file.toml>]` projects an identity
//!   record into a textured character GLB, optionally driven by a
//!   parameter record instead of the identity-derived parameters.
//! - `params --identity <record.json> --out <params.json|.toml>` derives
//!   a parameter record from an identity record.
//! - `ingest --art-dir <dir> --companion <name> --out <record.json>`
//!   ingests canonical companion art into an identity record.
//! - `inspect --in <path.glb>` parse-back validates a GLB and prints its
//!   structural summary, including morph target names when present.
//! - `vrm-inspect --in <file.vrm>` prints the VRM summary (flavor, meta,
//!   humanoid bones, expressions, derived proportions).
//! - `vrm-wrap --in <glb> --name <model name> --out <file.vrm>` wraps a
//!   factory GLB as a VRM 1.0 file (VRMC_vrm humanoid + expressions).
//! - `fidelity --sprite <png> --glb <file.glb> --skin <#hex>
//!   --hair <#hex> [--grid N]` measures sprite->3D fidelity
//!   (silhouette IoU + landmark delta, G-L2) and prints the JSON
//!   report.
//! - `validate --in <file.glb|.vrm> [--json]` runs the Phase 4
//!   structural validator and prints its JSON report to stdout; the
//!   exit code is nonzero when the report does not pass.
//! - `amplitudes --in <file.glb> [--check <table.json>]` measures
//!   the GLB's morph-target displacement amplitudes plus the
//!   canonical channel amplitudes (GAP-11-1) and prints the
//!   amplitude table as JSON; with `--check`, the printed table is
//!   the recorded one and the exit code is nonzero on drift.
//! - Failures are typed errors printed to stderr with a nonzero exit.

#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use lumen_factory::base::build_base_mesh;
use lumen_factory::blend::{compose_targets, load_templates};
use lumen_factory::gltf::{MorphTarget, parse_glb, write_glb, write_glb_with_texture};
use lumen_factory::identity::{ingest, load_record};
use lumen_factory::lod::{bake_mobile, build_lod_chain};
use lumen_factory::params::ParameterRecord;
use lumen_factory::project::{BuildOptions, build_character, build_character_with_params};
use lumen_factory::validate::validate_bytes;
use lumen_factory::vrm::{WrapMeta, inspect_vrm, wrap_as_vrm};
use lumen_factory::{FactoryError, sha256_hex};

#[derive(Parser)]
#[command(name = "lumen-factory", version, about = "Lumen sprite-to-3D factory")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Measure morph-target + channel displacement amplitudes of
    /// a GLB (GAP-11-1), or check it against a recorded table.
    Amplitudes {
        /// Input GLB path.
        #[arg(long = "in")]
        input: PathBuf,
        /// Optional recorded amplitude table: check the GLB (and
        /// the channel fields) against it instead of measuring.
        #[arg(long)]
        check: Option<PathBuf>,
    },
    /// Build the base mesh, its LOD chain, and the mobile bake.
    Lod {
        /// Output directory for <name>.glb, <name>_LOD1.glb,
        /// <name>_LOD2.glb, and <name>_mobile.glb.
        #[arg(long)]
        out_dir: PathBuf,
        /// Base file name (default `base`).
        #[arg(long, default_value = "base")]
        name: String,
        /// Mobile atlas size: 1024 or 2048 only.
        #[arg(long, default_value_t = 1024)]
        atlas_size: u32,
        /// Optional source albedo atlas (PNG/JPEG): its per-part
        /// UV regions are resampled into the mobile atlas. Without
        /// it the atlas is left white (named skip).
        #[arg(long)]
        texture: Option<PathBuf>,
    },
    /// Build the procedural base mesh and write it as a GLB.
    Base {
        /// Output GLB path.
        #[arg(long)]
        out: PathBuf,
    },
    /// Build the base mesh with composed blendshape morph targets.
    Blend {
        /// Path to the emotion templates JSON.
        #[arg(long)]
        emotions: PathBuf,
        /// Output GLB path.
        #[arg(long)]
        out: PathBuf,
    },
    /// Project an identity record into a textured character GLB.
    Build {
        /// Path to the emotion templates JSON.
        #[arg(long)]
        emotions: PathBuf,
        /// Path to the identity record JSON.
        #[arg(long)]
        identity: PathBuf,
        /// Output GLB path.
        #[arg(long)]
        out: PathBuf,
        /// Optional parameter record (.json or .toml) driving the
        /// build instead of the identity-derived parameters.
        #[arg(long)]
        params: Option<PathBuf>,
        /// Apply the demo_toon grade to the atlas.
        #[arg(long)]
        toon: bool,
        /// Write the ramp/toon material configuration into the GLB
        /// mesh extras (`lumen_toon`).
        #[arg(long)]
        ramp: bool,
    },
    /// Derive a parameter record from an identity record.
    Params {
        /// Path to the identity record JSON.
        #[arg(long)]
        identity: PathBuf,
        /// Output parameter record path (.json or .toml).
        #[arg(long)]
        out: PathBuf,
        /// Optional VRM file: derive body proportions from its
        /// humanoid skeleton instead of the identity record.
        #[arg(long)]
        vrm: Option<PathBuf>,
    },
    /// Ingest canonical companion art into an identity record.
    Ingest {
        /// Art root directory (contains companions/ and expressions/).
        #[arg(long)]
        art_dir: PathBuf,
        /// Companion name (art file prefix).
        #[arg(long)]
        companion: String,
        /// Output identity record JSON path.
        #[arg(long)]
        out: PathBuf,
    },
    /// Parse-back inspect a GLB and print its structural summary.
    /// Run the genstudio generation pipeline (image in, textured
    /// GLB out) through lumen's own stages: the TRELLIS.2 stage
    /// driver, the face-budget decimation, and the box-unwrap
    /// projection bake. See `lumen_factory::genstudio`.
    Genstudio {
        /// Input image path (the conditioning view).
        #[arg(long)]
        image: PathBuf,
        /// Output GLB path.
        #[arg(long)]
        out: PathBuf,
        /// Python interpreter for the runner.
        #[arg(long)]
        python: PathBuf,
        /// Runner script path (default: the in-tree driver).
        #[arg(long)]
        runner: Option<PathBuf>,
        /// Scratch directory for the runner's raw GLB + record
        /// (default: `<out>.work` beside the output).
        #[arg(long)]
        work_dir: Option<PathBuf>,
        /// Optional report JSON path (the report is always
        /// printed to stdout as well).
        #[arg(long)]
        report: Option<PathBuf>,
        /// Seed for the sparse-structure stage.
        #[arg(long, default_value_t = 56)]
        seed_structure: i64,
        /// Seed for the shape stages.
        #[arg(long, default_value_t = 42)]
        seed_shape: i64,
        /// Face budget (0 keeps generated density).
        #[arg(long, default_value_t = 200_000)]
        target_faces: usize,
        /// Texture atlas edge length in texels.
        #[arg(long, default_value_t = 2048)]
        texture_size: usize,
        /// Let the runner use any CUDA device (default: the
        /// A6000 only).
        #[arg(long)]
        allow_any_device: bool,
    },
    Inspect {
        /// Input GLB path.
        #[arg(long = "in")]
        input: PathBuf,
    },
    /// Inspect a VRM file and print its summary.
    VrmInspect {
        /// Input VRM path.
        #[arg(long = "in")]
        input: PathBuf,
    },
    /// Structurally validate a GLB/VRM export (Phase 4 gate).
    Validate {
        /// Input GLB/VRM path.
        #[arg(long = "in")]
        input: PathBuf,
        /// Emit the report as JSON (the report is always JSON; the
        /// flag is accepted for call-site clarity).
        #[arg(long)]
        json: bool,
    },
    /// Measure sprite->3D fidelity (silhouette IoU + landmark
    /// delta) of a GLB against its source sprite (G-L2).
    Fidelity {
        /// Source sprite PNG (alpha silhouette + identity
        /// segmentation anchors).
        #[arg(long)]
        sprite: PathBuf,
        /// GLB artifact to measure.
        #[arg(long)]
        glb: PathBuf,
        /// Identity record JSON: supplies the palette anchors
        /// and the stored sprite measurements (landmark leg
        /// reads the record; the sprite supplies the silhouette).
        #[arg(long)]
        identity: Option<PathBuf>,
        /// Skin anchor hex from the identity record palette
        /// (required without --identity).
        #[arg(long)]
        skin: Option<String>,
        /// Hair anchor hex from the identity record palette
        /// (required without --identity).
        #[arg(long)]
        hair: Option<String>,
        /// Silhouette lattice edge (default 256).
        #[arg(long)]
        grid: Option<u32>,
    },
    /// Wrap a factory GLB as a VRM 1.0 file.
    VrmWrap {
        /// Input GLB path.
        #[arg(long = "in")]
        input: PathBuf,
        /// Model name for the VRM meta block.
        #[arg(long)]
        name: String,
        /// Output VRM path.
        #[arg(long)]
        out: PathBuf,
    },
}

fn run() -> Result<(), FactoryError> {
    let cli = Cli::parse();
    match cli.command {
        Commands::Lod {
            out_dir,
            name,
            atlas_size,
            texture,
        } => {
            let mesh = build_base_mesh()?;
            let chain = build_lod_chain(&mesh)?;
            let source = match &texture {
                Some(path) => Some(std::fs::read(path)?),
                None => None,
            };
            let bake = bake_mobile(&mesh, atlas_size, source.as_deref())?;
            std::fs::create_dir_all(&out_dir)?;
            let write_named = |file: &str, bytes: &[u8]| -> Result<(), FactoryError> {
                std::fs::write(out_dir.join(file), bytes)?;
                Ok(())
            };
            write_named(&format!("{name}.glb"), &write_glb(&mesh, &[])?)?;
            write_named(&format!("{name}_LOD1.glb"), &write_glb(&chain.lod1, &[])?)?;
            write_named(&format!("{name}_LOD2.glb"), &write_glb(&chain.lod2, &[])?)?;
            write_named(
                &format!("{name}_mobile.glb"),
                &write_glb_with_texture(&bake.mesh, &[], Some(&bake.atlas_png))?,
            )?;
            let mut totals = [0usize; 3];
            for report in &chain.reports {
                totals[0] += report.lod0_triangles;
                totals[1] += report.lod1_triangles;
                totals[2] += report.lod2_triangles;
                println!(
                    "part {}: lod0={} lod1={} lod2={} lod1_err_mean={:.4}% lod1_err_max={:.4}% lod2_err_mean={:.4}% lod2_err_max={:.4}%",
                    report.name,
                    report.lod0_triangles,
                    report.lod1_triangles,
                    report.lod2_triangles,
                    report.lod1_mean_error_percent,
                    report.lod1_max_error_percent,
                    report.lod2_mean_error_percent,
                    report.lod2_max_error_percent
                );
            }
            println!(
                "totals: lod0={} lod1={} lod2={}",
                totals[0], totals[1], totals[2]
            );
            println!(
                "mobile_materials: {} -> {}",
                bake.materials_before, bake.materials_after
            );
            println!(
                "mobile_draws: {} -> {}",
                bake.materials_before, bake.materials_after
            );
            println!("atlas_size: {}", bake.atlas_size);
            println!(
                "texture_source: {}",
                texture
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "none (white atlas; UV repack + merge only)".to_string())
            );
            println!("out_dir: {}", out_dir.display());
            Ok(())
        }
        Commands::Base { out } => {
            let mesh = build_base_mesh()?;
            let bytes = write_glb(&mesh, &[])?;
            std::fs::write(&out, &bytes)?;
            let vertex_count: usize = mesh.parts.iter().map(|p| p.vertices.len()).sum();
            let index_count: usize = mesh.parts.iter().map(|p| p.indices.len()).sum();
            println!("joints: {}", mesh.joints.len());
            println!("parts: {}", mesh.parts.len());
            println!("vertices: {vertex_count}");
            println!("indices: {index_count}");
            println!("head_vertices: {}", mesh.head_masks.len());
            println!("glb_bytes: {}", bytes.len());
            println!("sha256: {}", sha256_hex(&bytes));
            println!("out: {}", out.display());
            Ok(())
        }
        Commands::Blend { emotions, out } => {
            let mesh = build_base_mesh()?;
            let templates = load_templates(&emotions)?;
            let head = mesh
                .parts
                .iter()
                .find(|part| part.name == "head")
                .ok_or_else(|| FactoryError::MeshInvalid("head part missing".to_string()))?;
            let head_positions: Vec<[f32; 3]> =
                head.vertices.iter().map(|vertex| vertex.position).collect();
            let composed = compose_targets(&templates, &head_positions, &mesh.head_masks)?;
            let target_names: Vec<String> = composed.iter().map(|(name, _)| name.clone()).collect();
            let morph_targets: Vec<MorphTarget> = composed
                .into_iter()
                .map(|(name, deltas)| MorphTarget { deltas, name })
                .collect();
            let bytes = write_glb(&mesh, &morph_targets)?;
            std::fs::write(&out, &bytes)?;
            println!("emotions: {}", templates.emotions.len());
            println!(
                "referenced_channels: {}",
                templates
                    .referenced_channels()
                    .into_iter()
                    .collect::<Vec<_>>()
                    .join(",")
            );
            println!("head_vertices: {}", head_positions.len());
            println!("targets: {}", target_names.len());
            println!("target_names: {}", target_names.join(","));
            println!("glb_bytes: {}", bytes.len());
            println!("sha256: {}", sha256_hex(&bytes));
            println!("out: {}", out.display());
            Ok(())
        }
        Commands::Build {
            emotions,
            identity,
            out,
            params,
            toon,
            ramp,
        } => {
            let record = load_record(&identity)?;
            let templates = load_templates(&emotions)?;
            let (bytes, params_hash) = match &params {
                Some(params_path) => {
                    let parameter_record = ParameterRecord::load(params_path)?;
                    let hash = parameter_record.record_hash.clone();
                    let bytes = build_character_with_params(
                        &record,
                        &templates,
                        &parameter_record,
                        BuildOptions { ramp, toon },
                    )?;
                    (bytes, Some(hash))
                }
                None => (
                    build_character(&record, &templates, BuildOptions { ramp, toon })?,
                    None,
                ),
            };
            std::fs::write(&out, &bytes)?;
            println!("companion: {}", record.companion);
            println!("record_hash: {}", record.record_hash);
            if let Some(hash) = &params_hash {
                println!("params_hash: {hash}");
            }
            println!("toon: {toon}");
            println!("ramp: {ramp}");
            println!("glb_bytes: {}", bytes.len());
            println!("sha256: {}", sha256_hex(&bytes));
            println!("out: {}", out.display());
            Ok(())
        }
        Commands::Params { identity, out, vrm } => {
            let record = load_record(&identity)?;
            let params = match &vrm {
                Some(path) => {
                    let bytes = std::fs::read(path)?;
                    let summary = inspect_vrm(&bytes)?;
                    let proportions = summary.proportions.ok_or_else(|| {
                        FactoryError::BadParam(format!(
                            "VRM {} maps no hips/head bones; proportions unavailable",
                            path.display()
                        ))
                    })?;
                    println!("proportions_source: vrm {}", path.display());
                    ParameterRecord::from_identity_with_vrm_proportions(&record, &proportions)?
                }
                None => ParameterRecord::from_identity(&record)?,
            };
            if out.extension().and_then(|e| e.to_str()) == Some("toml") {
                std::fs::write(&out, params.to_toml()?)?;
            } else {
                std::fs::write(&out, format!("{}\n", params.canonical_json()?))?;
            }
            println!("companion: {}", params.companion);
            println!("head_scale: {:.6}", params.proportions.head_scale);
            println!("torso_scale: {:.6}", params.proportions.torso_scale);
            println!("leg_scale: {:.6}", params.proportions.leg_scale);
            println!("record_hash: {}", params.record_hash);
            println!("out: {}", out.display());
            Ok(())
        }
        Commands::Ingest {
            art_dir,
            companion,
            out,
        } => {
            let record = ingest(&art_dir, &companion)?;
            let json = record.canonical_json()?;
            std::fs::write(&out, format!("{json}\n"))?;
            println!("companion: {}", record.companion);
            println!("sources: {}", record.sources.len());
            println!("hair: {}", record.palette.hair.hex);
            println!("skin: {}", record.palette.skin.hex);
            println!(
                "eye: {}",
                record
                    .palette
                    .eye
                    .as_ref()
                    .map(|c| c.hex.clone())
                    .unwrap_or_else(|| "none".to_string())
            );
            println!(
                "lips: {}",
                record
                    .palette
                    .lips
                    .as_ref()
                    .map(|c| c.hex.clone())
                    .unwrap_or_else(|| "none".to_string())
            );
            println!(
                "outfit: {}",
                record
                    .palette
                    .outfit
                    .iter()
                    .map(|c| c.hex.clone())
                    .collect::<Vec<_>>()
                    .join(",")
            );
            println!("head_ratio: {:.4}", record.proportions.head_ratio);
            println!("torso_ratio: {:.4}", record.proportions.torso_ratio);
            println!("leg_ratio: {:.4}", record.proportions.leg_ratio);
            println!("record_hash: {}", record.record_hash);
            println!("out: {}", out.display());
            Ok(())
        }
        Commands::Genstudio {
            image,
            out,
            python,
            runner,
            work_dir,
            report,
            seed_structure,
            seed_shape,
            target_faces,
            texture_size,
            allow_any_device,
        } => {
            let work_dir = work_dir.unwrap_or_else(|| {
                let mut dir = out.clone();
                dir.set_extension("work");
                dir
            });
            let params = lumen_factory::genstudio::GenstudioParams {
                runner_script: runner
                    .unwrap_or_else(lumen_factory::genstudio::default_runner_script),
                python,
                image_path: image,
                out_path: out.clone(),
                work_dir,
                seed_structure,
                seed_shape,
                target_faces,
                texture_size,
                allow_any_device,
            };
            let report_value = lumen_factory::genstudio::run(&params)?;
            let text = serde_json::to_string_pretty(&report_value)?;
            if let Some(report_path) = &report {
                std::fs::write(report_path, format!("{text}\n"))?;
            }
            println!("{text}");
            println!("out: {}", out.display());
            Ok(())
        }
        Commands::Inspect { input } => {
            let bytes = std::fs::read(&input)?;
            let summary = parse_glb(&bytes)?;
            println!("nodes: {}", summary.node_count);
            println!("joints: {}", summary.joint_count);
            println!("meshes: {}", summary.mesh_count);
            println!("primitives: {}", summary.primitive_count);
            println!("vertices: {}", summary.vertex_count);
            println!("indices: {}", summary.index_count);
            println!("target_count: {}", summary.target_names.len());
            println!("targets: {}", summary.target_names.join(","));
            println!("weight_sum_min: {:.6}", summary.weight_sum_min);
            println!("weight_sum_max: {:.6}", summary.weight_sum_max);
            println!("sha256: {}", sha256_hex(&bytes));
            Ok(())
        }
        Commands::VrmInspect { input } => {
            let bytes = std::fs::read(&input)?;
            let summary = inspect_vrm(&bytes)?;
            println!("flavor: {}", summary.flavor);
            println!(
                "spec_version: {}",
                summary.spec_version.as_deref().unwrap_or("none")
            );
            println!("name: {}", summary.meta.name.as_deref().unwrap_or("none"));
            println!(
                "version: {}",
                summary.meta.version.as_deref().unwrap_or("none")
            );
            println!(
                "authors: {}",
                if summary.meta.authors.is_empty() {
                    "none".to_string()
                } else {
                    summary.meta.authors.join(",")
                }
            );
            println!(
                "license_url: {}",
                summary.meta.license_url.as_deref().unwrap_or("none")
            );
            println!("nodes: {}", summary.node_count);
            println!("bones: {}", summary.humanoid_bones.len());
            println!(
                "bone_map: {}",
                summary
                    .humanoid_bones
                    .iter()
                    .map(|(bone, node)| format!("{bone}={node}"))
                    .collect::<Vec<_>>()
                    .join(",")
            );
            println!(
                "expressions_preset: {}",
                summary
                    .preset_expressions
                    .iter()
                    .map(|e| e.name.clone())
                    .collect::<Vec<_>>()
                    .join(",")
            );
            println!(
                "expressions_custom: {}",
                summary
                    .custom_expressions
                    .iter()
                    .map(|e| e.name.clone())
                    .collect::<Vec<_>>()
                    .join(",")
            );
            match summary.proportions {
                Some(p) => {
                    println!("total_height: {:.4}", p.total_height);
                    println!("head_ratio: {:.4}", p.head_ratio);
                    println!("torso_ratio: {:.4}", p.torso_ratio);
                    println!("leg_ratio: {:.4}", p.leg_ratio);
                }
                None => println!("proportions: none"),
            }
            println!("sha256: {}", sha256_hex(&bytes));
            Ok(())
        }
        Commands::Validate { input, json: _ } => {
            let bytes = std::fs::read(&input)?;
            let report = validate_bytes(&bytes, &input.display().to_string());
            let rendered = serde_json::to_string_pretty(&report)
                .map_err(|e| FactoryError::InvalidGlb(format!("report render: {e}")))?;
            println!("{rendered}");
            if report.pass {
                Ok(())
            } else {
                let failed: Vec<&str> = report
                    .checks
                    .iter()
                    .filter(|check| !check.pass)
                    .map(|check| check.name.as_str())
                    .collect();
                Err(FactoryError::InvalidGlb(format!(
                    "validation failed: {}",
                    failed.join(", ")
                )))
            }
        }
        Commands::Fidelity {
            sprite,
            glb,
            identity,
            skin,
            hair,
            grid,
        } => {
            let img = image::open(&sprite)
                .map_err(|e| FactoryError::BadParam(format!("sprite does not decode: {e}")))?
                .to_rgba8();
            let bytes = std::fs::read(&glb)?;
            let grid = grid.unwrap_or(lumen_factory::fidelity::DEFAULT_GRID);
            let report = match &identity {
                Some(path) => {
                    let record = load_record(path)?;
                    let meas = record.sprite_measurements;
                    lumen_factory::fidelity::measure_fidelity_measured(
                        &img,
                        &bytes,
                        &meas,
                        "identity_record",
                        grid,
                    )?
                }
                None => {
                    let (Some(skin), Some(hair)) = (skin, hair) else {
                        return Err(FactoryError::BadParam(
                            "fidelity without --identity requires --skin and --hair".to_string(),
                        ));
                    };
                    lumen_factory::fidelity::measure_fidelity(&img, &bytes, &skin, &hair, grid)?
                }
            };
            let rendered = serde_json::to_string_pretty(&report)
                .map_err(|e| FactoryError::InvalidGlb(format!("report render: {e}")))?;
            println!("{rendered}");
            Ok(())
        }
        Commands::Amplitudes { input, check } => {
            let bytes = std::fs::read(&input)?;
            let name = input
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            match &check {
                Some(table_path) => {
                    let text = std::fs::read_to_string(table_path)?;
                    let table = lumen_factory::amplitudes::AmplitudeTable::from_json(&text)?;
                    table.check(&bytes)?;
                    println!("{}", table.to_json()?);
                    println!("amplitudes: OK (within {} m)", table.tolerance_m);
                    Ok(())
                }
                None => {
                    let table = lumen_factory::amplitudes::AmplitudeTable::measure(&bytes, &name)?;
                    println!("{}", table.to_json()?);
                    Ok(())
                }
            }
        }
        Commands::VrmWrap { input, name, out } => {
            let bytes = std::fs::read(&input)?;
            let wrapped = wrap_as_vrm(&bytes, &WrapMeta::new(&name))?;
            std::fs::write(&out, &wrapped)?;
            let summary = inspect_vrm(&wrapped)?;
            println!("flavor: {}", summary.flavor);
            println!("name: {}", summary.meta.name.as_deref().unwrap_or("none"));
            println!("bones: {}", summary.humanoid_bones.len());
            println!("expressions_preset: {}", summary.preset_expressions.len());
            println!("expressions_custom: {}", summary.custom_expressions.len());
            println!("glb_bytes: {}", wrapped.len());
            println!("sha256: {}", sha256_hex(&wrapped));
            println!("out: {}", out.display());
            Ok(())
        }
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("lumen-factory: {error}");
            ExitCode::FAILURE
        }
    }
}
