#!/usr/bin/env python3
"""G-DET-2 harness (BUILD-PLAN tranche 3): the seed controls.

The fixture (fixtures/seed_posts.py) draws from the programme
namespace's `random` root, which the reset contract seeds from the
run's literal seed. Through the bridge:

  * two runs under seed key A produce byte-identical GLBs;
  * one run under seed key B produces a different GLB;
  * every record's seed_literal equals the registry seed rule
    (first 32 bits of sha256 of the key) computed independently here.

Usage: run_gdet2.py <fixture.py> <probe> --bridge-flags "<flags>"
"""

import hashlib
import json
import subprocess
import sys
from pathlib import Path


def seed_for(key):
    return int(hashlib.sha256(str(key).encode()).hexdigest()[:8], 16)


def probe_run(probe, flags, fixture, key):
    cmd = [probe, "run", str(fixture), "--seed-key", key] + flags
    out = subprocess.run(cmd, capture_output=True, text=True, timeout=900)
    if out.returncode != 0:
        return {"class": "PROBE-ERROR", "error": out.stderr[-400:]}
    doc = json.loads(out.stdout)
    rec = doc.get("record", {})
    return {"class": doc.get("class"), "sha256": rec.get("glb_sha256"),
            "seed_literal": rec.get("seed_literal"), "error": rec.get("error", "")}


def main():
    fixture = Path(sys.argv[1])
    probe = sys.argv[2]
    flags = []
    if "--bridge-flags" in sys.argv:
        flags = sys.argv[sys.argv.index("--bridge-flags") + 1].split()
    problems = []
    a1 = probe_run(probe, flags, fixture, "gdet2-key-a")
    a2 = probe_run(probe, flags, fixture, "gdet2-key-a")
    b1 = probe_run(probe, flags, fixture, "gdet2-key-b")
    for name, r in (("A1", a1), ("A2", a2), ("B1", b1)):
        if r["class"] != "OK":
            problems.append((name, f"run failed: {r['class']} ({r.get('error')})"))
    if not problems:
        if a1["sha256"] != a2["sha256"]:
            problems.append(("twin", f"same key differs: {a1['sha256']} vs {a2['sha256']}"))
        if a1["sha256"] == b1["sha256"]:
            problems.append(("seed", "different keys produced identical GLBs: "
                                     "the seed does not govern the draws"))
        for name, r, key in (("A1", a1, "gdet2-key-a"), ("A2", a2, "gdet2-key-a"),
                             ("B1", b1, "gdet2-key-b")):
            if r["seed_literal"] != seed_for(key):
                problems.append((name, f"seed_literal {r['seed_literal']} != seed_for({key}) "
                                       f"= {seed_for(key)}"))
    print(f"A: {a1.get('sha256')}  B: {b1.get('sha256')}")
    print(f"problems: {len(problems)}")
    for p in problems:
        print("  PROBLEM", p)
    print("RUN PASS" if not problems else "RUN INVALID")
    return 0 if not problems else 1


if __name__ == "__main__":
    sys.exit(main())
