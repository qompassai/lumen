#!/usr/bin/env python3
"""G-DET-1 harness (BUILD-PLAN tranche 3): the 25 shipped examples,
executed through the host bridge, fused mode.

Per example (seed key = its slug):
  * run 1 and run 2 under the strict namespace must both succeed and
    produce byte-identical GLBs (the twin-run claim);
  * the produced GLB's sha256 must equal the expectation file's hash —
    the shipped pred.glb's hash (byte-identity with the publisher's
    artefact, through our bridge);
  * an example the strict namespace refuses is also run permissive and
    reported by name: the gate's namespace-mode outcome is empirical
    (DESIGN 6.6), and a permissive-only example is an adjudication in
    the record, not a silent retry.

The expectation file is verifier-owned: the harness compares against
it, never against hashes it computed itself in the same run. A flipped
expectation must turn the run INVALID (the sentinel pair).

Usage: run_gdet1.py <space-clone> <probe> <expectations.json>
                    --bridge-flags "<flags for the probe's bridge verbs>"
"""

import json
import subprocess
import sys
from pathlib import Path


def probe_run(probe, flags, pred_py, slug, namespace):
    cmd = [probe, "run", str(pred_py), "--seed-key", slug,
           "--namespace", namespace] + flags
    out = subprocess.run(cmd, capture_output=True, text=True, timeout=900)
    if out.returncode != 0:
        return {"class": "PROBE-ERROR", "error": out.stderr[-400:]}
    doc = json.loads(out.stdout)
    rec = doc.get("record", {})
    return {"class": doc.get("class"), "sha256": rec.get("glb_sha256"),
            "error": rec.get("error", "")}


def main():
    space = Path(sys.argv[1])
    probe = sys.argv[2]
    expectations = json.loads(Path(sys.argv[3]).read_text(encoding="utf-8"))
    flags = []
    if "--bridge-flags" in sys.argv:
        flags = sys.argv[sys.argv.index("--bridge-flags") + 1].split()
    problems = []
    permissive_only = []
    rows = []
    for d in sorted((space / "examples").iterdir()):
        slug = d.name
        pred = d / "pred.py"
        if not pred.exists():
            continue
        want = expectations.get(slug)
        if want is None:
            problems.append((slug, "no expectation recorded"))
            continue
        r1 = probe_run(probe, flags, pred, slug, "strict")
        mode = "strict"
        if r1["class"] != "OK":
            rp = probe_run(probe, flags, pred, slug, "permissive")
            if rp["class"] == "OK":
                permissive_only.append(slug)
                r1, mode = rp, "permissive"
            else:
                problems.append((slug, f"strict: {r1['class']} ({r1['error']}); "
                                       f"permissive: {rp['class']} ({rp['error']})"))
                continue
        r2 = probe_run(probe, flags, pred, slug, mode)
        if r2["class"] != "OK":
            problems.append((slug, f"second run failed: {r2['class']} ({r2['error']})"))
            continue
        if r1["sha256"] != r2["sha256"]:
            problems.append((slug, f"twin-run differs: {r1['sha256']} vs {r2['sha256']}"))
        if r1["sha256"] != want:
            problems.append((slug, f"hash {r1['sha256']} != shipped expectation {want}"))
        rows.append((slug, mode, r1["sha256"]))
    for slug, mode, h in rows:
        print(f"  {slug}: mode={mode} sha256={h}")
    print(f"examples: {len(rows)} ok; permissive-only: {permissive_only}")
    print(f"problems: {len(problems)}")
    for p in problems:
        print("  PROBLEM", p)
    print("RUN PASS" if not problems else "RUN INVALID")
    return 0 if not problems else 1


if __name__ == "__main__":
    sys.exit(main())
