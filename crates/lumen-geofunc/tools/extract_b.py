#!/usr/bin/env python3
"""G-REG extractor B -- an independent second extraction of the geofunc
1.0.1 registry, written separately from extractor A so that agreement
between the two outputs is evidence, not construction.

Method differences from A: expressions are evaluated by compiling the
parsed expression (after a fail-closed whitelist walk over its node
types) instead of a hand-rolled recursive evaluator; signatures are
parsed by string surgery (top-level comma splitting) instead of the
ast def-parse; the loop-built tables are unrolled by a separate
statement dispatcher.  Like A, this script never imports geofunc and
never runs registry code: only data expressions pass the whitelist.

Usage: extract_b.py <site-packages-dir> <out.json>
"""

import ast
import json
import math
import re
import sys
from pathlib import Path


class Bad(Exception):
    pass


# ---------------------------------------------------------------------------
# whitelisted expression evaluation
# ---------------------------------------------------------------------------

_OK_NODES = (
    ast.Expression, ast.Constant, ast.Tuple, ast.List, ast.Dict, ast.Set,
    ast.Name, ast.Load, ast.BinOp, ast.Add, ast.Sub, ast.Mult, ast.Mod,
    ast.UnaryOp, ast.USub, ast.UAdd, ast.Not, ast.BoolOp, ast.And, ast.Or,
    ast.Compare, ast.Eq, ast.NotEq, ast.In, ast.NotIn, ast.Lt, ast.LtE,
    ast.Gt, ast.GtE, ast.IfExp, ast.Subscript, ast.Slice, ast.JoinedStr,
    ast.FormattedValue, ast.keyword,
)
_OK_CALLABLES = {"_dk", "_D", "frozenset", "tuple", "list", "set", "dict", "sorted"}
_OK_METHODS = {"get", "update"}


def check_whitelist(node):
    for n in ast.walk(node):
        if isinstance(n, ast.Call):
            f = n.func
            if isinstance(f, ast.Name):
                if f.id not in _OK_CALLABLES:
                    raise Bad(f"call to {f.id} refused")
            elif isinstance(f, ast.Attribute):
                if f.attr not in _OK_METHODS:
                    raise Bad(f"method call .{f.attr} refused")
            else:
                raise Bad("call shape refused")
            continue
        if isinstance(n, ast.Attribute):
            if n.attr in _OK_METHODS:
                continue  # a method call's func; the Call check above governs it
            if not (isinstance(n.value, ast.Name) and n.value.id == "math" and n.attr == "pi"):
                raise Bad("attribute access refused")
            continue
        if not isinstance(n, _OK_NODES):
            raise Bad(f"node {type(n).__name__} refused")


def _dk(sunset, note, current_in=None):
    d = {"sunset": sunset, "note": note}
    if current_in is not None:
        d["current_in"] = current_in
    return d


def _D(pf, form=None, **kmap):
    return {"pf": pf, "map": kmap, "form": form}


class Scope:
    """name bindings for evaluated expressions: data constants + stubs."""

    def __init__(self):
        self.names = {
            "_dk": _dk, "_D": _D, "math": math,
            "frozenset": frozenset, "tuple": tuple, "list": list,
            "set": set, "dict": dict, "sorted": sorted,
        }

    def value_of(self, node):
        check_whitelist(node)
        expr = ast.Expression(node) if not isinstance(node, ast.Expression) else node
        code = compile(expr, "<registry-data>", "eval")
        return eval(code, {"__builtins__": {}}, dict(self.names))

    def value_of_text(self, text):
        return self.value_of(ast.parse(text, mode="eval"))


# ---------------------------------------------------------------------------
# signature parsing by string surgery
# ---------------------------------------------------------------------------

def split_top(text):
    """split on commas that sit at bracket depth 0, outside quotes"""
    parts, depth, quote, start, i = [], 0, None, 0, 0
    while i < len(text):
        c = text[i]
        if quote:
            if c == "\\":
                i += 1
            elif c == quote:
                quote = None
        elif c in "'\"":
            quote = c
        elif c in "([{":
            depth += 1
        elif c in ")]}":
            depth -= 1
        elif c == "," and depth == 0:
            parts.append(text[start:i])
            start = i + 1
        i += 1
    parts.append(text[start:])
    return [p.strip() for p in parts if p.strip()]


def parse_params(sig, scope):
    params = []
    kind = "pos"
    for piece in split_top(sig):
        if piece == "*":
            kind = "kw"
            continue
        if piece.startswith("**"):
            params.append({"name": piece[2:].strip(), "kind": "varkw",
                           "has_default": False, "default": None})
            continue
        if piece.startswith("*"):
            params.append({"name": piece[1:].strip(), "kind": "varpos",
                           "has_default": False, "default": None})
            kind = "kw"
            continue
        if "=" in piece:
            name, _, dflt = piece.partition("=")
            params.append({"name": name.strip(), "kind": kind, "has_default": True,
                           "default": enc(scope.value_of_text(dflt.strip()))})
        else:
            params.append({"name": piece.strip(), "kind": kind,
                           "has_default": False, "default": None})
    return params


def enc(v):
    if isinstance(v, tuple):
        return {"$tuple": [enc(x) for x in v]}
    if isinstance(v, (set, frozenset)):
        return {"$set": sorted((enc(x) for x in v), key=repr)}
    if isinstance(v, dict):
        if all(isinstance(k, str) for k in v):
            return {k: enc(x) for k, x in v.items()}
        return {"$dict": [[enc(k), enc(x)] for k, x in v.items()]}
    if isinstance(v, list):
        return [enc(x) for x in v]
    return v


# ---------------------------------------------------------------------------
# record shaping (written from registry.Word's documented field set)
# ---------------------------------------------------------------------------

def word_record(args, kw, scope):
    name, section, status, stage, signature = args[0], args[1], args[2], args[3], args[4]
    versions = {}
    for key in ("v0", "v1"):
        if kw.get(key) is not None:
            v = kw[key]
            versions[key] = v if isinstance(v, dict) else {"semantics": v}
    for v in (kw.get("node_inputs") or {}):
        versions.setdefault(v, {})
    return {
        "name": name,
        "section": section,
        "status": status,
        "stage": stage,
        "kind": kw.get("kind", "word"),
        "layer": kw.get("layer", "L0"),
        "signature": signature,
        "params": parse_params(signature, scope) if signature is not None else [],
        "dims": dict(kw.get("dims") or {}),
        "angle_params": list(kw.get("angles") or ()),
        "returns": kw.get("returns", "Mesh"),
        "version_keys": sorted(versions),
        "sources": list(kw.get("sources") or ()),
        "verify_route": kw.get("verify", "VB"),
        "replaces": list(kw.get("replaces") or ()),
        "deprecated_kw": kw.get("deprecated_kw") or {},
        "pf_alias": kw.get("pf_alias", "none"),
        "modes": kw.get("modes") or {},
        "exception": kw.get("exception"),
        "features": {k: list(v) for k, v in (kw.get("features") or {}).items()},
        "delegate": kw.get("delegate"),
        "milestone": kw.get("milestone"),
        "doc": kw.get("doc", ""),
        "hold": kw.get("hold"),
        "formal_from": kw.get("formal_from"),
    }


def selector_record(args, kw, scope):
    return {
        "name": args[0],
        "signature": args[1],
        "params": parse_params(args[1], scope) if args[1] else [],
        "form": args[2],
        "lowering": args[3],
        "stage": "gf2",
        "status": "N",
        "since": kw.get("since", "0.1"),
        "decision": kw.get("decision"),
        "layer": kw.get("layer", "L0"),
        "layer_rule": kw.get("layer_rule"),
    }


# ---------------------------------------------------------------------------
# statement handling
# ---------------------------------------------------------------------------

def is_w_call(node):
    return isinstance(node, ast.Call) and isinstance(node.func, ast.Name) and node.func.id == "W"


class Extractor:
    def __init__(self):
        self.scope = Scope()
        self.words = []
        self.selectors = []

    def record(self, call):
        args = [self.scope.value_of(a) for a in call.args]
        kw = {}
        for k in call.keywords:
            if k.arg is None:
                raise Bad("** unpacking in a W call")
            kw[k.arg] = self.scope.value_of(k.value)
        self.words.append(word_record(args, kw, self.scope))

    def bind(self, target, value):
        if isinstance(target, ast.Name):
            self.scope.names[target.id] = value
        elif isinstance(target, ast.Tuple):
            for t, v in zip(target.elts, value):
                self.bind(t, v)
        elif isinstance(target, ast.Subscript):
            holder = self.scope.value_of(target.value)
            holder[self.scope.value_of(target.slice)] = value
        else:
            raise Bad(f"bind target {type(target).__name__}")

    def run_stmt(self, stmt):
        if isinstance(stmt, ast.Assign):
            w_calls = [n for n in ast.walk(stmt.value) if is_w_call(n)]
            if w_calls:
                for c in w_calls:
                    self.record(c)
                return
            try:
                value = self.scope.value_of(stmt.value)
            except Exception:
                return
            for t in stmt.targets:
                try:
                    self.bind(t, value)
                except Bad:
                    pass
            return
        if isinstance(stmt, ast.Expr):
            if is_w_call(stmt.value):
                self.record(stmt.value)
            else:
                try:
                    self.scope.value_of(stmt.value)  # e.g. a dict .update(...)
                except Exception:
                    pass
            return
        if isinstance(stmt, ast.If):
            branch = stmt.body if self.scope.value_of(stmt.test) else stmt.orelse
            for s in branch:
                self.run_stmt(s)
            return
        if isinstance(stmt, ast.For):
            if not any(is_w_call(n) for n in ast.walk(stmt)):
                return
            for row in self.scope.value_of(stmt.iter):
                self.bind(stmt.target, row)
                for s in stmt.body:
                    self.run_stmt(s)
            return
        # defs, classes, imports, deletes: not registry data


def main():
    site_packages = Path(sys.argv[1])
    out_path = Path(sys.argv[2])
    reg_path = site_packages / "geofunc" / "_runtime" / "geofunc_rt" / "registry.py"
    lit_path = reg_path.parent / "registry_data" / "words_v1.literal"
    tree = ast.parse(reg_path.read_text(encoding="utf-8"), filename=str(reg_path))

    ex = Extractor()
    for stmt in tree.body:
        if isinstance(stmt, ast.Assign) and len(stmt.targets) == 1 \
                and isinstance(stmt.targets[0], ast.Name) and stmt.targets[0].id == "SELECTORS":
            for node in ast.walk(stmt.value):
                if isinstance(node, ast.Call) and isinstance(node.func, ast.Name) \
                        and node.func.id == "Selector":
                    args = [ex.scope.value_of(a) for a in node.args]
                    kw = {k.arg: ex.scope.value_of(k.value) for k in node.keywords}
                    ex.selectors.append(selector_record(args, kw, ex.scope))
            continue
        ex.run_stmt(stmt)

    words = ex.words
    names = [w["name"] for w in words]
    if len(set(names)) != len(names):
        raise Bad("duplicate word names")

    modules = ast.literal_eval(lit_path.read_text(encoding="utf-8"))
    by_name = {w["name"]: w for w in words}
    tex_kinds = {}
    for _mod, d in modules.items():
        if not isinstance(d, dict):
            continue
        table = d.get("words") or {}
        for name in table:
            if name in by_name:
                by_name[name]["version_keys"] = sorted(set(by_name[name]["version_keys"]) | {"v1"})
        if "tex" in table and d.get("tex_kinds"):
            tex_kinds = {k: {"signature": v.get("signature", ""), "type": v.get("type", k)}
                         for k, v in d["tex_kinds"].items()}

    gf4 = ex.scope.names["GF4"]
    profile = ex.scope.names["PROFILES"]["gf-1"]
    segments_min = ex.scope.names["SEGMENTS_MIN"]
    not_admitted = gf4["not_admitted"]
    forbidden = {k: list(v) for k, v in gf4["forbidden_kw"].items()}

    for w in words:
        if w["name"] in profile:
            w["profile_version"] = profile[w["name"]]
        elif not w["version_keys"] or profile["default"] in w["version_keys"]:
            w["profile_version"] = profile["default"]
        else:
            w["profile_version"] = w["version_keys"][0]
        stage_ok = isinstance(w["stage"], str) and re.fullmatch(r"gf[1-4]", w["stage"]) is not None
        w["admitted"] = bool(
            stage_ok and w["status"] != "D" and not w["hold"]
            and w["kind"] in ("word", "transitional", "l1", "escape", "namespace")
            and w["name"] not in not_admitted)
        w["not_admitted_reason"] = not_admitted.get(w["name"])
        w["forbidden_kw"] = forbidden.get(w["name"], [])
        # Per-word segment minimums are the table's word keys only
        # (fillet / chamfer). The table's "curve" entry is a spec-level
        # statement the runtime does not enforce per word: edge_ops.py's
        # own enforcement table carries fillet/chamfer only (its comment
        # calls the generic "< 3" an open question), and the conformance
        # golden for neg.circle_segments2 (gf.circle segments=2) is ok.
        w["segment_min"] = segments_min.get(w["name"])

    doc = {
        "profile": {
            "language": ex.scope.names["GF4_SPELL"],
            "profile": ex.scope.names["DEFAULT_PROFILE"],
            "registry_format": 1,
            "program_names": list(ex.scope.names["PROGRAM_NAMES"]),
            "segments_min": dict(segments_min),
            "profile_versions": dict(profile),
        },
        "words": [enc(w) for w in words],
        "selectors": [enc(s) for s in ex.selectors],
        "tex_kinds": {k: enc(v) for k, v in sorted(tex_kinds.items())},
        "not_admitted": dict(not_admitted),
        "forbidden_kw": forbidden,
        "forbidden_kw_why": dict(gf4["forbidden_kw_why"]),
    }
    out_path.write_text(json.dumps(doc, sort_keys=True, indent=1, ensure_ascii=False) + "\n",
                        encoding="utf-8")
    print(f"extractor B: {len(words)} records, {sum(1 for w in words if w['admitted'])} admitted, "
          f"{len(tex_kinds)} tex kinds, {len(ex.selectors)} selectors")


if __name__ == "__main__":
    main()
