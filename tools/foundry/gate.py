#!/usr/bin/env python3
"""gate.py — the foundry factory-route gate.

    python3 gate.py --out build/gate [--blender PATH]

Per tree, end to end:
  1. CONTROL: build the canonical reference spec
     (reference/prima_spec.json) through the factory route and
     measure it — the canonical frame's own landmark values, from
     the same instrument that measures the candidates.
  2. REFERENCES: convert + build + measure both proportion-template
     reference instantiations (female 1.65 m, male 1.78 m).
  3. COMPARE all 27 landmarks per reference, in two classes:
     - template-derived (17): the spec-addressable proportions the
       converter transfers — gated against the template within the
       template gate's tolerances (heights/breadths +/-0.015 stature
       absolute; segment lengths +/-3% relative; girths +/-5%
       relative). shoulder/hip breadth expectations are the
       template JOINT breadths (see template_to_spec
       definition_notes).
     - factory-fixed (10): landmarks the canonical skeleton/frame
       governs (head_height, hip_height, hip_breadth, knee_height,
       ankle_height, crotch_y, thigh_len, shank_len, foot_len,
       foot_height — ten rows; hip_breadth is the canonical UpLeg
       bone literal, not the spec's loft centre) — gated against
       the CONTROL build's measured values (fractions, epsilon
       0.004; foot_len in metres, rescaled by the candidate/control
       radial_scale ratio since radial quantities follow
       radial_scale, epsilon 0.006 m to cover the ankle-row
       assignment where a template ankle below the canonical row
       makes that row a shank row), with the template delta named
       in each derived spec's proportion_projection block.
  4. Determinism: each conversion runs twice; outputs must be
     byte-identical.

Writes gate_result.json into --out and prints the table. Exit code
0 iff every row passes. Cross-tree equivalence (both trees PASS +
byte-identical derived specs) is checked by comparing the two
trees' gate outputs and spec hashes — see README.
"""
import argparse
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import foundry_build  # noqa: E402
import measure_factory  # noqa: E402
import template_to_spec  # noqa: E402

ABS_TOL = 0.015
LEN_TOL = 0.03
GIRTH_TOL = 0.05
FIXED_EPS_FRAC = 0.004
FIXED_EPS_M = 0.006

# landmark -> (class, kind)  kind: abs | len | girth | fixed
TABLE = {
    "head_height": ("fixed", "fixed"),
    "neck_girth": ("derived", "girth"),
    "shoulder_height": ("derived", "abs"),
    "shoulder_breadth": ("derived", "abs"),
    "bust_y": ("derived", "abs"),
    "bust_girth": ("derived", "girth"),
    "waist_y": ("derived", "abs"),
    "waist_girth": ("derived", "girth"),
    "hip_y": ("derived", "abs"),
    "hip_girth": ("derived", "girth"),
    "crotch_y": ("fixed", "fixed"),
    "hip_height": ("fixed", "fixed"),
    "hip_breadth": ("fixed", "fixed"),
    "knee_height": ("fixed", "fixed"),
    "ankle_height": ("fixed", "fixed"),
    "upper_arm_len": ("derived", "len"),
    "forearm_len": ("derived", "len"),
    "hand_len": ("derived", "len"),
    "upper_arm_girth": ("derived", "girth"),
    "forearm_girth": ("derived", "girth"),
    "thigh_len": ("fixed", "fixed"),
    "shank_len": ("fixed", "fixed"),
    "thigh_girth": ("derived", "girth"),
    "calf_girth": ("derived", "girth"),
    "ankle_girth": ("derived", "girth"),
    "foot_len": ("fixed", "fixed_m"),
    "foot_height": ("fixed", "fixed"),
}
REFERENCES = (("proportion-template-female.json",
               "deltas/template-female-165.json"),
              ("proportion-template-male.json",
               "deltas/template-male-178.json"))


def expectations(template):
    r, j = template["ratios"], template["joints"]
    return {
        "head_height": r["head_height"], "neck_girth": r["neck_girth"],
        "shoulder_height": r["shoulder_height"],
        "shoulder_breadth": 2 * abs(j["shoulder_L"][0]),
        "bust_y": r["bust_station"], "bust_girth": r["bust_girth"],
        "waist_y": r["waist_station"], "waist_girth": r["waist_girth"],
        "hip_y": r["hip_station"], "hip_girth": r["hip_girth"],
        "crotch_y": r["crotch"], "hip_height": r["hip_height"],
        "hip_breadth": 2 * abs(j["hip_L"][0]),
        "knee_height": r["knee_height"],
        "ankle_height": r["ankle_height"],
        "upper_arm_len": r["upper_arm_len"],
        "forearm_len": r["forearm_len"], "hand_len": r["hand_len"],
        "upper_arm_girth": r["upper_arm_girth"],
        "forearm_girth": r["forearm_girth"],
        "thigh_len": r["thigh_len"], "shank_len": r["shank_len"],
        "thigh_girth": r["thigh_girth"], "calf_girth": r["calf_girth"],
        "ankle_girth": r["ankle_girth"],
        "foot_len": template["foot"]["length"],
        "foot_height": template["foot"]["height"],
    }


def stations_of(template):
    r = template["ratios"]
    j = template["joints"]
    return {"bust": r["bust_station"], "waist": r["waist_station"],
            "hip": r["hip_station"], "neck": template["neck_band"]["z"],
            "hip_j": j["hip_L"][2], "knee_j": j["knee_L"][2],
            "ankle_j": j["ankle_L"][2]}


def check_row(name, kind, measured, expected):
    if kind == "abs":
        return abs(measured - expected) <= ABS_TOL, \
            abs(measured - expected)
    if kind in ("len", "girth"):
        tol = LEN_TOL if kind == "len" else GIRTH_TOL
        rel = abs(measured - expected) / expected if expected else 9.9
        return rel <= tol, rel
    if kind == "fixed":
        return abs(measured - expected) <= FIXED_EPS_FRAC, \
            abs(measured - expected)
    if kind == "fixed_m":
        return abs(measured - expected) <= FIXED_EPS_M, \
            abs(measured - expected)
    raise AssertionError(kind)


def run(outdir, blender=None):
    os.makedirs(outdir, exist_ok=True)
    result = {"control": {}, "references": {}, "verdict": None}
    # ---- control -----------------------------------------------------
    cdir = os.path.join(outdir, "control")
    rec = foundry_build.build(
        os.path.join(HERE, "reference", "prima_spec.json"), cdir,
        blender)
    result["control"]["build_record"] = rec
    assert rec["bones"] == 54, "control bones != 54"
    control_glb = os.path.join(cdir, "prima.glb")
    fem = json.load(open(os.path.join(HERE, REFERENCES[0][0])))
    control_m = measure_factory.measure(control_glb, 1.65,
                                        stations_of(fem))
    result["control"]["measured"] = control_m
    # ---- references ---------------------------------------------------
    all_pass = True
    for tname, dname in REFERENCES:
        template = json.load(open(os.path.join(HERE, tname)))
        delta = json.load(open(os.path.join(HERE, dname)))
        char = delta["character"]
        rdir = os.path.join(outdir, char.lower())
        # determinism: convert twice, byte-compare
        spec = template_to_spec.convert(template, delta)
        blob = json.dumps(spec, indent=1, sort_keys=True) + "\n"
        spec2 = template_to_spec.convert(template, delta)
        blob2 = json.dumps(spec2, indent=1, sort_keys=True) + "\n"
        assert blob == blob2, "converter not deterministic"
        os.makedirs(rdir, exist_ok=True)
        spec_path = os.path.join(rdir, "%s_spec.json" % char.lower())
        with open(spec_path, "w") as f:
            f.write(blob)
        rec = foundry_build.build(spec_path, rdir, blender)
        glb = os.path.join(rdir, "%s.glb" % char.lower())
        m = measure_factory.measure(glb, delta["stature_m"],
                                    stations_of(template))
        exp = expectations(template)
        control_spec = json.load(open(os.path.join(
            HERE, "reference", "prima_spec.json")))
        rs_ratio = spec["radial_scale"] / control_spec.get(
            "radial_scale", 1.0)
        rows = []
        for name, (cls, kind) in sorted(TABLE.items()):
            if cls == "derived":
                expected = exp[name]
                got = m[name]
            elif kind == "fixed_m":
                expected = control_m["foot_len_m"] * rs_ratio
                got = m["foot_len_m"]
            else:
                expected = control_m[name]
                got = m[name]
            ok, dev = check_row(name, kind, got, expected)
            rows.append({"landmark": name, "class": cls, "kind": kind,
                         "measured": round(got, 5),
                         "expected": round(expected, 5),
                         "deviation": round(dev, 5),
                         "template_value": round(exp[name], 5),
                         "pass": bool(ok)})
            all_pass = all_pass and ok
        result["references"][char] = {
            "build_record": rec, "measured": m, "rows": rows,
            "pass": all(r["pass"] for r in rows)}
        print("\n== %s (stature %.2f) ==" % (char, delta["stature_m"]))
        for r in rows:
            print("  %-16s %-8s meas %.5f  exp %.5f  dev %.5f  %s"
                  % (r["landmark"], r["class"], r["measured"],
                     r["expected"], r["deviation"],
                     "PASS" if r["pass"] else "FAIL"))
    result["verdict"] = "PASS" if all_pass else "FAIL"
    with open(os.path.join(outdir, "gate_result.json"), "w") as f:
        json.dump(result, f, indent=1, sort_keys=True)
    print("\nGATE:", result["verdict"])
    return 0 if all_pass else 1


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--out", required=True)
    ap.add_argument("--blender")
    a = ap.parse_args(argv)
    return run(a.out, a.blender)


if __name__ == "__main__":
    sys.exit(main())
