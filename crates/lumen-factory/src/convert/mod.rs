//! Converter registry (format bridges landing in lumen-factory).
//!
//! | Converter | Source → target | Stage |
//! |---|---|---|
//! | `pmx-import/1` | PMX 2.0/2.1 → census record + canonical GLB | Stage 1 (this tree) |
//! | `gltf-import/1` | Stage 1 GLB → `torogao-mmd-ingest/1` record | Stage 2 (Route A, D-633) |
//! | `gltf-rig/1` | Stage 1 GLB → `lumen-rig/1` rig document | G-1 bridge (2026-12-01) |
//! | `vmd-import/1` | VMD motion → torogao-motion-clip/1 | Stage 2 remainder — not built here |
//! | `normals-from-proxy/1` | proxy normals → mesh normals (`normals`) | landed; converter contract + read-back census in `contract` |

pub mod contract;
pub mod gltf;
pub mod normals;
pub mod pmx;
