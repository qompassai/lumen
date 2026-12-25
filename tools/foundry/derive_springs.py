#!/usr/bin/env python3
"""derive_springs.py — R-6 spring derivation, named-profile route.

Resolves a foundry spec's `physics.spring_profile_ref.named_profiles`
against the named spring profiles in `spring_profiles.json` (the
Physics Atelier preset x feel vocabulary, landed as data under the
Owner's 2026-12-19 ADAPT ruling) and emits the R-6 derivation record:
per region, the derived PMX parameter set (mass, both dampings,
per-axis movement limits, per-axis angle limits, per-axis linear and
angular spring constants) at the spec's own height.

Binding discipline, same as the fleet R-6 derivers: values are bound
BY REFERENCE and derived here — never copied into the spec. A spec
region declared in `physics.soft_tissue_regions` but carrying no
named profile is recorded UNBOUND in the derivation record, never
defaulted. An unknown preset, an unknown feel, a malformed reference,
or a named region the spec does not declare is a refusal (named,
typed), never a silent fallback.

The defaults-table route (`spring_profile_ref.keys` against
one-import-defaults/1) stays with the fleet derivers
(fleet_springs.py / springs2.py); this module is the named-profile
route only, and says so when a spec carries no named profiles.

The derivation is the tool's own applyMotion() arithmetic, exactly:
    reach        = preset.move * height * 0.1
    move_limits  = feel.move_mult  * reach            (per axis, +/-)
    angle_limits = feel.angle_mult * preset.rot_deg   (per axis, +/-)
    lin_spring   = feel.lin_spring_mult * preset.stiff
    ang_spring   = feel.ang_spring_mult * preset.stiff * 0.65
    mass         = preset.mass * feel.mass_factor     (identity feel: raw)
    damp         = min(0.95, preset.damp  + feel.damp_delta)
    adamp        = min(0.97, preset.adamp + feel.adamp_delta)

Usage:
    python3 derive_springs.py <spec.json> <derivation_out.json>
        [--profiles spring_profiles.json]

Code surface: derive(spec, profiles) -> record dict (pure);
record_bytes(record) -> the deterministic byte form.
"""
import argparse
import hashlib
import json
import math
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
DEFAULT_PROFILES = os.path.join(HERE, "spring_profiles.json")
NAMESPACE = "atelier:"


class SpringRefusal(Exception):
    """A named, typed refusal: the derivation does not proceed."""


def load_profiles(path=DEFAULT_PROFILES):
    with open(path, "rb") as f:
        raw = f.read()
    profiles = json.loads(raw)
    if profiles.get("format") != "foundry-spring-profiles/1":
        raise SpringRefusal("profiles table format not recognised: %r"
                            % profiles.get("format"))
    return profiles, hashlib.sha256(raw).hexdigest()


def resolve_ref(ref, profiles):
    """'atelier:thigh/standard' -> (preset_key, preset, feel)."""
    if not isinstance(ref, str) or not ref.startswith(NAMESPACE):
        raise SpringRefusal(
            "profile ref %r does not carry the %r namespace" % (ref, NAMESPACE))
    body = ref[len(NAMESPACE):]
    parts = body.split("/")
    if len(parts) != 2 or not all(parts):
        raise SpringRefusal(
            "profile ref %r is not of the form atelier:<preset>/<feel>" % ref)
    preset_key, feel_key = parts
    preset = profiles["presets"].get(preset_key)
    if preset is None:
        raise SpringRefusal("unknown preset %r in ref %r (known: %s)"
                            % (preset_key, ref,
                               ", ".join(sorted(profiles["presets"]))))
    feel = None
    for cand in profiles["feels"]:
        if cand["key"] == feel_key:
            feel = cand
            break
    if feel is None:
        raise SpringRefusal("unknown feel %r in ref %r (known: %s)"
                            % (feel_key, ref,
                               ", ".join(f["key"] for f in profiles["feels"])))
    return preset_key, preset, feel


def derive_region(preset, feel, height, constants):
    """One region's derived parameter set (the applyMotion arithmetic)."""
    reach = preset["move"] * height * constants["reach_factor"]
    if feel.get("identity"):
        mass, damp, adamp = preset["mass"], preset["damp"], preset["adamp"]
    else:
        mass = preset["mass"] * feel["mass_factor"]
        damp = min(constants["damp_cap"], preset["damp"] + feel["damp_delta"])
        adamp = min(constants["adamp_cap"],
                    preset["adamp"] + feel["adamp_delta"])
    angle_deg = [m * preset["rot_deg"] for m in feel["angle_mult"]]
    return {
        "mass": mass,
        "damp": damp,
        "adamp": adamp,
        "height_m": height,
        "reach": reach,
        "move_limits": [m * reach for m in feel["move_mult"]],
        "angle_limits_deg": angle_deg,
        "angle_limits_rad": [math.radians(a) for a in angle_deg],
        "lin_spring": [m * preset["stiff"] for m in feel["lin_spring_mult"]],
        "ang_spring": [m * preset["stiff"] * constants["ang_spring_factor"]
                       for m in feel["ang_spring_mult"]],
    }


def derive(spec, profiles, spec_sha256=None, profiles_sha256=None):
    """Resolve a spec's named profiles into the R-6 derivation record."""
    physics = spec.get("physics") or {}
    ref = physics.get("spring_profile_ref") or {}
    named = ref.get("named_profiles")
    if not named:
        raise SpringRefusal(
            "spec carries no physics.spring_profile_ref.named_profiles; "
            "the defaults-table keys route is the fleet derivers' "
            "(fleet_springs.py / springs2.py), not this module's")
    height = spec.get("height")
    if not isinstance(height, (int, float)) or isinstance(height, bool) \
            or not height > 0:
        raise SpringRefusal(
            "spec height %r is not a positive number; the reach "
            "derivation needs the model's height in metres" % (height,))
    declared = physics.get("soft_tissue_regions")
    if declared is not None:
        for region in named:
            if region not in declared:
                raise SpringRefusal(
                    "named region %r is not in the spec's "
                    "soft_tissue_regions %s" % (region, declared))
    constants = profiles["constants"]
    regions = {}
    for region in sorted(named):
        preset_key, preset, feel = resolve_ref(named[region], profiles)
        entry = derive_region(preset, feel, float(height), constants)
        entry.update({
            "profile": named[region],
            "preset": preset_key,
            "feel": feel["key"],
            "feel_index": feel["index"],
        })
        # canonical key order is imposed by the dump; build in any order
        regions[region] = {k: entry[k] for k in (
            "profile", "preset", "feel", "feel_index", "mass", "damp",
            "adamp", "height_m", "reach", "move_limits",
            "angle_limits_deg", "angle_limits_rad", "lin_spring",
            "ang_spring")}
    unbound = {}
    if declared is not None:
        for region in declared:
            if region not in regions:
                unbound[region] = {
                    "status": "UNBOUND",
                    "reason": "declared in soft_tissue_regions but the "
                              "spec binds no named profile for it - "
                              "named, not defaulted",
                }
    record = {
        "format": "foundry-spring-derivation/1 (R-6 named-profile record; "
                  "the derived values are the Physics Atelier PMX "
                  "parameter set, resolved by name from the profiles "
                  "table - never copied into the spec)",
        "character": str(spec.get("character", "")).lower(),
        "canon_pin": {
            "spec_sha256": spec_sha256,
            "profiles_sha256": profiles_sha256,
            "profiles_format": profiles.get("format"),
        },
        "regions": regions,
        "unbound": unbound,
    }
    regions_hash = hashlib.sha256(
        json.dumps(regions, sort_keys=True).encode()).hexdigest()
    record["declaration_sha256"] = hashlib.sha256(
        ((spec_sha256 or "") + regions_hash).encode()).hexdigest()
    record["declaration_chain"] = ("sha256(spec_sha256_hex + "
                                   "sha256(canonical regions json)) "
                                   "(R-8 style chain, stated plainly)")
    return record


def record_bytes(record):
    return json.dumps(record, indent=1, sort_keys=True).encode()


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("spec")
    ap.add_argument("out")
    ap.add_argument("--profiles", default=DEFAULT_PROFILES)
    a = ap.parse_args(argv)
    with open(a.spec, "rb") as f:
        spec_bytes = f.read()
    spec = json.loads(spec_bytes)
    profiles, profiles_hash = load_profiles(a.profiles)
    try:
        record = derive(spec, profiles,
                        spec_sha256=hashlib.sha256(spec_bytes).hexdigest(),
                        profiles_sha256=profiles_hash)
    except SpringRefusal as e:
        sys.stderr.write("derive_springs: REFUSAL: %s\n" % e)
        return 2
    with open(a.out, "wb") as f:
        f.write(record_bytes(record))
    print("SPRINGS_OK", record["character"],
          record["declaration_sha256"])
    return 0


if __name__ == "__main__":
    sys.exit(main())
