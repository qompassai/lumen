#!/usr/bin/env python3
"""The GeoFunc bridge driver (DESIGN section 8.1): the only Python the
host bridge runs. Invoked by the Rust bridge under the executor venv's
Python, in exactly two shapes:

    gf_bridge_driver.py --doctor <blender>     environment report (JSON)
    gf_bridge_driver.py <job-dir>              one programme, one process

The job directory carries program.py and job.json (written by the Rust
bridge); the driver writes record.json there and, on success, out.glb.
The driver's record classes are ok / refusal / infra / programme; the
Rust bridge adds the host classes (OVER-CAP) and the GLB stamps.

The sandbox self-test runs before every programme: a failed self-test
is an infra refusal, never a degraded run (the G1 cure, DESIGN 6.2).
"""

import json
import sys
from pathlib import Path


def slim(text, limit=600):
    text = " ".join(str(text).split())
    return text if len(text) <= limit else text[: limit - 3] + "..."


def doctor(blender):
    import importlib.metadata as md
    import subprocess

    out = {
        "blender_version": "",
        "geofunc_version": "",
        "extra_objects": None,
        "landlock_abi": 0,
        "sandbox_selftest_ok": False,
        "sandbox_detail": "",
    }
    try:
        r = subprocess.run([blender, "--version"], capture_output=True, text=True, timeout=60)
        first = (r.stdout or "").splitlines()[0] if r.stdout else ""
        out["blender_version"] = first.replace("Blender", "").strip()
    except Exception as e:  # noqa: BLE001
        out["sandbox_detail"] = f"blender --version failed: {type(e).__name__}: {e}"
    try:
        out["geofunc_version"] = md.version("geofunc")
    except Exception as e:  # noqa: BLE001
        out["sandbox_detail"] = f"geofunc version unreadable: {e}"
    try:
        out["extra_objects"] = md.version("geofunc-extra-objects")
    except Exception:  # noqa: BLE001
        out["extra_objects"] = None
    from geofunc.exec import sandbox

    try:
        out["landlock_abi"] = int(sandbox.landlock_abi())
    except Exception:  # noqa: BLE001
        out["landlock_abi"] = 0
    try:
        st = sandbox.selftest()
        out["sandbox_selftest_ok"] = bool(st.get("pass"))
        if not out["sandbox_selftest_ok"]:
            out["sandbox_detail"] = "selftest probes failed: " + slim(
                json.dumps(st.get("unexpected", {})) or json.dumps(st.get("probes", {}))
            )
        elif out["landlock_abi"] < 1:
            # The library's self-test passes on its remaining layers,
            # but the estate's posture is Landlock-required (the
            # executor's confine(mode="require") refuses without it,
            # and a run under this doctor DID refuse in the G-CURE G1
            # test while the self-test alone still passed). The doctor
            # reports the pinned environment, not the weakest one.
            out["sandbox_selftest_ok"] = False
            out["sandbox_detail"] = (
                "landlock ABI 0: the Landlock layer the estate pins is unavailable "
                "(selftest passed on its other layers; confine(mode='require') refuses)"
            )
    except sandbox.SandboxUnavailable as e:
        out["sandbox_detail"] = f"sandbox-unavailable: {e}"
    except Exception as e:  # noqa: BLE001
        out["sandbox_detail"] = f"selftest error: {type(e).__name__}: {e}"
    print(json.dumps(out))
    return 0


def classify_error(error):
    """The executor record's error text -> the driver's class."""
    e = str(error or "")
    low = e.lower()
    if "sandbox" in low and ("unavailable" in low or "no landlock" in low):
        return "infra", "sandbox-unavailable: " + slim(e)
    if "timed out" in low or "timeout" in low:
        return "infra", "execution-timeout: " + slim(e)
    if e.startswith("Refused") or "refuse:" in e or "Refusal" in e or "refused" in low:
        return "refusal", slim(e)
    return "programme", slim(e)


def run_job(job_dir):
    job_dir = Path(job_dir)
    job = json.loads((job_dir / "job.json").read_text(encoding="utf-8"))
    text = (job_dir / "program.py").read_text(encoding="utf-8")
    record = {
        "ok": False,
        "class": "infra",
        "error": "",
        "seed_key": job["seed_key"],
        "seed_literal": job["seed"],
        "namespace": job["namespace"],
    }

    def finish():
        (job_dir / "record.json").write_text(json.dumps(record, indent=1), encoding="utf-8")
        return 0

    # The G1 cure: the sandbox self-test gates the run. No self-test,
    # no programme — and no degraded mode behind it.
    from geofunc.exec import sandbox

    try:
        st = sandbox.selftest()
        if not st.get("pass"):
            record["error"] = "sandbox-unavailable: selftest probes failed: " + slim(
                json.dumps(st.get("unexpected", {})) or json.dumps(st.get("probes", {}))
            )
            return finish()
    except sandbox.SandboxUnavailable as e:
        record["error"] = f"sandbox-unavailable: {e}"
        return finish()
    except Exception as e:  # noqa: BLE001
        record["error"] = f"sandbox-unavailable: selftest error: {type(e).__name__}: {e}"
        return finish()

    import geofunc

    try:
        rec = geofunc.run(
            text,
            str(job_dir / "out.glb"),
            seed_key=job["seed_key"],
            blender=job["blender"],
            timeout=job["timeout_s"],
            mem_gb=job["mem_gb"],
            sandbox=True,
            strict=(job["namespace"] == "strict"),
            extra_objects=bool(job["extra_objects"]),
            mode="exec",
        )
    except sandbox.SandboxUnavailable as e:
        record["error"] = f"sandbox-unavailable: {e}"
        return finish()
    except TimeoutError as e:
        record["error"] = f"execution-timeout: {slim(e)}"
        return finish()
    except FileNotFoundError as e:
        record["error"] = f"infra: {slim(e)}"
        return finish()
    except Exception as e:  # noqa: BLE001
        record["class"] = "programme"
        record["error"] = slim(f"{type(e).__name__}: {e}")
        return finish()

    for key in ("dt", "n_verts", "n_faces", "n_objects", "gf_profile", "gf_namespace", "note"):
        if key in rec:
            record[key] = rec[key]
    if rec.get("seed_literal") != job["seed"]:
        record["error"] = (
            f"seed disagreement: host computed {job['seed']}, "
            f"executor record carries {rec.get('seed_literal')!r}"
        )
        return finish()
    record["seed_literal"] = rec.get("seed_literal")
    if rec.get("ok"):
        record["ok"] = True
        record["class"] = "ok"
        record["error"] = ""
    else:
        cls, err = classify_error(rec.get("error", ""))
        record["class"] = cls
        record["error"] = err
    return finish()


def main(argv):
    if len(argv) >= 3 and argv[1] == "--doctor":
        return doctor(argv[2])
    if len(argv) == 2:
        return run_job(argv[1])
    print("usage: gf_bridge_driver.py --doctor <blender> | <job-dir>", file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv))
