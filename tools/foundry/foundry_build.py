#!/usr/bin/env python3
"""foundry_build.py — the hand-runnable foundry driver.

Build one character through the factory route, by hand:

    # from a proportion template + character delta:
    python3 foundry_build.py --template proportion-template-female.json \
        --delta deltas/template-female-165.json --out build/female165

    # from a foundry spec directly (e.g. the canonical reference):
    python3 foundry_build.py --spec reference/prima_spec.json \
        --out build/control

    # springs only (R-6 named profiles; no Blender build):
    python3 foundry_build.py --spec reference/springs_named_profile_spec.json \
        --out build/springs --springs-only

Runs the converter (template mode), then the D-654 builder under
Blender, and verifies the build record. Blender is found at
$FOUNDRY_BLENDER, else /opt/Blender/bin/blender, else `blender` on
PATH. Outputs land in the --out directory: the derived spec (template
mode), <character>.blend / .glb and build_record.json.
"""
import argparse
import json
import os
import shutil
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
BUILDER = os.path.join(HERE, "build_character.py")


def find_blender():
    env = os.environ.get("FOUNDRY_BLENDER")
    if env:
        return env
    for cand in ("/opt/Blender/bin/blender",):
        if os.path.exists(cand):
            return cand
    return shutil.which("blender") or "blender"


def build(spec_path, outdir, blender=None):
    """Run the factory builder for one spec; return the build record."""
    os.makedirs(outdir, exist_ok=True)
    spec_name = os.path.basename(spec_path)
    dest = os.path.join(outdir, spec_name)
    if os.path.abspath(spec_path) != os.path.abspath(dest):
        shutil.copyfile(spec_path, dest)
    cmd = [blender or find_blender(), "-b", "-Y", "--factory-startup",
           "--offline-mode", "-noaudio", "--python-exit-code", "1",
           "--python", BUILDER, "--", outdir, spec_name]
    print("foundry_build:", " ".join(cmd))
    r = subprocess.run(cmd, capture_output=True, text=True)
    if r.returncode != 0:
        sys.stderr.write(r.stdout[-4000:])
        sys.stderr.write(r.stderr[-4000:])
        raise SystemExit("foundry_build: builder failed rc=%d"
                         % r.returncode)
    rec_path = os.path.join(outdir, "build_record.json")
    if not os.path.exists(rec_path):
        raise SystemExit("foundry_build: no build_record.json produced")
    rec = json.load(open(rec_path))
    print("foundry_build: bones=%s body_verts=%s glb=%s"
          % (rec["bones"], rec["body"]["verts"],
             rec["outputs"]["glb"]))
    return rec


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--template")
    ap.add_argument("--delta")
    ap.add_argument("--spec")
    ap.add_argument("--out", required=True)
    ap.add_argument("--blender")
    ap.add_argument("--derive-springs", action="store_true",
                    help="also derive the spec's named spring profiles "
                         "(R-6) into <out>/spring_derivation.json")
    ap.add_argument("--springs-only", action="store_true",
                    help="derive springs only; do not run the builder")
    a = ap.parse_args(argv)
    spec_path = a.spec
    if a.template:
        if not a.delta:
            ap.error("--template requires --delta")
        os.makedirs(a.out, exist_ok=True)
        delta = json.load(open(a.delta))
        spec_path = os.path.join(
            a.out, "%s_spec.json" % delta["character"].lower())
        import template_to_spec
        spec = template_to_spec.convert(json.load(open(a.template)),
                                        delta)
        with open(spec_path, "w") as f:
            json.dump(spec, f, indent=1, sort_keys=True)
            f.write("\n")
        print("foundry_build: derived spec ->", spec_path)
    if not spec_path:
        ap.error("give --spec or --template/--delta")
    if a.derive_springs or a.springs_only:
        os.makedirs(a.out, exist_ok=True)
        import hashlib

        import derive_springs
        with open(spec_path, "rb") as f:
            spec_bytes = f.read()
        profiles, profiles_hash = derive_springs.load_profiles()
        try:
            record = derive_springs.derive(
                json.loads(spec_bytes), profiles,
                spec_sha256=hashlib.sha256(spec_bytes).hexdigest(),
                profiles_sha256=profiles_hash)
        except derive_springs.SpringRefusal as e:
            raise SystemExit("foundry_build: springs REFUSAL: %s" % e)
        out_path = os.path.join(a.out, "spring_derivation.json")
        with open(out_path, "wb") as f:
            f.write(derive_springs.record_bytes(record))
        print("foundry_build: spring derivation ->", out_path,
              "regions:", ", ".join(sorted(record["regions"])))
        if a.springs_only:
            return 0
    build(spec_path, a.out, a.blender)
    return 0


if __name__ == "__main__":
    sys.exit(main())
