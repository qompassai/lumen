"""Generate the synthetic, mechanism-only test fixtures for deform-approx.

The fixtures are NOT character artefacts: weights and basis morphs are
seeded pseudo-random numbers over toy vertex counts, so the vectors test
the evaluator mechanism (payload parsing, hash pin, MLP evaluation,
blending, range refusal) and nothing else. Real artefacts are lane-local
data and never enter this crate.

Usage: make_fixtures.py <deform-eval-reference-binary> <fixtures-dir>

Writes synth1/ (DFA1), synth2/ (DFA2), synth3/ (DFA3, contact-phase)
and synth4/ (DFA4, exemplar retrieval) artefact dirs, grid*.txt pose
lists, and expected/ outputs produced by the reference binary (the
crate of record's evaluator), plus expected/manifest.json pinning
every generated file by sha256. Deterministic: Python's
random.Random(1397) stream and fixed evaluation poses.
"""
import hashlib, json, os, random, struct, subprocess, sys

SEED = 1397


def sha256(b):
    return hashlib.sha256(b).hexdigest()


def write_artefact_json(path, payload):
    with open(path, "w") as f:
        json.dump(payload, f, indent=1, sort_keys=True)
        f.write("\n")


def gen_dfa1(rng, outdir):
    R, K, H = 5, 2, 4
    tmin, tmax = 0.0, 120.0
    basis = [rng.uniform(-0.01, 0.01) for _ in range(K * R * 3)]
    basis_bytes = struct.pack(f"<{len(basis)}d", *basis)
    cmean = [rng.uniform(-0.5, 0.5) for _ in range(K)]
    cstd = [rng.uniform(0.5, 1.5) for _ in range(K)]
    w1 = [rng.uniform(-1.0, 1.0) for _ in range(3 * H)]
    b1 = [rng.uniform(-0.5, 0.5) for _ in range(H)]
    w2 = [rng.uniform(-1.0, 1.0) for _ in range(H * K)]
    b2 = [rng.uniform(-0.5, 0.5) for _ in range(K)]
    mb = bytearray()
    mb += b"DFA1"
    mb += struct.pack("<IIII", 1, R, K, H)
    mb += struct.pack("<dd", tmin, tmax)
    mb += struct.pack(f"<{K}d", *cmean)
    mb += struct.pack(f"<{K}d", *cstd)
    mb += struct.pack(f"<{3 * H}d", *w1)
    mb += struct.pack(f"<{H}d", *b1)
    mb += struct.pack(f"<{H * K}d", *w2)
    mb += struct.pack(f"<{K}d", *b2)
    mb += hashlib.sha256(basis_bytes).digest()
    os.makedirs(outdir, exist_ok=True)
    open(os.path.join(outdir, "basis.f64le"), "wb").write(basis_bytes)
    open(os.path.join(outdir, "model.bin"), "wb").write(bytes(mb))
    write_artefact_json(os.path.join(outdir, "artefact.json"), {
        "format": "deformer-approx/1",
        "payload": "DFA1",
        "provenance": "SYNTHETIC TEST VECTOR - mechanism only, no character data",
        "generator": "tools/make_fixtures.py seed 1397",
        "region_verts": R, "basis_k": K, "hidden": H,
        "theta_range_deg": [tmin, tmax],
        "basis_sha256": sha256(basis_bytes),
        "model_sha256": sha256(bytes(mb)),
    })
    return {"R": R, "K": K}


def gen_dfa2(rng, outdir):
    regions = [(4, 2), (3, 3)]  # (R, k) per region
    F, H = 8, 4
    tmin, tmax, pmin, pmax = 0.0, 145.0, -45.0, 135.0
    ext_knee, ext_slope, flex_knee, flex_slope = 15.0, 0.9, 105.0, 0.45
    basis = []
    blocks = []
    for (R, K) in regions:
        blk = [rng.uniform(-0.01, 0.01) for _ in range(K * R * 3)]
        blocks.append(blk)
        basis += blk
    basis_bytes = struct.pack(f"<{len(basis)}d", *basis)
    mb = bytearray()
    mb += b"DFA2"
    mb += struct.pack("<II", 2, 2)
    mb += struct.pack("<dddddddd", tmin, tmax, pmin, pmax,
                      ext_knee, ext_slope, flex_knee, flex_slope)
    mb += struct.pack("<III", F, H, len(regions))
    for (R, K) in regions:
        cmean = [rng.uniform(-0.5, 0.5) for _ in range(K)]
        cstd = [rng.uniform(0.5, 1.5) for _ in range(K)]
        w1 = [rng.uniform(-1.0, 1.0) for _ in range(F * H)]
        b1 = [rng.uniform(-0.5, 0.5) for _ in range(H)]
        w2 = [rng.uniform(-1.0, 1.0) for _ in range(H * K)]
        b2 = [rng.uniform(-0.5, 0.5) for _ in range(K)]
        mb += struct.pack("<II", R, K)
        mb += struct.pack(f"<{K}d", *cmean)
        mb += struct.pack(f"<{K}d", *cstd)
        mb += struct.pack(f"<{F * H}d", *w1)
        mb += struct.pack(f"<{H}d", *b1)
        mb += struct.pack(f"<{H * K}d", *w2)
        mb += struct.pack(f"<{K}d", *b2)
    mb += hashlib.sha256(basis_bytes).digest()
    os.makedirs(outdir, exist_ok=True)
    open(os.path.join(outdir, "basis.f64le"), "wb").write(basis_bytes)
    open(os.path.join(outdir, "model.bin"), "wb").write(bytes(mb))
    write_artefact_json(os.path.join(outdir, "artefact.json"), {
        "format": "deformer-approx/1",
        "payload": "DFA2",
        "provenance": "SYNTHETIC TEST VECTOR - mechanism only, no character data",
        "generator": "tools/make_fixtures.py seed 1397",
        "regions": [{"verts": R, "basis_k": K} for (R, K) in regions],
        "feature_dim": F, "hidden": H,
        "theta_range_deg": [tmin, tmax], "phi_range_deg": [pmin, pmax],
        "coupled_envelope": {"ext_knee": ext_knee, "ext_slope": ext_slope,
                             "flex_knee": flex_knee, "flex_slope": flex_slope},
        "basis_sha256": sha256(basis_bytes),
        "model_sha256": sha256(bytes(mb)),
    })
    return {"regions": regions}


def gen_dfa3(rng, outdir):
    R, K, F, H = 5, 2, 8, 4
    tmin, tmax, cmin, cmax = 0.0, 145.0, 0.0, 1.0
    basis = [rng.uniform(-0.01, 0.01) for _ in range(K * R * 3)]
    basis_bytes = struct.pack(f"<{len(basis)}d", *basis)
    cmean = [rng.uniform(-0.5, 0.5) for _ in range(K)]
    cstd = [rng.uniform(0.5, 1.5) for _ in range(K)]
    w1 = [rng.uniform(-1.0, 1.0) for _ in range(F * H)]
    b1 = [rng.uniform(-0.5, 0.5) for _ in range(H)]
    w2 = [rng.uniform(-1.0, 1.0) for _ in range(H * K)]
    b2 = [rng.uniform(-0.5, 0.5) for _ in range(K)]
    mb = bytearray()
    mb += b"DFA3"
    mb += struct.pack("<II", 3, 2)
    mb += struct.pack("<dddd", tmin, tmax, cmin, cmax)
    mb += struct.pack("<III", F, H, 1)
    mb += struct.pack("<II", R, K)
    mb += struct.pack(f"<{K}d", *cmean)
    mb += struct.pack(f"<{K}d", *cstd)
    mb += struct.pack(f"<{F * H}d", *w1)
    mb += struct.pack(f"<{H}d", *b1)
    mb += struct.pack(f"<{H * K}d", *w2)
    mb += struct.pack(f"<{K}d", *b2)
    mb += hashlib.sha256(basis_bytes).digest()
    os.makedirs(outdir, exist_ok=True)
    open(os.path.join(outdir, "basis.f64le"), "wb").write(basis_bytes)
    open(os.path.join(outdir, "model.bin"), "wb").write(bytes(mb))
    write_artefact_json(os.path.join(outdir, "artefact.json"), {
        "format": "deformer-approx/1",
        "payload": "DFA3",
        "provenance": "SYNTHETIC TEST VECTOR - mechanism only, no character data",
        "generator": "tools/make_fixtures.py seed 1397",
        "region_verts": R, "basis_k": K, "hidden": H,
        "theta_range_deg": [tmin, tmax], "contact_range": [cmin, cmax],
        "basis_sha256": sha256(basis_bytes),
        "model_sha256": sha256(bytes(mb)),
    })
    return {"R": R, "K": K}


def gen_dfa4(rng, outdir):
    # Two inputs, six exemplars, two regions (R=4, R=3).
    inputs = [(0.0, 145.0, 1.0 / 145.0), (-90.0, 135.0, 1.0 / 225.0)]
    poses = [(0.0, -90.0), (30.0, -30.0), (60.0, 30.0),
             (90.0, 60.0), (120.0, 100.0), (145.0, 135.0)]
    regions = [4, 3]
    per_exemplar = sum(r * 3 for r in regions)
    basis = [rng.uniform(-0.01, 0.01)
             for _ in range(len(poses) * per_exemplar)]
    basis_bytes = struct.pack(f"<{len(basis)}d", *basis)
    mb = bytearray()
    mb += b"DFA4"
    mb += struct.pack("<II", 4, len(inputs))
    for (lo, hi, sc) in inputs:
        mb += struct.pack("<ddd", lo, hi, sc)
    mb += struct.pack("<II", len(poses), len(regions))
    for r in regions:
        mb += struct.pack("<I", r)
    mb += struct.pack(f"<{len(poses) * len(inputs)}d",
                      *[v for p in poses for v in p])
    mb += hashlib.sha256(basis_bytes).digest()
    os.makedirs(outdir, exist_ok=True)
    open(os.path.join(outdir, "basis.f64le"), "wb").write(basis_bytes)
    open(os.path.join(outdir, "model.bin"), "wb").write(bytes(mb))
    write_artefact_json(os.path.join(outdir, "artefact.json"), {
        "format": "deformer-approx/1",
        "payload": "DFA4",
        "provenance": "SYNTHETIC TEST VECTOR - mechanism only, no character data",
        "generator": "tools/make_fixtures.py seed 1397",
        "exemplars": len(poses), "regions": regions,
        "input_ranges": [[lo, hi] for (lo, hi, _s) in inputs],
        "basis_sha256": sha256(basis_bytes),
        "model_sha256": sha256(bytes(mb)),
    })
    return {"exemplars": len(poses), "regions": regions}


def run(exe, args):
    p = subprocess.run([exe] + args, capture_output=True, text=True)
    assert p.returncode == 0, f"{args[0]} failed: {p.stderr}"
    return p


def main():
    exe, fx = sys.argv[1], sys.argv[2]
    rng = random.Random(SEED)
    os.makedirs(fx, exist_ok=True)
    gen_dfa1(rng, os.path.join(fx, "synth1"))
    gen_dfa2(rng, os.path.join(fx, "synth2"))
    gen_dfa3(rng, os.path.join(fx, "synth3"))
    gen_dfa4(rng, os.path.join(fx, "synth4"))

    grid1 = [0, 15, 30, 45, 60, 90, 120]
    with open(os.path.join(fx, "grid1.txt"), "w") as f:
        f.write("\n".join(str(t) for t in grid1) + "\n")
    # (118,-45) and (131.5,135) sit exactly on the coupled limit and must
    # evaluate; (145,105) is the per-joint corner inside the envelope.
    grid2 = [(0, 0), (45, 30), (90, -20), (120, 60), (145, 105),
             (118, -45), (131.5, 135)]
    with open(os.path.join(fx, "grid2.txt"), "w") as f:
        f.write("\n".join(f"{t} {p}" for t, p in grid2) + "\n")

    grid3 = [(0, 0), (45, 0.5), (90, 1), (145, 0.25)]
    with open(os.path.join(fx, "grid3.txt"), "w") as f:
        f.write("\n".join(f"{t} {c}" for t, c in grid3) + "\n")
    grid4 = [(0, -90), (60, 30), (145, 135), (30, -30)]
    with open(os.path.join(fx, "grid4.txt"), "w") as f:
        f.write("\n".join(f"{t} {p}" for t, p in grid4) + "\n")

    exp = os.path.join(fx, "expected")
    os.makedirs(exp, exist_ok=True)
    jobs = [
        ("eval", [os.path.join(fx, "synth1"), "45",
                  os.path.join(exp, "eval1-45.f64le")]),
        ("sweep", [os.path.join(fx, "synth1"), os.path.join(fx, "grid1.txt"),
                   os.path.join(exp, "sweep1.f64le")]),
        ("eval2", [os.path.join(fx, "synth2"), "90", "30",
                   os.path.join(exp, "eval2-90-30.f64le")]),
        ("sweep2", [os.path.join(fx, "synth2"), os.path.join(fx, "grid2.txt"),
                    os.path.join(exp, "sweep2.f64le")]),
        ("eval3", [os.path.join(fx, "synth3"), "45", "0.5",
                   os.path.join(exp, "eval3-45-05.f64le")]),
        ("sweep3", [os.path.join(fx, "synth3"), os.path.join(fx, "grid3.txt"),
                    os.path.join(exp, "sweep3.f64le")]),
        ("eval4", [os.path.join(fx, "synth4"), "60", "30",
                   os.path.join(exp, "eval4-60-30.f64le")]),
        ("sweep4", [os.path.join(fx, "synth4"), os.path.join(fx, "grid4.txt"),
                    os.path.join(exp, "sweep4.f64le")]),
    ]
    for cmd, args in jobs:
        run(exe, [cmd] + args)

    manifest = {}
    for root, _dirs, files in os.walk(fx):
        for name in sorted(files):
            path = os.path.join(root, name)
            rel = os.path.relpath(path, fx)
            if rel == os.path.join("expected", "manifest.json"):
                continue
            manifest[rel] = sha256(open(path, "rb").read())
    write_artefact_json(os.path.join(exp, "manifest.json"), {
        "provenance": "expected outputs recorded from the crate of record's "
                      "deform-eval binary over the synthetic fixtures",
        "seed": SEED,
        "files_sha256": manifest,
    })
    print(f"fixtures written under {fx}")


if __name__ == "__main__":
    main()
