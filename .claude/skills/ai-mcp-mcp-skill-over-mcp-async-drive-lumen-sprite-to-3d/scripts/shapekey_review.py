#!/usr/bin/env python3
"""Fresh-context shape-key review pass — the guard tool (FacialForge C2).

Protocol: references/SHAPEKEY-REVIEW.md. The tool makes three
things mechanical — fresh context, a protected state, bounded
rounds — over a canonical state document (shapekey-state/1):

  {"format": "shapekey-state/1", "mesh_id": str,
   "keys": {name: {"coords": [[x, y, z], ...]}},
   "protected": {"bones": ..., "weights": ..., "modifiers": ...,
                 "materials": ..., "transforms": ...}}

Commands:
  freeze  --state S --target KEY --author-session ID
          --allowlist i,j,k --inputs name=path[,name=path...]
          --contract id@version --out pack.json
  begin   --pack P --state S --reviewer-session ID
  observe --pack P --angle front|left45|right45|left90|right90
  apply   --pack P --state S --correction C --out newstate.json
  verdict --pack P --state S --verdict passed|needs_review|not_assessed
  --selftest

Named refusals (exit 1, nothing written):
  SAME_CONTEXT            reviewer session == author session
  INPUT_HASH_MISMATCH     a frozen input changed after freeze
  ROUND_CAP               a 4th round was attempted
  ROUND_OPEN / NO_ROUND   round bookkeeping violations
  FINAL_ROUND_READ_ONLY   a write attempted in round 3
  PROTECTED_STATE_CHANGED <section>   anything but the target key
  OUT_OF_TARGET_CHANGE <key>          another key's coordinates
  VERTEX_NOT_ALLOWED <i>             a vertex outside the allowlist
  VERDICT_PRECONDITION <gap>          passed without all five
                                      angles, or geometry moved
                                      after the round's capture

Stdlib only.
"""

import argparse
import copy
import hashlib
import json
import sys

ANGLES = ["front", "left45", "right45", "left90", "right90"]
MAX_ROUNDS = 3


class Refusal(Exception):
    pass


def canon(obj):
    return json.dumps(obj, sort_keys=True, separators=(",", ":")).encode()


def sha(obj):
    return hashlib.sha256(canon(obj)).hexdigest()


def file_sha(path):
    h = hashlib.sha256()
    with open(path, "rb") as fh:
        for chunk in iter(lambda: fh.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def load_json(path):
    with open(path, encoding="utf-8") as fh:
        return json.load(fh)


def save_json(obj, path):
    with open(path, "w", encoding="utf-8") as fh:
        json.dump(obj, fh, indent=1, sort_keys=True)
        fh.write("\n")


def check_state(state):
    if not isinstance(state, dict) or state.get("format") != "shapekey-state/1":
        raise Refusal("SCHEMA state is not shapekey-state/1")
    if not isinstance(state.get("keys"), dict) or \
            not isinstance(state.get("protected"), dict):
        raise Refusal("SCHEMA state needs keys{} and protected{}")


def protected_view(state, target):
    view = copy.deepcopy(state)
    view.get("keys", {}).get(target, {}).pop("coords", None)
    return view


def target_hash(state, target):
    key = state.get("keys", {}).get(target)
    if key is None:
        raise Refusal(f"SCHEMA no such key {target}")
    return sha(key.get("coords"))


def open_round(pack):
    for rnd in pack["rounds"]:
        if rnd["status"] == "open":
            return rnd
    return None


def cmd_freeze(args):
    state = load_json(args.state)
    check_state(state)
    if args.target not in state["keys"]:
        raise Refusal(f"SCHEMA no such key {args.target}")
    inputs = {}
    for pair in (args.inputs or "").split(","):
        if not pair:
            continue
        name, _, path = pair.partition("=")
        if not name or not path:
            raise Refusal(f"SCHEMA input {pair!r} is not name=path")
        inputs[name] = {"path": path, "sha256": file_sha(path)}
    allowlist = sorted({int(i) for i in
                        (args.allowlist or "").split(",") if i != ""})
    pack = {
        "format": "shapekey-review-pack/1",
        "mesh_id": state.get("mesh_id"),
        "target_key": args.target,
        "author_session": args.author_session,
        "contract_ref": args.contract,
        "protected_hash": sha(protected_view(state, args.target)),
        "target_hash_at_freeze": target_hash(state, args.target),
        "allowlist": allowlist,
        "inputs": inputs,
        "rounds": [],
        "status": "open",
    }
    save_json(pack, args.out)
    print(f"froze review pack for {args.target}: protected "
          f"{pack['protected_hash'][:12]}…, target "
          f"{pack['target_hash_at_freeze'][:12]}…, "
          f"{len(inputs)} inputs, allowlist {len(allowlist)} verts")


def cmd_begin(args):
    pack = load_json(args.pack)
    state = load_json(args.state)
    check_state(state)
    if args.reviewer_session == pack["author_session"]:
        raise Refusal("SAME_CONTEXT reviewer session equals the author "
                      "session; this pass requires a fresh context")
    if open_round(pack) is not None:
        raise Refusal("ROUND_OPEN a round is already open")
    if len(pack["rounds"]) >= MAX_ROUNDS:
        raise Refusal("ROUND_CAP the pass is bounded at 3 rounds; the "
                      "key returns to authoring as a new job")
    for name, entry in pack["inputs"].items():
        if file_sha(entry["path"]) != entry["sha256"]:
            raise Refusal(f"INPUT_HASH_MISMATCH {name} changed after "
                          "freeze; frozen means frozen")
    rnd = {"round": len(pack["rounds"]) + 1,
           "reviewer_session": args.reviewer_session,
           "read_only": len(pack["rounds"]) + 1 == MAX_ROUNDS,
           "capture_hash": target_hash(state, pack["target_key"]),
           "observed": [], "corrected": False, "verdict": None,
           "status": "open"}
    pack["rounds"].append(rnd)
    save_json(pack, args.pack)
    print(f"round {rnd['round']} open (read_only={rnd['read_only']}), "
          f"capture {rnd['capture_hash'][:12]}…")


def cmd_observe(args):
    pack = load_json(args.pack)
    rnd = open_round(pack)
    if rnd is None:
        raise Refusal("NO_ROUND observe requires an open round")
    if args.angle not in ANGLES:
        raise Refusal(f"SCHEMA angle {args.angle} not in {ANGLES}")
    if args.angle not in rnd["observed"]:
        rnd["observed"].append(args.angle)
    save_json(pack, args.pack)
    print(f"observed {args.angle} ({len(rnd['observed'])}/5)")


def differing_sections(before, after, target):
    """Name every section that differs outside the target's coords."""
    names = []
    for key_name, key in before.get("keys", {}).items():
        if key_name == target:
            continue
        if after.get("keys", {}).get(key_name) != key:
            names.append(f"key:{key_name}")
    for section, value in before.get("protected", {}).items():
        if after.get("protected", {}).get(section) != value:
            names.append(f"protected:{section}")
    return names


def cmd_apply(args):
    pack = load_json(args.pack)
    state = load_json(args.state)
    correction = load_json(args.correction)
    check_state(state)
    check_state(correction)
    rnd = open_round(pack)
    if rnd is None:
        raise Refusal("NO_ROUND apply requires an open round")
    if rnd["read_only"]:
        raise Refusal("FINAL_ROUND_READ_ONLY round 3 observes and "
                      "verdicts only; no writes")
    target = pack["target_key"]
    if sha(protected_view(correction, target)) != pack["protected_hash"]:
        sections = differing_sections(state, correction, target)
        raise Refusal("PROTECTED_STATE_CHANGED "
                      + (", ".join(sections) if sections else "<unknown>"))
    before = state["keys"][target].get("coords", [])
    after = correction["keys"][target].get("coords", [])
    if len(before) != len(after):
        raise Refusal("PROTECTED_STATE_CHANGED key vertex count changed")
    changed = [i for i, (a, b) in enumerate(zip(before, after)) if a != b]
    outside = [i for i in changed if i not in set(pack["allowlist"])]
    if outside:
        raise Refusal(f"VERTEX_NOT_ALLOWED {outside[0]}")
    save_json(correction, args.out)
    rnd["corrected"] = True
    rnd["verdict"] = "needs_review"
    rnd["status"] = "closed"
    save_json(pack, args.pack)
    print(f"correction applied: {len(changed)} verts moved, all inside "
          "the allowlist; round closed as corrected — the key loops "
          "back for re-capture and re-review")


def cmd_verdict(args):
    pack = load_json(args.pack)
    state = load_json(args.state)
    check_state(state)
    rnd = open_round(pack)
    if rnd is None:
        raise Refusal("NO_ROUND verdict requires an open round")
    if args.verdict == "passed":
        missing = [a for a in ANGLES if a not in rnd["observed"]]
        if missing:
            raise Refusal(f"VERDICT_PRECONDITION angles unobserved: "
                          f"{', '.join(missing)}")
        current = target_hash(state, pack["target_key"])
        if current != rnd["capture_hash"]:
            raise Refusal("VERDICT_PRECONDITION geometry moved after "
                          "the round's capture; the geometry that "
                          "ships must be the geometry observed")
    rnd["verdict"] = args.verdict
    rnd["status"] = "closed"
    if len(pack["rounds"]) >= MAX_ROUNDS:
        pack["status"] = "closed"
    save_json(pack, args.pack)
    print(f"verdict recorded: {args.verdict} (round {rnd['round']})")


# ---------------- selftest ----------------

def _state():
    return {
        "format": "shapekey-state/1", "mesh_id": "selftest-mesh",
        "keys": {
            "Fac_JawOpen": {"coords": [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0],
                                       [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]},
            "Fac_Blink": {"coords": [[0.0, 0.0, 0.0], [0.5, 0.0, 0.0],
                                     [0.0, 0.5, 0.0], [0.0, 0.0, 0.5]]},
        },
        "protected": {"bones": {"jaw": [0, 0, 0]},
                      "weights": {"v0": {"jaw": 1.0}},
                      "modifiers": [], "materials": ["skin"],
                      "transforms": {"loc": [0, 0, 0]}},
    }


class _Args:
    def __init__(self, **kw):
        self.__dict__.update(kw)


def selftest():
    import os
    import tempfile

    results = []

    def leg(name, fn, expect):
        try:
            fn()
            got = "NO REFUSAL"
            ok = expect == "OK"
        except Refusal as refusal:
            got = str(refusal)
            ok = got.startswith(expect)
        results.append((name, expect, ok, got))
        return got

    tmp = tempfile.mkdtemp(prefix="shapekey-review-selftest-")
    state_p = os.path.join(tmp, "state.json")
    input_p = os.path.join(tmp, "intent.txt")
    pack_p = os.path.join(tmp, "pack.json")
    with open(input_p, "w", encoding="utf-8") as fh:
        fh.write("intent image placeholder\n")
    save_json(_state(), state_p)

    leg("freeze a pack", lambda: cmd_freeze(_Args(
        state=state_p, target="Fac_JawOpen", author_session="author-1",
        allowlist="0,1", inputs=f"intent={input_p}",
        contract="estate-fac-anatomy@1.0.0", out=pack_p)), "OK")

    leg("begin under the author's own session refused",
        lambda: cmd_begin(_Args(pack=pack_p, state=state_p,
                                reviewer_session="author-1")),
        "SAME_CONTEXT")

    leg("round 1 begins under a fresh session",
        lambda: cmd_begin(_Args(pack=pack_p, state=state_p,
                                reviewer_session="reviewer-1")), "OK")

    def passed_too_early():
        for angle in ANGLES[:4]:
            cmd_observe(_Args(pack=pack_p, angle=angle))
        cmd_verdict(_Args(pack=pack_p, state=state_p, verdict="passed"))
    leg("passed refused with one angle unobserved", passed_too_early,
        "VERDICT_PRECONDITION")

    leg("fifth angle observed, passed lands",
        lambda: (cmd_observe(_Args(pack=pack_p, angle=ANGLES[4])),
                 cmd_verdict(_Args(pack=pack_p, state=state_p,
                                   verdict="passed"))), "OK")

    # Round 2: the guard legs.
    leg("round 2 begins",
        lambda: cmd_begin(_Args(pack=pack_p, state=state_p,
                                reviewer_session="reviewer-2")), "OK")

    def out_of_target():
        bad = _state()
        bad["keys"]["Fac_Blink"]["coords"][0] = [9.0, 9.0, 9.0]
        bad_p = os.path.join(tmp, "bad-target.json")
        save_json(bad, bad_p)
        cmd_apply(_Args(pack=pack_p, state=state_p, correction=bad_p,
                        out=os.path.join(tmp, "out.json")))
    leg("planted out-of-target change caught by the guard",
        out_of_target, "PROTECTED_STATE_CHANGED")

    def protected_change():
        bad = _state()
        bad["protected"]["bones"]["jaw"] = [5, 5, 5]
        bad_p = os.path.join(tmp, "bad-protected.json")
        save_json(bad, bad_p)
        cmd_apply(_Args(pack=pack_p, state=state_p, correction=bad_p,
                        out=os.path.join(tmp, "out.json")))
    leg("planted protected-section change caught by the guard",
        protected_change, "PROTECTED_STATE_CHANGED")

    def outside_allowlist():
        bad = _state()
        bad["keys"]["Fac_JawOpen"]["coords"][3] = [7.0, 7.0, 7.0]
        bad_p = os.path.join(tmp, "bad-vertex.json")
        save_json(bad, bad_p)
        cmd_apply(_Args(pack=pack_p, state=state_p, correction=bad_p,
                        out=os.path.join(tmp, "out.json")))
    leg("planted change outside the vertex allowlist refused",
        outside_allowlist, "VERTEX_NOT_ALLOWED")

    corrected_p = os.path.join(tmp, "corrected.json")

    def good_correction():
        good = _state()
        good["keys"]["Fac_JawOpen"]["coords"][1] = [1.0, -0.25, 0.0]
        good_p = os.path.join(tmp, "good.json")
        save_json(good, good_p)
        cmd_apply(_Args(pack=pack_p, state=state_p, correction=good_p,
                        out=corrected_p))
    leg("in-allowlist target-only correction applies",
        good_correction, "OK")

    # Round 3: read-only, then the cap.
    leg("round 3 begins (read-only)",
        lambda: cmd_begin(_Args(pack=pack_p, state=corrected_p,
                                reviewer_session="reviewer-3")), "OK")

    def final_round_write():
        good = load_json(corrected_p)
        good["keys"]["Fac_JawOpen"]["coords"][0] = [0.0, -0.1, 0.0]
        good_p = os.path.join(tmp, "good3.json")
        save_json(good, good_p)
        cmd_apply(_Args(pack=pack_p, state=corrected_p, correction=good_p,
                        out=os.path.join(tmp, "out3.json")))
    leg("write attempted in the final round refused", final_round_write,
        "FINAL_ROUND_READ_ONLY")

    leg("round 3 closes as not_assessed",
        lambda: cmd_verdict(_Args(pack=pack_p, state=corrected_p,
                                  verdict="not_assessed")), "OK")

    leg("a 4th round is refused",
        lambda: cmd_begin(_Args(pack=pack_p, state=corrected_p,
                                reviewer_session="reviewer-4")), "ROUND_CAP")

    # Passed refused when geometry moved after capture.
    pack2_p = os.path.join(tmp, "pack2.json")
    cmd_freeze(_Args(state=state_p, target="Fac_JawOpen",
                     author_session="author-9", allowlist="0,1",
                     inputs=f"intent={input_p}",
                     contract="estate-fac-anatomy@1.0.0", out=pack2_p))
    cmd_begin(_Args(pack=pack2_p, state=state_p,
                    reviewer_session="reviewer-9"))
    for angle in ANGLES:
        cmd_observe(_Args(pack=pack2_p, angle=angle))
    moved = _state()
    moved["keys"]["Fac_JawOpen"]["coords"][0] = [0.0, 0.0, 0.25]
    moved_p = os.path.join(tmp, "moved.json")
    save_json(moved, moved_p)
    leg("passed refused when geometry moved after capture",
        lambda: cmd_verdict(_Args(pack=pack2_p, state=moved_p,
                                  verdict="passed")),
        "VERDICT_PRECONDITION")
    leg("the same round can still close needs_review",
        lambda: cmd_verdict(_Args(pack=pack2_p, state=moved_p,
                                  verdict="needs_review")), "OK")

    # Frozen inputs are re-verified at begin.
    pack3_p = os.path.join(tmp, "pack3.json")
    cmd_freeze(_Args(state=state_p, target="Fac_JawOpen",
                     author_session="author-7", allowlist="0,1",
                     inputs=f"intent={input_p}",
                     contract="estate-fac-anatomy@1.0.0", out=pack3_p))
    with open(input_p, "a", encoding="utf-8") as fh:
        fh.write("tampered after freeze\n")
    leg("a tampered frozen input aborts the review",
        lambda: cmd_begin(_Args(pack=pack3_p, state=state_p,
                                reviewer_session="reviewer-7")),
        "INPUT_HASH_MISMATCH")

    failed = 0
    for name, expect, ok, got in results:
        print(f"[{'TRIPPED' if ok else 'MISSED'}] {name} — expected "
              f"{expect}; got: {got}")
        failed += 0 if ok else 1
    print(f"selftest: {len(results) - failed}/{len(results)} legs as "
          "expected")
    return 1 if failed else 0


def main(argv):
    if argv == ["--selftest"]:
        return selftest()
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="cmd", required=True)

    p = sub.add_parser("freeze")
    p.add_argument("--state", required=True)
    p.add_argument("--target", required=True)
    p.add_argument("--author-session", required=True)
    p.add_argument("--allowlist", default="")
    p.add_argument("--inputs", default="")
    p.add_argument("--contract", required=True)
    p.add_argument("--out", required=True)
    p.set_defaults(fn=cmd_freeze)

    p = sub.add_parser("begin")
    p.add_argument("--pack", required=True)
    p.add_argument("--state", required=True)
    p.add_argument("--reviewer-session", required=True)
    p.set_defaults(fn=cmd_begin)

    p = sub.add_parser("observe")
    p.add_argument("--pack", required=True)
    p.add_argument("--angle", required=True)
    p.set_defaults(fn=cmd_observe)

    p = sub.add_parser("apply")
    p.add_argument("--pack", required=True)
    p.add_argument("--state", required=True)
    p.add_argument("--correction", required=True)
    p.add_argument("--out", required=True)
    p.set_defaults(fn=cmd_apply)

    p = sub.add_parser("verdict")
    p.add_argument("--pack", required=True)
    p.add_argument("--state", required=True)
    p.add_argument("--verdict", required=True,
                   choices=["passed", "needs_review", "not_assessed"])
    p.set_defaults(fn=cmd_verdict)

    args = parser.parse_args(argv)
    try:
        args.fn(args)
    except Refusal as refusal:
        print(f"REFUSED {refusal}")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
