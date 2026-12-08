#!/usr/bin/env python3
"""G-VAL harness (BUILD-PLAN tranche 2): run the host validator over the
standing corpus and compare against a verifier-owned expectation file.

The expectation file maps case id -> expected validator class:
  VALID | INVALID | UNCENSUSABLE | EXTERNAL (VALID with external routes)
  | ANY-INVALID (INVALID or UNCENSUSABLE)

The run reports PASS only when every expectation holds. Any disagreement
makes the run INVALID (not PASS, not FAIL) and names the case — which is
what the gate's sentinel pair exercises: one expectation in the file is
the true one (must-pass) and one is flipped (must-fail); a harness that
reports PASS against the flipped file is itself invalid.

Usage: run_gval.py <github-clone> <space-clone> <probe> <expectations.json>
                   [--examples-only] [--dump DIR]
"""

import json
import subprocess
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
from build_corpus_manifest import Eval, Fail  # noqa: E402
import ast  # noqa: E402


def extract_cases(gh):
    conf = Path(gh) / "geofunc" / "tests" / "conformance"
    tree = ast.parse((conf / "cases.py").read_text(encoding="utf-8"))
    ev = Eval()
    cases = []

    def take_case(call):
        kw = {}
        for k in call.keywords:
            try:
                kw[k.arg] = ev.ev(k.value)
            except Fail:
                kw[k.arg] = None
        cases.append({
            "id": ev.ev(call.args[0]),
            "text": ev.ev(call.args[3]),
            "namespace": kw.get("namespace") or "strict",
            "extra": bool(kw.get("extra")),
        })

    def take_stmt(stmt):
        if isinstance(stmt, ast.Assign) and len(stmt.targets) == 1 \
                and isinstance(stmt.targets[0], ast.Name):
            try:
                ev.env[stmt.targets[0].id] = ev.ev(stmt.value)
            except Fail:
                pass
            return
        if isinstance(stmt, ast.Expr) and isinstance(stmt.value, ast.Call) \
                and isinstance(stmt.value.func, ast.Name) and stmt.value.func.id == "case":
            take_case(stmt.value)
            return
        if isinstance(stmt, ast.For):
            for row in ev.ev(stmt.iter):
                ev.env[stmt.target.id] = row
                for s2 in stmt.body:
                    take_stmt(s2)

    for stmt in tree.body:
        take_stmt(stmt)
    golden = json.loads((conf / "golden" / "blender-5.0.1.json").read_text(encoding="utf-8"))
    for c in cases:
        g = golden["cases"][c["id"]]
        c["golden_ok"] = bool(g.get("ok"))
        c["golden_kind"] = g.get("kind")
        c["golden_error"] = g.get("error")
    return cases


def validate(probe, text, namespace, tmp):
    f = Path(tmp) / "prog.py"
    f.write_text(text, encoding="utf-8")
    out = subprocess.run([probe, "validate", str(f), "--namespace", namespace],
                         capture_output=True, text=True, timeout=60)
    return json.loads(out.stdout)


def matches(expected, verdict):
    cls = verdict["verdict"]
    if expected == "VALID":
        return cls == "VALID" and not verdict["external_routes"]
    if expected == "EXTERNAL":
        return cls == "VALID" and bool(verdict["external_routes"])
    if expected == "ANY-INVALID":
        return cls in ("INVALID", "UNCENSUSABLE")
    return cls == expected


def main():
    gh, space, probe, exp_path = sys.argv[1:5]
    dump = None
    if "--dump" in sys.argv:
        dump = Path(sys.argv[sys.argv.index("--dump") + 1])
        dump.mkdir(parents=True, exist_ok=True)
    expectations = json.loads(Path(exp_path).read_text(encoding="utf-8"))
    cases = extract_cases(gh)
    disagreements = []
    counts = {}
    with tempfile.TemporaryDirectory() as tmp:
        for c in cases:
            verdict = validate(probe, c["text"], c["namespace"], tmp)
            if dump:
                (dump / f"{c['id']}.json").write_text(json.dumps(
                    {"case": {k: c[k] for k in ("id", "namespace", "extra", "golden_ok",
                                                "golden_kind", "golden_error")},
                     "verdict": verdict}, indent=1))
            exp = expectations.get(c["id"])
            if isinstance(exp, dict):
                exp = exp["expect"]
            if exp is None:
                disagreements.append((c["id"], "no expectation recorded", verdict["rendered"]))
                continue
            key = (exp, verdict["verdict"], "ok" if matches(exp, verdict) else "DISAGREE")
            counts[key] = counts.get(key, 0) + 1
            if not matches(exp, verdict):
                disagreements.append((c["id"], f"expected {exp}", verdict["rendered"],
                                        c["golden_kind"], c["golden_error"]))
        # the 25 examples: all must validate VALID (strict posture)
        examples_dir = Path(space) / "examples"
        example_failures = []
        for d in sorted(examples_dir.iterdir()):
            if not (d / "pred.py").exists():
                continue
            out = subprocess.run([probe, "validate", str(d / "pred.py")],
                                 capture_output=True, text=True, timeout=60)
            v = json.loads(out.stdout)
            if v["verdict"] != "VALID":
                example_failures.append((d.name, v["rendered"]))
    print(f"cases: {len(cases)}; disagreements: {len(disagreements)}")
    for d in disagreements:
        print("  DISAGREE", d)
    print(f"examples failing VALID: {len(example_failures)}")
    for d in example_failures:
        print("  EXAMPLE", d)
    if disagreements or example_failures:
        print("RUN INVALID")
        return 1
    print("RUN PASS")
    return 0


if __name__ == "__main__":
    sys.exit(main())
