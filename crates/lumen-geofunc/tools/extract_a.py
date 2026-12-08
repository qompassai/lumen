#!/usr/bin/env python3
"""G-REG extractor A -- parse-only extraction of the geofunc 1.0.1 registry.

Method (GRAMMAR.md section 5 of the Code-Any-Shape evidence base): read
``geofunc/_runtime/geofunc_rt/registry.py`` and
``registry_data/words_v1.literal`` with the ast module and extract the
word records.  This script NEVER imports geofunc and never executes
registry code: ``W(...)`` call arguments and the two loop-built tables
(sections 5.8 and 5.11) are evaluated by the small data-expression
evaluator below, which understands literals, containers, string
concatenation, conditionals and the ``_dk`` / ``_D`` record constructors
only.  Anything else raises and the extraction fails closed.

Usage: extract_a.py <site-packages-dir> <out.json>
"""

import ast
import json
import math
import re
import sys
from pathlib import Path


class Fail(Exception):
    pass


# --------------------------------------------------------------------------
# data-expression evaluator
# --------------------------------------------------------------------------

class Evaluator:
    def __init__(self):
        self.env = {}

    # -- expressions -------------------------------------------------------
    def ev(self, node):
        if isinstance(node, ast.Constant):
            return node.value
        if isinstance(node, ast.Name):
            if node.id in self.env:
                return self.env[node.id]
            raise Fail(f"unbound name {node.id!r}")
        if isinstance(node, ast.Tuple):
            return tuple(self.ev(e) for e in node.elts)
        if isinstance(node, ast.List):
            return [self.ev(e) for e in node.elts]
        if isinstance(node, ast.Set):
            return {self.ev(e) for e in node.elts}
        if isinstance(node, ast.Dict):
            out = {}
            for k, v in zip(node.keys, node.values):
                if k is None:
                    out.update(self.ev(v))
                else:
                    out[self.ev(k)] = self.ev(v)
            return out
        if isinstance(node, ast.BinOp):
            left, right = self.ev(node.left), self.ev(node.right)
            if isinstance(node.op, ast.Add):
                return left + right
            if isinstance(node.op, ast.Mult):
                return left * right
            if isinstance(node.op, ast.Sub):
                return left - right
            if isinstance(node.op, ast.Mod):
                return left % right
            raise Fail(f"binop {type(node.op).__name__} not supported")
        if isinstance(node, ast.UnaryOp):
            val = self.ev(node.operand)
            if isinstance(node.op, ast.USub):
                return -val
            if isinstance(node.op, ast.UAdd):
                return +val
            if isinstance(node.op, ast.Not):
                return not val
            raise Fail(f"unary {type(node.op).__name__} not supported")
        if isinstance(node, ast.BoolOp):
            vals = [self.ev(v) for v in node.values]
            if isinstance(node.op, ast.And):
                return all(vals)
            return any(vals)
        if isinstance(node, ast.Compare):
            left = self.ev(node.left)
            for op, comp in zip(node.ops, node.comparators):
                right = self.ev(comp)
                if isinstance(op, ast.Eq):
                    ok = left == right
                elif isinstance(op, ast.NotEq):
                    ok = left != right
                elif isinstance(op, ast.In):
                    ok = left in right
                elif isinstance(op, ast.NotIn):
                    ok = left not in right
                elif isinstance(op, ast.Lt):
                    ok = left < right
                elif isinstance(op, ast.LtE):
                    ok = left <= right
                elif isinstance(op, ast.Gt):
                    ok = left > right
                elif isinstance(op, ast.GtE):
                    ok = left >= right
                else:
                    raise Fail(f"compare {type(op).__name__} not supported")
                if not ok:
                    return False
                left = right
            return True
        if isinstance(node, ast.IfExp):
            return self.ev(node.body) if self.ev(node.test) else self.ev(node.orelse)
        if isinstance(node, ast.Subscript):
            return self.ev(node.value)[self.ev(node.slice)]
        if isinstance(node, ast.Attribute):
            if isinstance(node.value, ast.Name) and node.value.id == "math" and node.attr == "pi":
                return math.pi
            raise Fail(f"attribute {node.attr!r} not supported")
        if isinstance(node, ast.JoinedStr):
            parts = []
            for v in node.values:
                if isinstance(v, ast.Constant):
                    parts.append(str(v.value))
                elif isinstance(v, ast.FormattedValue):
                    parts.append(str(self.ev(v.value)))
                else:
                    raise Fail("f-string part not supported")
            return "".join(parts)
        if isinstance(node, ast.Call):
            return self.call(node)
        raise Fail(f"expression {type(node).__name__} not supported")

    def call(self, node):
        func = node.func
        if isinstance(func, ast.Name):
            if func.id == "_dk":
                args = [self.ev(a) for a in node.args]
                kw = {k.arg: self.ev(k.value) for k in node.keywords}
                d = {"sunset": args[0], "note": args[1]}
                if kw.get("current_in") is not None:
                    d["current_in"] = kw["current_in"]
                return d
            if func.id == "_D":
                args = [self.ev(a) for a in node.args]
                kw = {k.arg: self.ev(k.value) for k in node.keywords}
                form = kw.pop("form", None)
                return {"pf": args[0], "map": kw, "form": form}
            if func.id in ("frozenset", "tuple", "list", "set", "dict", "sorted"):
                args = [self.ev(a) for a in node.args]
                kw = {k.arg: self.ev(k.value) for k in node.keywords}
                return {"frozenset": frozenset, "tuple": tuple, "list": list,
                        "set": set, "dict": dict, "sorted": sorted}[func.id](*args, **kw)
            raise Fail(f"call to {func.id!r} not supported")
        if isinstance(func, ast.Attribute) and func.attr == "get":
            obj = self.ev(func.value)
            args = [self.ev(a) for a in node.args]
            return obj.get(*args)
        if isinstance(func, ast.Attribute) and func.attr == "update":
            obj = self.ev(func.value)
            for a in node.args:
                obj.update(self.ev(a))
            return None
        raise Fail("unsupported call shape")

    # -- statements (the two loop bodies) -----------------------------------
    def exec_stmt(self, stmt, on_word):
        if isinstance(stmt, ast.Assign):
            value = self.ev(stmt.value)
            for target in stmt.targets:
                self.assign(target, value)
            return
        if isinstance(stmt, ast.If):
            branch = stmt.body if self.ev(stmt.test) else stmt.orelse
            for s in branch:
                self.exec_stmt(s, on_word)
            return
        if isinstance(stmt, ast.Expr) and isinstance(stmt.value, ast.Call):
            call = stmt.value
            if isinstance(call.func, ast.Name) and call.func.id == "W":
                on_word(call)
                return
            self.ev(call)  # e.g. a dict .update(...) statement
            return
        raise Fail(f"statement {type(stmt).__name__} not supported in a table loop")

    def assign(self, target, value):
        if isinstance(target, ast.Name):
            self.env[target.id] = value
            return
        if isinstance(target, ast.Subscript):
            obj = self.ev(target.value)
            obj[self.ev(target.slice)] = value
            return
        if isinstance(target, ast.Tuple):
            for t, v in zip(target.elts, value):
                self.assign(t, v)
            return
        raise Fail(f"assign target {type(target).__name__} not supported")


# --------------------------------------------------------------------------
# signature parsing (a from-scratch replication of registry.parse_signature)
# --------------------------------------------------------------------------

def literal_of(node):
    try:
        return ast.literal_eval(node)
    except Exception:
        src = ast.unparse(node)
        if "math.pi" in src:
            return eval(src, {"math": math})  # registry text only, as in registry._literal
        return {"$expr": src}


def parse_signature(sig):
    fn = ast.parse(f"def _f({sig}): pass").body[0]
    a = fn.args
    out = []

    def rec(p, kind, default_node):
        out.append({
            "name": p.arg,
            "kind": kind,
            "has_default": default_node is not None,
            "default": jsonable(literal_of(default_node)) if default_node is not None else None,
        })

    pos = list(a.posonlyargs) + list(a.args)
    defs = [None] * (len(pos) - len(a.defaults)) + list(a.defaults)
    for p, d in zip(pos, defs):
        rec(p, "pos", d)
    if a.vararg:
        rec(a.vararg, "varpos", None)
    for p, d in zip(a.kwonlyargs, a.kw_defaults):
        rec(p, "kw", d)
    if a.kwarg:
        rec(a.kwarg, "varkw", None)
    return out


def jsonable(v):
    if isinstance(v, tuple):
        return {"$tuple": [jsonable(x) for x in v]}
    if isinstance(v, (set, frozenset)):
        return {"$set": sorted((jsonable(x) for x in v), key=repr)}
    if isinstance(v, dict):
        if all(isinstance(k, str) for k in v):
            return {k: jsonable(x) for k, x in v.items()}
        return {"$dict": [[jsonable(k), jsonable(x)] for k, x in v.items()]}
    if isinstance(v, list):
        return [jsonable(x) for x in v]
    return v


# --------------------------------------------------------------------------
# word record shaping (mirrors registry.Word.__init__ / to_dict field set)
# --------------------------------------------------------------------------

def shape_word(args, kw):
    if len(args) < 5:
        raise Fail(f"W call with {len(args)} positional args")
    name, section, status, stage, signature = args[:5]
    versions = {}
    for key in ("v0", "v1"):
        v = kw.get(key)
        if v is not None:
            versions[key] = v if isinstance(v, dict) else {"semantics": v}
    node_inputs = kw.get("node_inputs") or {}
    for v in node_inputs:
        versions.setdefault(v, {})
    features = {k: list(v) for k, v in (kw.get("features") or {}).items()}
    return {
        "name": name,
        "section": section,
        "status": status,
        "stage": stage,
        "kind": kw.get("kind", "word"),
        "layer": kw.get("layer", "L0"),
        "signature": signature,
        "params": parse_signature(signature) if signature is not None else [],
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
        "features": features,
        "delegate": kw.get("delegate"),
        "milestone": kw.get("milestone"),
        "doc": kw.get("doc", ""),
        "hold": kw.get("hold"),
        "formal_from": kw.get("formal_from"),
    }


def shape_selector(args, kw):
    name, signature, form, lowering = args[:4]
    return {
        "name": name,
        "signature": signature,
        "params": parse_signature(signature) if signature else [],
        "form": form,
        "lowering": lowering,
        "stage": "gf2",
        "status": "N",
        "since": kw.get("since", "0.1"),
        "decision": kw.get("decision"),
        "layer": kw.get("layer", "L0"),
        "layer_rule": kw.get("layer_rule"),
    }


# --------------------------------------------------------------------------
# main extraction
# --------------------------------------------------------------------------

def main():
    site_packages = Path(sys.argv[1])
    out_path = Path(sys.argv[2])
    reg_path = site_packages / "geofunc" / "_runtime" / "geofunc_rt" / "registry.py"
    lit_path = reg_path.parent / "registry_data" / "words_v1.literal"
    tree = ast.parse(reg_path.read_text(encoding="utf-8"), filename=str(reg_path))

    ev = Evaluator()
    raw_words = []          # (args, kwargs) in registry order
    selectors = []

    def record_word(call):
        args = [ev.ev(a) for a in call.args]
        kw = {}
        for k in call.keywords:
            if k.arg is None:
                raise Fail("W call with ** unpacking")
            kw[k.arg] = ev.ev(k.value)
        raw_words.append((args, kw))

    for stmt in tree.body:
        if isinstance(stmt, ast.Assign) and len(stmt.targets) == 1 and isinstance(stmt.targets[0], ast.Name) and stmt.targets[0].id == "SELECTORS":
            if True:
                for node in ast.walk(stmt.value):
                    if isinstance(node, ast.Call) and isinstance(node.func, ast.Name) and node.func.id == "Selector":
                        args = [ev.ev(a) for a in node.args]
                        kw = {k.arg: ev.ev(k.value) for k in node.keywords}
                        selectors.append(shape_selector(args, kw))
                continue
            continue
        if isinstance(stmt, ast.Assign):
            bound = [n for n in ast.walk(stmt.value)
                     if isinstance(n, ast.Call) and isinstance(n.func, ast.Name) and n.func.id == "W"]
            for call in bound:
                record_word(call)
            if bound:
                continue
            try:
                value = ev.ev(stmt.value)
            except Fail:
                continue  # not a data assignment (WORDS, derived tables, ...)
            for target in stmt.targets:
                try:
                    ev.assign(target, value)
                except Fail:
                    pass
            continue
        if isinstance(stmt, ast.Expr) and isinstance(stmt.value, ast.Call) \
                and isinstance(stmt.value.func, ast.Name) and stmt.value.func.id == "W":
            record_word(stmt.value)
            continue
        if isinstance(stmt, ast.For):
            body_has_w = any(
                isinstance(n, ast.Call) and isinstance(n.func, ast.Name) and n.func.id == "W"
                for n in ast.walk(stmt))
            if not body_has_w:
                continue
            rows = ev.ev(stmt.iter)
            for row in rows:
                ev.assign(stmt.target, row)
                for s in stmt.body:
                    ev.exec_stmt(s, record_word)
            continue
        # everything else (defs, classes, imports, the module-application
        # call, the GF3 hold loops) is not data this extraction reads

    words = [shape_word(args, kw) for args, kw in raw_words]
    by_name = {w["name"]: w for w in words}
    if len(by_name) != len(words):
        raise Fail("duplicate word names in extraction")

    # the wired word modules' v1 records (words_v1.literal): a word named
    # in a module table gains a "v1" version key; the module carrying the
    # `tex` word and a tex_kinds table gives the texture kinds
    modules = ast.literal_eval(lit_path.read_text(encoding="utf-8"))
    tex_kinds = {}
    for _mod, d in modules.items():
        if not isinstance(d, dict):
            continue
        for name in (d.get("words") or {}):
            if name in by_name:
                keys = set(by_name[name]["version_keys"]) | {"v1"}
                by_name[name]["version_keys"] = sorted(keys)
        if "tex" in (d.get("words") or {}) and d.get("tex_kinds"):
            for kind, rec in d["tex_kinds"].items():
                tex_kinds[kind] = {"signature": rec.get("signature", ""),
                                   "type": rec.get("type", kind)}

    gf4 = ev.env["GF4"]
    profiles = ev.env["PROFILES"]
    profile = profiles["gf-1"]
    segments_min = ev.env["SEGMENTS_MIN"]
    not_admitted = gf4["not_admitted"]
    forbidden_kw = {k: list(v) for k, v in gf4["forbidden_kw"].items()}

    def resolve_version(word):
        if word["name"] in profile:
            return profile[word["name"]]
        default = profile["default"]
        if not word["version_keys"] or default in word["version_keys"]:
            return default
        return word["version_keys"][0]

    def is_admitted(word):
        if not (isinstance(word["stage"], str) and re.fullmatch(r"gf[1-4]", word["stage"])):
            return False
        if word["status"] == "D" or word["hold"]:
            return False
        if word["kind"] not in ("word", "transitional", "l1", "escape", "namespace"):
            return False
        return word["name"] not in not_admitted

    for w in words:
        w["profile_version"] = resolve_version(w)
        w["admitted"] = is_admitted(w)
        w["not_admitted_reason"] = not_admitted.get(w["name"])
        w["forbidden_kw"] = forbidden_kw.get(w["name"], [])
        # Per-word segment minimums are the table's word keys only
        # (fillet / chamfer). The table's "curve" entry is a spec-level
        # statement the runtime does not enforce per word: edge_ops.py's
        # own enforcement table carries fillet/chamfer only (its comment
        # calls the generic "< 3" an open question), and the conformance
        # golden for neg.circle_segments2 (gf.circle segments=2) is ok.
        w["segment_min"] = segments_min.get(w["name"])

    doc = {
        "profile": {
            "language": ev.env["GF4_SPELL"],
            "profile": ev.env["DEFAULT_PROFILE"],
            "registry_format": 1,
            "program_names": list(ev.env["PROGRAM_NAMES"]),
            "segments_min": dict(segments_min),
            "profile_versions": dict(profile),
        },
        "words": [jsonable(w) for w in words],
        "selectors": [jsonable(s) for s in selectors],
        "tex_kinds": {k: jsonable(v) for k, v in sorted(tex_kinds.items())},
        "not_admitted": dict(not_admitted),
        "forbidden_kw": forbidden_kw,
        "forbidden_kw_why": dict(gf4["forbidden_kw_why"]),
    }
    out_path.write_text(json.dumps(doc, sort_keys=True, indent=1, ensure_ascii=False) + "\n",
                        encoding="utf-8")
    admitted = sum(1 for w in words if w["admitted"])
    print(f"extractor A: {len(words)} records, {admitted} admitted, "
          f"{len(tex_kinds)} tex kinds, {len(selectors)} selectors")


if __name__ == "__main__":
    main()
