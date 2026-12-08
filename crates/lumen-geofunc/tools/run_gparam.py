#!/usr/bin/env python3
"""G-PARAM harness (BUILD-PLAN tranche 2): the host parameter mechanism
against the publisher's own cas_demo/params.py, over the 25 examples and
every conformance programme that carries parameters.

Per programme:
  * find_params agreement: key, value, is_int, byte span, range, step,
    line — field by field against the publisher's implementation;
  * identity apply: applying each parameter's own value reproduces the
    text byte-for-byte (both implementations), or both agree on the
    same normalised text (a non-canonical literal, reported by name);
  * planted change: one parameter set to a new value — the host's
    rewrite is byte-identical to the publisher's, and
    only_constants_changed holds for it;
  * planted non-constant change (a word renamed): 
    only_constants_changed must fail.

Usage: run_gparam.py <github-clone> <space-clone> <probe>
"""

import importlib.util
import json
import subprocess
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
from run_gval import extract_cases  # noqa: E402


def load_publisher_params(space):
    path = Path(space) / "cas_demo" / "params.py"
    spec = importlib.util.spec_from_file_location("cas_params", path)
    mod = importlib.util.module_from_spec(spec)
    sys.modules["cas_params"] = mod  # @dataclass looks its module up here
    spec.loader.exec_module(mod)
    return mod


def probe_params(probe, f):
    out = subprocess.run([probe, "params", str(f)], capture_output=True, text=True, timeout=60)
    return json.loads(out.stdout)["params"]


def probe_apply(probe, f, sets):
    cmd = [probe, "params", str(f)]
    for k, v in sets:
        cmd += ["--set", f"{k}={v!r}"]
    out = subprocess.run(cmd, capture_output=True, text=True, timeout=60)
    if out.returncode != 0:
        raise RuntimeError(f"probe apply failed: {out.stderr}")
    return out.stdout


def probe_constants(probe, fa, fb):
    out = subprocess.run([probe, "constants-check", str(fa), str(fb)],
                         capture_output=True, text=True, timeout=60)
    return json.loads(out.stdout)["only_constants_changed"]


def main():
    gh, space, probe = sys.argv[1:4]
    pub = load_publisher_params(space)
    texts = {}
    for d in sorted((Path(space) / "examples").iterdir()):
        if (d / "pred.py").exists():
            texts[f"example:{d.name}"] = (d / "pred.py").read_text(encoding="utf-8")
    for c in extract_cases(gh):
        texts[f"case:{c['id']}"] = c["text"]

    problems = []
    n_param_texts = 0
    n_params = 0
    noncanonical = []
    with tempfile.TemporaryDirectory() as tmp:
        f = Path(tmp) / "prog.py"
        f2 = Path(tmp) / "prog2.py"
        for name, text in sorted(texts.items()):
            py_params, _ = pub.find_params(text, limit=10_000)
            if not py_params:
                continue
            n_param_texts += 1
            n_params += len(py_params)
            f.write_text(text, encoding="utf-8")
            rs_params = probe_params(probe, f)
            if len(rs_params) != len(py_params):
                problems.append((name, f"param count {len(rs_params)} vs publisher {len(py_params)}"))
                continue
            for rp, pp in zip(rs_params, py_params):
                want = {"key": pp.key, "value": pp.value, "is_int": pp.is_int,
                        "start": pp.start, "end": pp.end, "minimum": pp.minimum,
                        "maximum": pp.maximum, "step": pp.step, "line": pp.line}
                for k, v in want.items():
                    if rp[k] != v:
                        problems.append((name, f"{pp.key}.{k}: host {rp[k]!r} vs publisher {v!r}"))
            # identity apply, both implementations
            own = [(p.key, p.value) for p in py_params]
            try:
                rs_out = probe_apply(probe, f, own)
            except RuntimeError as e:
                problems.append((name, f"host identity apply failed: {e}"))
                continue
            py_out = pub.apply_params(text, py_params, [p.value for p in py_params])
            if rs_out != py_out:
                problems.append((name, "identity apply: host output != publisher output"))
            if rs_out != text:
                noncanonical.append(name)
            # planted constant change on the first parameter
            p0 = py_params[0]
            new_value = p0.value + (1 if p0.is_int else 0.125)
            rs_changed = probe_apply(probe, f, [(p0.key, new_value)])
            py_changed = pub.apply_params(text, py_params,
                                          [new_value] + [p.value for p in py_params[1:]])
            if rs_changed != py_changed:
                problems.append((name, "planted change: host output != publisher output"))
            f2.write_text(rs_changed, encoding="utf-8")
            if not probe_constants(probe, f, f2):
                problems.append((name, "only_constants_changed False on a constant-only change"))
            # planted non-constant change
            mutated = rs_changed.replace("gf.", "gx.", 1) if "gf." in rs_changed else rs_changed + "\nX = 1\n"
            f2.write_text(mutated, encoding="utf-8")
            if probe_constants(probe, f, f2):
                problems.append((name, "only_constants_changed True on a non-constant change"))
    print(f"parameterised programmes: {n_param_texts}; parameters compared: {n_params}")
    print(f"identity apply not byte-identical (non-canonical literal): {len(noncanonical)} {noncanonical}")
    print(f"problems: {len(problems)}")
    for p in problems:
        print("  PROBLEM", p)
    print("RUN PASS" if not problems else "RUN INVALID")
    return 0 if not problems else 1


if __name__ == "__main__":
    sys.exit(main())
