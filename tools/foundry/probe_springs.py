#!/usr/bin/env python3
"""probe_springs.py — the R-6 named-profile probe.

    python3 probe_springs.py

Verifies the named-profile derivation (derive_springs.py against
spring_profiles.json) four ways, every gate with its control in the
same run:

  1. FIXTURES: derived parameter sets against values hand-computed
     from the mechanism census of record (assessment sec 3(c) and the
     tool's applyMotion source) — the literals below are the hand
     computation, not a re-run of the code under test.
  2. CONTROLS (the C1 analogue): unknown preset, unknown feel,
     missing namespace, malformed ref, and a named region the spec
     does not declare must each REFUSE by name.
  3. IDENTITY: the soft feel (source index 0) derives exactly the raw
     preset — the source's own identity branch.
  4. DETERMINISM: the same spec derived twice yields byte-identical
     records and identical declaration hashes.

Exit code 0 iff every check passes. Prints one line per check.
"""
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import derive_springs  # noqa: E402

TOL = 1e-9
FAILURES = []


def check(name, ok, detail=""):
    print("%s %s %s" % ("PASS" if ok else "FAIL", name, detail))
    if not ok:
        FAILURES.append(name)


def close(a, b):
    if isinstance(a, (list, tuple)):
        return len(a) == len(b) and all(close(x, y) for x, y in zip(a, b))
    return abs(a - b) <= TOL


def expect_region(name, preset_key, feel_key, height, want):
    profiles, _ = derive_springs.load_profiles()
    preset = profiles["presets"][preset_key]
    feel = next(f for f in profiles["feels"] if f["key"] == feel_key)
    got = derive_springs.derive_region(preset, feel, height,
                                       profiles["constants"])
    bad = [k for k in want if not close(got[k], want[k])]
    check("fixture %s" % name, not bad,
          "mismatch on %s" % bad if bad else "")


# --- 1. Fixtures, hand-computed from the census ---------------------
# thigh x standard (index 2), H = 1.0:
#   reach = .035*1*.1 = .0035
#   move  = [.34,.68,.72]*.0035 ; angle = 12*[.69,.72,.37]
#   lin   = 54*[2.08,1.70,1.60] ; ang = 54*.65*[1.66,1.57,2.10]
#   mass  = 1.25*.94 ; damp = .64+.14 ; adamp = .71+.13
expect_region("thigh/standard H=1.0", "thigh", "standard", 1.0, {
    "mass": 1.175, "damp": 0.78, "adamp": 0.84, "reach": 0.0035,
    "move_limits": [0.00119, 0.00238, 0.00252],
    "angle_limits_deg": [8.28, 8.64, 4.44],
    "lin_spring": [112.32, 91.8, 86.4],
    "ang_spring": [58.266, 55.107, 73.71]})

# belly x very_soft (index 1), H = 1.0:
#   reach = .028*.1 = .0028
#   move  = [1.55,1.58,1.45]*.0028 ; angle = 9*[1.40,1.33,1.45]
#   lin   = 32*[.50,.53,.61] ; ang = 32*.65*[.59,.66,.56]
#   mass  = .72*1.13 ; damp = .60-.08 ; adamp = .70-.08
expect_region("belly/very_soft H=1.0", "belly", "very_soft", 1.0, {
    "mass": 0.8136, "damp": 0.52, "adamp": 0.62, "reach": 0.0028,
    "move_limits": [0.00434, 0.004424, 0.00406],
    "angle_limits_deg": [12.6, 11.97, 13.05],
    "lin_spring": [16.0, 16.96, 19.52],
    "ang_spring": [12.272, 13.728, 11.648]})

# arm x firm (index 3), H = 1.0 - the adamp cap fires (.78+.20=.98 -> .97):
#   reach = .026*.1 = .0026
#   move  = [.18,.46,.52]*.0026 ; angle = 13*[.53,.54,.22]
#   lin   = 42*[3.12,2.45,2.28] ; ang = 42*.65*[2.36,2.25,3.05]
#   mass  = .65*.90 ; damp = min(.95, .70+.23) = .93
expect_region("arm/firm H=1.0 (adamp cap)", "arm", "firm", 1.0, {
    "mass": 0.585, "damp": 0.93, "adamp": 0.97, "reach": 0.0026,
    "move_limits": [0.000468, 0.001196, 0.001352],
    "angle_limits_deg": [6.89, 7.02, 2.86],
    "lin_spring": [131.04, 102.9, 95.76],
    "ang_spring": [64.428, 61.425, 83.265]})

# hip x soft (index 0), H = 1.0 - identity: the raw preset, derived.
expect_region("hip/soft H=1.0 (identity)", "hip", "soft", 1.0, {
    "mass": 1.12, "damp": 0.63, "adamp": 0.74, "reach": 0.0035,
    "move_limits": [0.0035, 0.0035, 0.0035],
    "angle_limits_deg": [11.0, 11.0, 11.0],
    "lin_spring": [40.0, 40.0, 40.0],
    "ang_spring": [26.0, 26.0, 26.0]})

# thigh x standard, H = 1.68 - height enters ONLY through reach:
#   reach = .035*1.68*.1 = .00588 ; move = [.34,.68,.72]*.00588
expect_region("thigh/standard H=1.68 (reach scaling)", "thigh",
              "standard", 1.68, {
    "mass": 1.175, "damp": 0.78, "adamp": 0.84, "reach": 0.00588,
    "move_limits": [0.0019992, 0.0039984, 0.0042336],
    "angle_limits_deg": [8.28, 8.64, 4.44],
    "lin_spring": [112.32, 91.8, 86.4],
    "ang_spring": [58.266, 55.107, 73.71]})

# --- 2. Controls: every one must refuse by name ----------------------
profiles, profiles_hash = derive_springs.load_profiles()


def expect_refusal(name, spec):
    try:
        derive_springs.derive(spec, profiles, spec_sha256="0" * 64,
                              profiles_sha256=profiles_hash)
    except derive_springs.SpringRefusal as e:
        check("control %s" % name, True, "refused: %s" % str(e)[:60])
        return
    check("control %s" % name, False, "derived instead of refusing")


BASE = {"character": "probe", "height": 1.68,
        "physics": {"soft_tissue_regions": ["thigh"],
                    "spring_profile_ref": {"named_profiles": {}}}}


def with_ref(region, ref):
    spec = json.loads(json.dumps(BASE))
    spec["physics"]["spring_profile_ref"]["named_profiles"] = {region: ref}
    return spec


expect_refusal("unknown preset", with_ref("thigh", "atelier:skirt/standard"))
expect_refusal("unknown feel", with_ref("thigh", "atelier:thigh/squishy"))
expect_refusal("missing namespace", with_ref("thigh", "thigh/standard"))
expect_refusal("malformed ref", with_ref("thigh", "atelier:thigh"))
expect_refusal("undeclared region", with_ref("belly", "atelier:belly/soft"))
expect_refusal("no named profiles", BASE)

# --- 3/4. Whole-spec derivation + determinism -----------------------
demo_path = os.path.join(HERE, "reference",
                         "springs_named_profile_spec.json")
with open(demo_path, "rb") as f:
    demo_bytes = f.read()
demo = json.loads(demo_bytes)
import hashlib  # noqa: E402
demo_hash = hashlib.sha256(demo_bytes).hexdigest()
r1 = derive_springs.derive(demo, profiles, spec_sha256=demo_hash,
                           profiles_sha256=profiles_hash)
r2 = derive_springs.derive(demo, profiles, spec_sha256=demo_hash,
                           profiles_sha256=profiles_hash)
check("determinism (byte-identical records)",
      derive_springs.record_bytes(r1) == derive_springs.record_bytes(r2))
check("demo spec regions derived",
      sorted(r1["regions"]) == ["belly", "hip", "thigh"],
      "regions=%s" % sorted(r1["regions"]))
check("demo spec declaration chain present",
      len(r1["declaration_sha256"]) == 64)

print("PROBE_%s" % ("PASS" if not FAILURES else "FAIL"))
sys.exit(1 if FAILURES else 0)
