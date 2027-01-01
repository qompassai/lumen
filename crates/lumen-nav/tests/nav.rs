//! lumen-nav gates: upstream-derived fixtures (validation),
//! degenerate/hostile inputs (adversarial), self-consistency, and
//! twin-run determinism. Fixture expectations for rasterisation and
//! walkable marking are re-expressed from the upstream Catch2 test
//! sources read as text (pinned commit in fixtures/PROVENANCE.md);
//! the demo TestCases query sets run over the copied nav_test.obj.

#![forbid(unsafe_code)]

use lumen_nav::generate::{
    CompactHeightfield, Contour, RegionMethod, build_compact, build_contours, build_poly_mesh,
    build_poly_mesh_from_mesh, calc_grid_size, clear_unwalkable_triangles, filter_spans,
    mark_walkable_triangles, rasterize, segment_regions,
};
use lumen_nav::query::{OffMeshConn, SliceStatus, SlicedSearch, build_from_mesh, build_navmesh};
use lumen_nav::{AREA_GROUND, AREA_NULL, Config, TriMesh, V3};

fn mesh(verts: Vec<V3>, indices: Vec<u32>) -> TriMesh {
    TriMesh { verts, indices }
}

/// Flat quad ground plane, `n` x `n` quads over [0,size]^2 at y=0.
fn ground(size: f32, n: u32) -> TriMesh {
    let mut verts = Vec::new();
    let mut indices = Vec::new();
    let step = size / n as f32;
    for j in 0..n {
        for i in 0..n {
            let (x0, z0) = (i as f32 * step, j as f32 * step);
            let (x1, z1) = (x0 + step, z0 + step);
            let base = verts.len() as u32;
            verts.extend_from_slice(&[[x0, 0.0, z0], [x1, 0.0, z0], [x1, 0.0, z1], [x0, 0.0, z1]]);
            indices.extend_from_slice(&[base, base + 2, base + 1, base, base + 3, base + 2]);
        }
    }
    mesh(verts, indices)
}

fn small_cfg() -> Config {
    Config {
        cell_size: 0.5,
        cell_height: 0.2,
        walkable_radius: 0.3,
        max_simplification_error: 0.6,
        max_edge_len: 0.0,
        ..Config::default()
    }
}

// ---------- Upstream Catch2 fixtures, re-expressed ----------

#[test]
fn catch2_grid_size_and_bounds() {
    // rcCalcGridSize: verts (1,2,3),(0,2,6) at cell 1.5 -> 1 x 2.
    let (w, h) = calc_grid_size([0.0, 2.0, 3.0], [1.0, 2.0, 6.0], 1.5);
    assert_eq!((w, h), (1, 2));
}

#[test]
fn catch2_mark_walkable_triangles() {
    // One flat triangle; winding decides up vs down.
    let m = mesh(
        vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]],
        vec![0, 1, 2],
    );
    let mut areas = vec![AREA_NULL];
    mark_walkable_triangles(&m, 45.0, &mut areas);
    assert_eq!(areas[0], AREA_GROUND, "up-facing triangle is walkable");

    let m2 = mesh(
        vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]],
        vec![0, 2, 1],
    );
    let mut areas2 = vec![42];
    mark_walkable_triangles(&m2, 45.0, &mut areas2);
    assert_eq!(areas2[0], 42, "down-facing triangle area is not modified");

    // Slope exactly equal to the limit (0 deg, flat) is unwalkable.
    let mut areas3 = vec![AREA_NULL];
    mark_walkable_triangles(&m, 0.0, &mut areas3);
    assert_eq!(areas3[0], AREA_NULL);
}

#[test]
fn catch2_clear_unwalkable_triangles() {
    let m = mesh(
        vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]],
        vec![0, 2, 1],
    );
    let mut areas = vec![42];
    clear_unwalkable_triangles(&m, 45.0, &mut areas);
    assert_eq!(areas[0], AREA_NULL);
    let m2 = mesh(
        vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]],
        vec![0, 1, 2],
    );
    let mut areas2 = vec![42];
    clear_unwalkable_triangles(&m2, 45.0, &mut areas2);
    assert_eq!(areas2[0], 42);
}

#[test]
fn catch2_rasterize_triangles() {
    // The upstream fixture: 4 verts, 2 triangles, areas 1 and 2,
    // cell .5/.5 — exact span occupancy and area expectations.
    let m = mesh(
        vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 0.0, -1.0],
            [0.0, 0.0, 1.0],
        ],
        vec![0, 1, 2, 0, 3, 1],
    );
    let cfg = Config {
        cell_size: 0.5,
        cell_height: 0.5,
        ..Config::default()
    };
    let hf = rasterize(&m, &[1, 2], &cfg).expect("rasterize");
    assert_eq!((hf.width, hf.height), (2, 4));
    let span = |x: usize, z: usize| hf.spans[x + z * hf.width].first().copied();
    type CellExpect = ((usize, usize), Option<(u32, u32, u8)>);
    let expect: [CellExpect; 8] = [
        ((0, 0), Some((0, 1, 1))),
        ((0, 1), Some((0, 1, 1))),
        ((0, 2), Some((0, 1, 2))),
        ((0, 3), Some((0, 1, 2))),
        ((1, 0), None),
        ((1, 1), Some((0, 1, 1))),
        ((1, 2), Some((0, 1, 2))),
        ((1, 3), None),
    ];
    for ((x, z), want) in expect {
        match (span(x, z), want) {
            (None, None) => {}
            (Some(s), Some((smin, smax, area))) => {
                assert_eq!(
                    (s.smin, s.smax, s.area),
                    (smin, smax, area),
                    "cell ({x},{z})"
                );
                assert_eq!(
                    hf.spans[x + z * hf.width].len(),
                    1,
                    "single span at ({x},{z})"
                );
            }
            (got, want) => panic!("cell ({x},{z}): got {got:?}, want {want:?}"),
        }
    }
}

// ---------- Adversarial / degenerate ----------

#[test]
fn adversarial_empty_and_degenerate_meshes() {
    let cfg = small_cfg();
    let empty = mesh(vec![], vec![]);
    assert!(build_poly_mesh_from_mesh(&empty, &cfg, RegionMethod::Watershed).is_err());

    // Single small triangle: builds, but the ledge filter nulls
    // its whole edge ring (every span borders open space), erosion
    // leaves a 3-span remnant, and a region below min_region_area
    // with no neighbour is removed -- zero polygons, no path. This
    // is upstream's own outcome for this input, not a build failure.
    let one = mesh(
        vec![[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [0.0, 0.0, 4.0]],
        vec![0, 2, 1],
    );
    let nav = build_from_mesh(&one, &cfg, RegionMethod::Watershed).expect("single tri builds");
    assert_eq!(nav.poly_count(), 0);
    assert!(nav.find_path([0.5, 0.0, 0.5], [1.0, 0.0, 1.0]).is_none());

    // A larger single triangle keeps a pathable interior.
    let big = mesh(
        vec![[0.0, 0.0, 0.0], [12.0, 0.0, 0.0], [0.0, 0.0, 12.0]],
        vec![0, 2, 1],
    );
    let nav = build_from_mesh(&big, &cfg, RegionMethod::Watershed).expect("big tri builds");
    assert!(nav.poly_count() >= 1);
    assert!(nav.find_path([2.0, 0.0, 2.0], [4.0, 0.0, 4.0]).is_some());

    // Vertical wall only: nothing walkable, zero polygons, no path.
    let wall = mesh(
        vec![[0.0, 0.0, 0.0], [0.0, 4.0, 0.0], [4.0, 0.0, 0.0]],
        vec![0, 1, 2],
    );
    let navw = build_from_mesh(&wall, &cfg, RegionMethod::Watershed).expect("wall builds empty");
    assert_eq!(navw.poly_count(), 0);
    assert!(navw.find_path([1.0, 0.0, 0.5], [2.0, 0.0, 0.5]).is_none());

    // Unclosed mesh (open box floor, no walls/top) still builds.
    let open = ground(4.0, 2);
    assert!(build_from_mesh(&open, &cfg, RegionMethod::Monotone).is_ok());

    // Out-of-range index and non-finite vertex are typed errors.
    let bad = mesh(vec![[0.0, 0.0, 0.0]], vec![0, 1, 2]);
    assert!(build_poly_mesh_from_mesh(&bad, &cfg, RegionMethod::Watershed).is_err());
    let nan = mesh(
        vec![[f32::NAN, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
        vec![0, 1, 2],
    );
    assert!(build_poly_mesh_from_mesh(&nan, &cfg, RegionMethod::Watershed).is_err());
}

#[test]
fn adversarial_hostile_configs() {
    let m = ground(4.0, 2);
    for cfg in [
        Config {
            cell_size: 0.0,
            ..small_cfg()
        },
        Config {
            cell_size: -1.0,
            ..small_cfg()
        },
        Config {
            cell_height: 0.0,
            ..small_cfg()
        },
        Config {
            walkable_radius: -0.5,
            ..small_cfg()
        },
        Config {
            walkable_slope_deg: 120.0,
            ..small_cfg()
        },
        Config {
            max_verts_per_poly: 2,
            ..small_cfg()
        },
        Config {
            cell_size: f32::NAN,
            ..small_cfg()
        },
    ] {
        assert!(build_poly_mesh_from_mesh(&m, &cfg, RegionMethod::Watershed).is_err());
    }
    // Radius larger than the whole mesh: builds, erodes everything.
    let huge = Config {
        walkable_radius: 100.0,
        ..small_cfg()
    };
    let nav = build_from_mesh(&m, &huge, RegionMethod::Watershed).expect("huge radius builds");
    assert_eq!(nav.poly_count(), 0);
}

// ---------- Self-consistency ----------

#[test]
fn self_consistency_reachability_and_funnel() {
    // Two rooms separated by a full-width wall strip (raised, steep):
    // no path. Remove the wall: path exists, funnel stays on-mesh.
    let cfg = small_cfg();
    let mut verts = Vec::new();
    let mut indices = Vec::new();
    // Floor in two halves with a gap strip at x in [4,5] (no geometry).
    for (x0, x1) in [(0.0f32, 4.0f32), (5.0, 9.0)] {
        let base = verts.len() as u32;
        verts.extend_from_slice(&[
            [x0, 0.0, 0.0],
            [x1, 0.0, 0.0],
            [x1, 0.0, 6.0],
            [x0, 0.0, 6.0],
        ]);
        indices.extend_from_slice(&[base, base + 2, base + 1, base, base + 3, base + 2]);
    }
    let split = mesh(verts.clone(), indices.clone());
    let nav = build_from_mesh(&split, &cfg, RegionMethod::Watershed).expect("split builds");
    assert!(
        nav.find_path([1.0, 0.0, 3.0], [7.0, 0.0, 3.0]).is_none(),
        "gap blocks path"
    );

    let whole = ground(9.0, 6);
    let nav2 = build_from_mesh(&whole, &cfg, RegionMethod::Watershed).expect("whole builds");
    let path = nav2
        .find_straight_path([0.5, 0.0, 0.5], [8.5, 0.0, 5.5])
        .expect("path exists");
    assert!(path.len() >= 2);
    // Every funnel waypoint lies on some polygon.
    for p in &path {
        assert!(
            nav2.find_nearest_poly(*p, [0.01, 1.0, 0.01]).is_some(),
            "waypoint {p:?} on mesh"
        );
    }
    // Path cost sanity: straight-line distance <= path length <= 2x.
    let mut len = 0.0f32;
    for w in path.windows(2) {
        len += ((w[1][0] - w[0][0]).powi(2) + (w[1][2] - w[0][2]).powi(2)).sqrt();
    }
    // The path's endpoints are the query points clamped onto the
    // mesh (border ring filtered and eroded), so the band is
    // against the clamped endpoints' own straight distance.
    let (p0, p1) = (path[0], path[path.len() - 1]);
    let straight = ((p1[0] - p0[0]).powi(2) + (p1[2] - p0[2]).powi(2)).sqrt();
    assert!(
        len >= straight - 0.01 && len <= straight * 2.0,
        "len {len} vs {straight}"
    );
}

#[test]
fn raycast_matches_brute_force() {
    let cfg = small_cfg();
    let nav = build_from_mesh(&ground(6.0, 3), &cfg, RegionMethod::Monotone).expect("builds");
    let (start, end) = ([1.0, 0.0, 1.0], [8.0, 0.0, 5.0]);
    let hit = nav.raycast(start, end).expect("raycast");
    // Brute force: earliest crossing of any boundary edge.
    let mut best = f32::INFINITY;
    for r in nav.iter_refs() {
        let p = nav.poly(r).expect("poly");
        for e in 0..p.verts.len() {
            if p.neighbors[e].is_some() {
                continue;
            }
            let a = p.verts[e];
            let b = p.verts[(e + 1) % p.verts.len()];
            let r_ = (end[0] - start[0], end[2] - start[2]);
            let s = (b[0] - a[0], b[2] - a[2]);
            let denom = r_.0 * s.1 - r_.1 * s.0;
            if denom.abs() <= 1e-12 {
                continue;
            }
            let qp = (a[0] - start[0], a[2] - start[2]);
            let t = (qp.0 * s.1 - qp.1 * s.0) / denom;
            let u = (qp.0 * r_.1 - qp.1 * r_.0) / denom;
            if t > 1e-6 && t <= 1.0 && (0.0..=1.0).contains(&u) {
                best = best.min(t);
            }
        }
    }
    assert!(best.is_finite(), "brute force found an exit");
    assert!(
        (hit.t - best).abs() <= 0.05,
        "walk t {} vs brute {best}",
        hit.t
    );
}

#[test]
fn move_along_surface_clamps_to_mesh() {
    let cfg = small_cfg();
    let nav = build_from_mesh(&ground(4.0, 2), &cfg, RegionMethod::Watershed).expect("builds");
    let end = nav
        .move_along_surface([1.0, 0.0, 1.0], [10.0, 0.0, 0.0])
        .expect("move");
    assert!(
        end[0] <= 4.0 && end[0] > 2.0,
        "clamped at the east edge: {end:?}"
    );
    assert!(nav.find_nearest_poly(end, [0.01, 1.0, 0.01]).is_some());
    let inside = nav
        .move_along_surface([1.0, 0.0, 1.0], [0.5, 0.0, 0.5])
        .expect("move in");
    assert!((inside[0] - 1.5).abs() < 0.05 && (inside[2] - 1.5).abs() < 0.05);
}

#[test]
fn sliced_search_resolves_with_small_budgets() {
    let cfg = small_cfg();
    let nav = build_from_mesh(&ground(9.0, 6), &cfg, RegionMethod::Watershed).expect("builds");
    let mut s = SlicedSearch::new(&nav, [0.5, 0.0, 0.5], [8.5, 0.0, 5.5]).expect("init");
    let mut status = SliceStatus::InProgress;
    for _ in 0..10_000 {
        status = s.update(&nav, 1);
        if status != SliceStatus::InProgress {
            break;
        }
    }
    assert_eq!(status, SliceStatus::Done);
    assert!(s.take_path(&nav).is_some());
}

#[test]
fn tiles_links_and_offmesh() {
    let cfg = Config {
        tile_size: 2.0,
        ..small_cfg()
    };
    // An L-shaped floor: two convex arms. (A single rectangular
    // floor is one convex polygon since the D3 convex merge, so it
    // cannot split across tiles by centroid; the L gives two
    // polygons in different tiles with a cross-tile link.)
    let mut verts = Vec::new();
    let mut indices = Vec::new();
    for (x0, z0, x1, z1) in [(0.0f32, 0.0f32, 9.0f32, 3.0f32), (0.0, 3.0, 3.0, 6.0)] {
        let base = verts.len() as u32;
        verts.extend_from_slice(&[[x0, 0.0, z0], [x1, 0.0, z0], [x1, 0.0, z1], [x0, 0.0, z1]]);
        indices.extend_from_slice(&[base, base + 2, base + 1, base, base + 3, base + 2]);
    }
    let nav =
        build_from_mesh(&mesh(verts, indices), &cfg, RegionMethod::Watershed).expect("builds");
    assert!(
        nav.tiles.len() > 1,
        "tiled build splits: {}",
        nav.tiles.len()
    );
    assert!(!nav.links.is_empty(), "cross-tile links exist");
    // Path still crosses tiles.
    assert!(nav.find_path([8.5, 0.0, 0.5], [0.5, 0.0, 5.5]).is_some());

    // Off-mesh connection across the gap in the split-floor mesh.
    let mut verts = Vec::new();
    let mut indices = Vec::new();
    for (x0, x1) in [(0.0f32, 4.0f32), (5.0, 9.0)] {
        let base = verts.len() as u32;
        verts.extend_from_slice(&[
            [x0, 0.0, 0.0],
            [x1, 0.0, 0.0],
            [x1, 0.0, 6.0],
            [x0, 0.0, 6.0],
        ]);
        indices.extend_from_slice(&[base, base + 2, base + 1, base, base + 3, base + 2]);
    }
    let mut nav2 = build_from_mesh(&mesh(verts, indices), &small_cfg(), RegionMethod::Watershed)
        .expect("split builds");
    assert!(nav2.find_path([1.0, 0.0, 3.0], [7.0, 0.0, 3.0]).is_none());
    nav2.add_offmesh(OffMeshConn {
        from: [3.5, 0.0, 3.0],
        to: [5.5, 0.0, 3.0],
        radius: 1.0,
        bidirectional: true,
        area: 2,
        from_poly: None,
        to_poly: None,
    })
    .expect("offmesh binds");
    assert!(
        nav2.find_path([1.0, 0.0, 3.0], [7.0, 0.0, 3.0]).is_some(),
        "offmesh bridges gap"
    );
}

#[test]
fn filters_headroom_and_ledge() {
    // Low ceiling: a slab 1m above the floor kills walkability with
    // walkable_height 2.0, survives with 0.5.
    let mut m = ground(4.0, 2);
    let base = m.verts.len() as u32;
    m.verts.extend_from_slice(&[
        [0.0, 1.0, 0.0],
        [4.0, 1.0, 0.0],
        [4.0, 1.0, 4.0],
        [0.0, 1.0, 4.0],
    ]);
    m.indices
        .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    let mut areas = vec![AREA_NULL; m.indices.len() / 3];
    mark_walkable_triangles(&m, 45.0, &mut areas);
    let cfg = small_cfg();
    let mut hf = rasterize(&m, &areas, &cfg).expect("rasterize");
    filter_spans(&mut hf, &cfg);
    let chf = build_compact(&hf, &cfg);
    // Floor span top is voxel 1 (y=0 at ch 0.2); the slab's own top
    // span (voxel 5) is a separate level and may remain.
    assert!(
        chf.spans.iter().flat_map(|c| c.iter()).all(|s| s.y != 1),
        "low headroom clears the floor spans"
    );
    let cfg2 = Config {
        walkable_height: 0.5,
        ..small_cfg()
    };
    let mut hf2 = rasterize(&m, &areas, &cfg2).expect("rasterize");
    filter_spans(&mut hf2, &cfg2);
    let chf2 = build_compact(&hf2, &cfg2);
    assert!(
        chf2.spans.iter().flat_map(|c| c.iter()).any(|s| s.y == 1),
        "enough headroom keeps the floor spans"
    );
}

#[test]
fn monotone_and_watershed_both_segment() {
    let m = ground(6.0, 3);
    for method in [RegionMethod::Watershed, RegionMethod::Monotone] {
        let cfg = small_cfg();
        let mut areas = vec![AREA_NULL; m.indices.len() / 3];
        mark_walkable_triangles(&m, 45.0, &mut areas);
        let mut hf = rasterize(&m, &areas, &cfg).expect("rasterize");
        filter_spans(&mut hf, &cfg);
        let mut chf = build_compact(&hf, &cfg);
        segment_regions(&mut chf, &cfg, method);
        let regions: std::collections::BTreeSet<u32> = chf
            .spans
            .iter()
            .flat_map(|col| col.iter())
            .map(|c| c.reg)
            .filter(|&r| r != 0)
            .collect();
        assert_eq!(
            regions.len(),
            1,
            "{method:?} gives one region on a flat plane"
        );
        let contours = build_contours(&chf, &cfg);
        assert_eq!(contours.len(), 1);
        let pm = build_poly_mesh(&contours, &chf, &cfg).expect("poly mesh");
        assert!(!pm.polys.is_empty());
        // Round 3: the detail mesh is upstream-shaped (per-poly
        // sub-mesh rows over shared detail verts/tris), not one
        // triangle per polygon; the parallel invariant now lives
        // on detail_meshes.
        assert_eq!(pm.detail_meshes.len(), pm.polys.len());
        let nav = build_navmesh(&pm, 0.0).expect("navmesh");
        assert!(nav.find_path([1.0, 0.0, 1.0], [5.0, 0.0, 5.0]).is_some());
    }
}

// ---------- nav_test.obj demo TestCases ----------

fn load_obj_fixture() -> TriMesh {
    load_obj_named("nav_test.obj")
}

fn load_obj_named(name: &str) -> TriMesh {
    let path = format!("{}/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(path).expect("fixture obj");
    let mut verts = Vec::new();
    let mut indices = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("v ") {
            let f: Vec<f32> = rest
                .split_whitespace()
                .take(3)
                .map(|p| p.parse().unwrap())
                .collect();
            verts.push([f[0], f[1], f[2]]);
        } else if let Some(rest) = line.strip_prefix("f ") {
            let face: Vec<u32> = rest
                .split_whitespace()
                .map(|t| t.split('/').next().unwrap().parse::<u32>().unwrap() - 1)
                .collect();
            for k in 1..face.len() - 1 {
                indices.extend_from_slice(&[face[0], face[k], face[k + 1]]);
            }
        }
    }
    mesh(verts, indices)
}

fn parse_cases(name: &str, kind: &str) -> Vec<(V3, V3)> {
    let path = format!("{}/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(path).expect("test cases");
    let mut out = Vec::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() >= 7 && f[0] == kind {
            let n: Vec<f32> = f[1..7].iter().map(|p| p.parse().unwrap()).collect();
            out.push(([n[0], n[1], n[2]], [n[3], n[4], n[5]]));
        }
    }
    out
}

fn nav_test_cfg() -> Config {
    // Demo-like settings for nav_test.obj (the RecastDemo sample
    // defaults: cell 0.3, agent radius 0.6).
    Config {
        cell_size: 0.3,
        cell_height: 0.2,
        walkable_radius: 0.6,
        max_simplification_error: 1.0,
        max_edge_len: 12.0,
        ..Config::default()
    }
}

#[test]
fn nav_test_demo_path_cases() {
    let m = load_obj_fixture();
    let nav = build_from_mesh(&m, &nav_test_cfg(), RegionMethod::Watershed).expect("builds");
    assert!(
        nav.poly_count() > 50,
        "nav_test builds a real mesh: {}",
        nav.poly_count()
    );
    let cases = parse_cases("nav_mesh_test.txt", "pf");
    assert_eq!(cases.len(), 21, "fixture carries 21 path cases");
    let mut passed = 0usize;
    for (a, b) in &cases {
        let half = [1.0, 4.0, 1.0];
        if nav.find_nearest_poly(*a, half).is_none() || nav.find_nearest_poly(*b, half).is_none() {
            continue;
        }
        if let Some(path) = nav.find_straight_path(*a, *b) {
            // On-mesh containment of every waypoint + cost sanity.
            let mut ok = true;
            let mut len = 0.0f32;
            for w in path.windows(2) {
                len += ((w[1][0] - w[0][0]).powi(2) + (w[1][2] - w[0][2]).powi(2)).sqrt();
            }
            for p in &path {
                if nav.find_nearest_poly(*p, [0.05, 2.0, 0.05]).is_none() {
                    ok = false;
                }
            }
            let straight = ((b[0] - a[0]).powi(2) + (b[2] - a[2]).powi(2)).sqrt();
            if ok && len >= straight * 0.99 && len <= straight * 3.0 + 10.0 {
                passed += 1;
            }
        }
    }
    assert_eq!(
        passed,
        cases.len(),
        "all demo path cases pass ({passed}/{})",
        cases.len()
    );
}

#[test]
fn nav_test_demo_raycast_cases() {
    let m = load_obj_fixture();
    let nav = build_from_mesh(&m, &nav_test_cfg(), RegionMethod::Watershed).expect("builds");
    let cases = parse_cases("raycast_test.txt", "rc");
    assert_eq!(cases.len(), 4);
    for (a, b) in &cases {
        let hit = nav.raycast(*a, *b).expect("raycast resolves");
        assert!((0.0..=1.0).contains(&hit.t), "t in range: {}", hit.t);
        assert!(!hit.visited.is_empty());
    }
}

// ---------- Determinism ----------

#[test]
fn twin_run_byte_identical() {
    let m = load_obj_fixture();
    let a = build_from_mesh(&m, &nav_test_cfg(), RegionMethod::Watershed).expect("build a");
    let b = build_from_mesh(&m, &nav_test_cfg(), RegionMethod::Watershed).expect("build b");
    assert_eq!(
        a.dump(),
        b.dump(),
        "same mesh + config -> byte-identical dump"
    );
    let c = build_from_mesh(&m, &nav_test_cfg(), RegionMethod::Monotone).expect("build c");
    let d = build_from_mesh(&m, &nav_test_cfg(), RegionMethod::Monotone).expect("build d");
    assert_eq!(c.dump(), d.dump());
}

// ---------- Hole fixture (round 4) ----------

fn contours_for(m: &TriMesh, cfg: &Config) -> (CompactHeightfield, Vec<Contour>) {
    let tris = m.indices.len() / 3;
    let mut areas = vec![AREA_NULL; tris];
    mark_walkable_triangles(m, cfg.walkable_slope_deg, &mut areas);
    let mut hf = rasterize(m, &areas, cfg).expect("rasterize");
    filter_spans(&mut hf, cfg);
    let mut chf = build_compact(&hf, cfg);
    segment_regions(&mut chf, cfg, RegionMethod::Watershed);
    let contours = build_contours(&chf, cfg);
    (chf, contours)
}

#[test]
fn hole_fixture_merges_hole_loop_into_outline() {
    // hole_test.obj: a 12x12 m plate with a central 8x8 m pillar
    // box. The walkable ring around the pillar stays a single
    // watershed region, so that region's contour set carries a
    // hole loop, and build_contours must merge the loop into the
    // region's outline (the mergeRegionHoles path). If the merge
    // is bypassed, the hole contour keeps its vertices and the
    // outline stays a simple loop: the assertions below fail.
    let m = load_obj_named("hole_test.obj");
    let cfg = nav_test_cfg();
    let (chf, contours) = contours_for(&m, &cfg);
    let consumed: Vec<&Contour> = contours
        .iter()
        .filter(|c| c.verts.is_empty() && !c.raw.is_empty())
        .collect();
    assert_eq!(
        consumed.len(),
        1,
        "exactly one hole loop is consumed by the merge"
    );
    let outline = contours
        .iter()
        .find(|c| c.region == consumed[0].region && !c.verts.is_empty())
        .expect("the hole's region keeps an outline");
    // The merged outline is the outer loop plus the hole loop,
    // spliced in through a bridge vertex that therefore appears
    // twice.
    let mut keys: Vec<(i32, i32, i32)> = outline.verts.iter().map(|v| (v[0], v[1], v[2])).collect();
    let walked = keys.len();
    keys.sort_unstable();
    keys.dedup();
    assert!(
        keys.len() < walked,
        "merged outline repeats its bridge vertex"
    );
    // Downstream: the polygon build consumes the bridged outline.
    let pm = build_poly_mesh(&contours, &chf, &cfg).expect("poly mesh over merged hole");
    assert!(!pm.polys.is_empty());

    // Negative control: a flat plate has no hole to merge.
    let flat = mesh(
        vec![
            [-6.0, 0.0, -6.0],
            [-6.0, 0.0, 6.0],
            [6.0, 0.0, 6.0],
            [6.0, 0.0, -6.0],
        ],
        vec![0, 1, 2, 0, 2, 3],
    );
    let (_, flat_contours) = contours_for(&flat, &cfg);
    assert_eq!(flat_contours.len(), 1);
    assert!(flat_contours.iter().all(|c| !c.verts.is_empty()));
}
