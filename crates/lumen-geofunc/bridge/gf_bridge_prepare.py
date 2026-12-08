#!/usr/bin/env python3
"""The GeoFunc bridge prepare envelope (DESIGN sections 6.3, 8.2).

    gf_bridge_prepare.py <job-dir> <input> <out-glb>

An uploaded mesh is parsed only inside this envelope: the extension
allowlist and the 50 MB cap are re-checked here (the Rust bridge checks
them first), the file is copied into the job directory, and the
upstream cas_demo prepare (mesh mode) runs under the executor's own
sandbox launcher with a memory cap and a 300 s wall cap. The record
(prepare_record.json) carries the applied memory rlimit, read back from
a probe process launched through the identical envelope (the G3 cure:
a hostile mesh is parsed under a cap, never on the host's own limits).

Blender and the upstream prepare script are located via bridge_env.json
beside this script when present, else the estate's pinned locations.
"""

import glob
import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

EXTENSIONS = {".glb", ".gltf", ".obj", ".stl", ".ply", ".fbx"}
MAX_BYTES = 50 * 1024 * 1024
MEM_GB = 4
TIMEOUT_S = 300


def slim(text, limit=600):
    text = " ".join(str(text).split())
    return text if len(text) <= limit else text[: limit - 3] + "..."


def locate():
    cfg = {}
    env_file = Path(__file__).with_name("bridge_env.json")
    if env_file.exists():
        cfg = json.loads(env_file.read_text(encoding="utf-8"))
    # The bridge runs this script with HOME set to the job directory,
    # so the estate locations resolve against the passwd home, never ~.
    import pwd

    home = pwd.getpwuid(os.getuid()).pw_dir
    blender = cfg.get("blender")
    if not blender:
        cands = sorted(glob.glob(f"{home}/.cache/cas_blender/blender-*/blender"))
        pinned = [c for c in cands if "5.0.1" in c]
        blender = (pinned or cands or [None])[-1]
    prepare = cfg.get("upstream_prepare")
    if not prepare:
        cands = sorted(glob.glob(
            f"{home}/.local/share/pax/code-any-shape-space-*/space/cas_demo/blender/prepare.py"))
        prepare = cands[-1] if cands else None
    return blender, prepare


def main(argv):
    if len(argv) != 4:
        print("usage: gf_bridge_prepare.py <job-dir> <input> <out-glb>", file=sys.stderr)
        return 2
    job_dir = Path(argv[1])
    src = Path(argv[2])
    out_glb = Path(argv[3])
    record = {"ok": False, "class": "infra", "error": "", "mem_gb": MEM_GB}

    def finish():
        (job_dir / "prepare_record.json").write_text(json.dumps(record, indent=1), encoding="utf-8")
        return 0

    ext = src.suffix.lower()
    if ext not in EXTENSIONS:
        record.update({"class": "refusal", "error": f"prepare-extension: {ext} is not in the allowlist"})
        return finish()
    try:
        size = src.stat().st_size
    except OSError as e:
        record["error"] = f"upload stat failed: {e}"
        return finish()
    if size > MAX_BYTES:
        record.update({"class": "over-cap", "error": f"prepare-size: {size} bytes over the {MAX_BYTES}-byte cap"})
        return finish()
    record["input_bytes"] = size

    blender, upstream = locate()
    if not blender or not upstream:
        record["error"] = "prepare envelope cannot locate Blender or the upstream prepare script"
        return finish()
    record["blender"] = blender
    record["upstream_prepare"] = upstream

    from geofunc.exec import sandbox

    local = job_dir / f"input{ext}"
    shutil.copyfile(src, local)
    prep_out = job_dir / "prep"
    prep_out.mkdir(exist_ok=True)

    # The read rules must cover the venv itself: a confined Python
    # cannot read its own pyvenv.cfg otherwise (the executor's worker
    # launches carry their runtime's paths the same way).
    venv_root = sys.prefix  # the venv root (bin/python is a symlink to the system interpreter; resolve() would leave the venv)
    readable = (venv_root, str(Path(blender).parent), str(Path(upstream).parent))
    # The rlimit read-back: a probe process under the identical envelope
    # reports its own RLIMIT_AS; the record carries what was applied.
    probe_cmd = sandbox.launch_cmd(
        [sys.executable, "-c",
         "import resource, json; print(json.dumps({"
         "'data': resource.getrlimit(resource.RLIMIT_DATA)[0], "
         "'as': resource.getrlimit(resource.RLIMIT_AS)[0]}))"],
        workdir=str(job_dir), writable=(str(job_dir),), mem_gb=MEM_GB,
        readable=readable,
    )
    try:
        probe = subprocess.run(probe_cmd, capture_output=True, text=True, timeout=60)
        got = json.loads(probe.stdout.strip().splitlines()[-1])
        # The launcher applies the memory cap as RLIMIT_DATA (the
        # executor's documented worker cap); the record carries the
        # read-back of the cap as applied, plus RLIMIT_AS for context.
        record["rlimit_data_bytes"] = got["data"]
        record["rlimit_as_bytes"] = got["as"]
    except Exception as e:  # noqa: BLE001
        record["error"] = f"rlimit read-back probe failed: {type(e).__name__}: {slim(e)}"
        return finish()

    cmd = sandbox.launch_cmd(
        [blender, "-b", "--factory-startup", "--python", upstream, "--",
         "--mode", "mesh", "--in", str(local), "--out-dir", str(prep_out)],
        workdir=str(job_dir), writable=(str(job_dir),), mem_gb=MEM_GB,
        readable=readable,
    )
    try:
        proc = subprocess.run(cmd, capture_output=True, text=True, timeout=TIMEOUT_S)
    except subprocess.TimeoutExpired:
        record["error"] = f"execution-timeout: prepare exceeded {TIMEOUT_S}s"
        return finish()
    except sandbox.SandboxUnavailable as e:
        record["error"] = f"sandbox-unavailable: {e}"
        return finish()
    (job_dir / "prepare-stdout.log").write_text(proc.stdout[-8000:], encoding="utf-8")
    (job_dir / "prepare-stderr.tail").write_text(proc.stderr[-4000:], encoding="utf-8")
    stats = None
    prep_err = None
    prep_ok = False
    for line in proc.stdout.splitlines():
        if line.startswith("PREP_STATS "):
            stats = json.loads(line[len("PREP_STATS "):])
        elif line.startswith("PREP_ERR "):
            prep_err = line[len("PREP_ERR "):]
        elif line.strip() == "PREP_OK":
            prep_ok = True
    if stats:
        record["stats"] = stats
    if prep_err is not None:
        if "faces" in prep_err and "at most" in prep_err:
            record.update({"class": "over-cap", "error": "prepare-faces: " + slim(prep_err)})
        else:
            record.update({"class": "refusal", "error": "prepare: " + slim(prep_err)})
        return finish()
    ref = prep_out / "ref.glb"
    if not prep_ok or not ref.exists():
        record["error"] = "prepare produced no reference GLB and no PREP_ERR: " + slim(proc.stdout[-300:])
        return finish()
    shutil.copyfile(ref, out_glb)
    record.update(ok=True, **{"class": "ok", "error": ""})
    return finish()


if __name__ == "__main__":
    sys.exit(main(sys.argv))
