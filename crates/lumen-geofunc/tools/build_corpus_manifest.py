#!/usr/bin/env python3
"""Build corpus_manifest.json (DESIGN section 13) from the publisher's
artefacts of record:

  * the conformance suite's cases.py (parsed with ast, never imported;
    the case texts are composed by the file's own G()/P() string helpers
    and module constants, evaluated by the bounded evaluator below),
  * the suite's golden records (golden/blender-5.0.1.json),
  * the Space examples (index.json licences; pred.py / pred.glb hashed).

Usage: build_corpus_manifest.py <github-clone> <space-clone> <out.json>
"""

import ast
import hashlib
import json
import sys
from pathlib import Path


class Fail(Exception):
    pass


class Eval:
    """Bounded data-expression evaluation for cases.py: literals,
    containers, string composition (concat, f-strings, .format), the
    file's own G()/P() text helpers, and dict() construction."""

    def __init__(self):
        self.env = {}

    def ev(self, node):
        if isinstance(node, ast.Constant):
            return node.value
        if isinstance(node, ast.Name):
            if node.id in self.env:
                return self.env[node.id]
            raise Fail(f"unbound {node.id}")
        if isinstance(node, ast.Tuple):
            return tuple(self.ev(e) for e in node.elts)
        if isinstance(node, ast.List):
            return [self.ev(e) for e in node.elts]
        if isinstance(node, ast.Dict):
            return {self.ev(k): self.ev(v) for k, v in zip(node.keys, node.values)}
        if isinstance(node, ast.BinOp) and isinstance(node.op, ast.Add):
            return self.ev(node.left) + self.ev(node.right)
        if isinstance(node, ast.UnaryOp) and isinstance(node.op, ast.USub):
            return -self.ev(node.operand)
        if isinstance(node, ast.Compare):
            left = self.ev(node.left)
            for op, comp in zip(node.ops, node.comparators):
                right = self.ev(comp)
                if isinstance(op, ast.In):
                    ok = left in right
                elif isinstance(op, ast.Eq):
                    ok = left == right
                elif isinstance(op, ast.NotEq):
                    ok = left != right
                else:
                    raise Fail("compare op")
                if not ok:
                    return False
                left = right
            return True
        if isinstance(node, ast.IfExp):
            return self.ev(node.body) if self.ev(node.test) else self.ev(node.orelse)
        if isinstance(node, ast.JoinedStr):
            out = []
            for v in node.values:
                if isinstance(v, ast.Constant):
                    out.append(str(v.value))
                elif isinstance(v, ast.FormattedValue):
                    out.append(str(self.ev(v.value)))
                else:
                    raise Fail("f-string part")
            return "".join(out)
        if isinstance(node, ast.Call):
            return self.call(node)
        raise Fail(f"node {type(node).__name__}")

    def call(self, node):
        f = node.func
        if isinstance(f, ast.Name):
            if f.id == "G":
                expr = self.ev(node.args[0])
                return f"def geometry():\n    return {expr}\n"
            if f.id == "P":
                lines = [self.ev(a) for a in node.args]
                kw = {k.arg: self.ev(k.value) for k in node.keywords}
                head = kw.get("head", "")
                return head + "def geometry():\n" + "".join(f"    {ln}\n" for ln in lines)
            if f.id == "dict":
                return {k.arg: self.ev(k.value) for k in node.keywords}
            if f.id == "list":
                return list(self.ev(node.args[0]))
            raise Fail(f"call {f.id}")
        if isinstance(f, ast.Attribute) and f.attr == "format":
            template = self.ev(f.value)
            kw = {k.arg: self.ev(k.value) for k in node.keywords}
            args = [self.ev(a) for a in node.args]
            return template.format(*args, **kw)
        if isinstance(f, ast.Attribute) and f.attr == "replace":
            return self.ev(f.value).replace(self.ev(node.args[0]), self.ev(node.args[1]))
        if isinstance(f, ast.Attribute) and f.attr == "join":
            return self.ev(f.value).join(self.ev(node.args[0]))
        raise Fail("call shape")


def sha256_text(text):
    return hashlib.sha256(text.encode("utf-8")).hexdigest()


def sha256_file(path):
    h = hashlib.sha256()
    h.update(Path(path).read_bytes())
    return h.hexdigest()


def main():
    gh = Path(sys.argv[1])
    space = Path(sys.argv[2])
    out_path = Path(sys.argv[3])
    conf = gh / "geofunc" / "tests" / "conformance"
    tree = ast.parse((conf / "cases.py").read_text(encoding="utf-8"))

    ev = Eval()
    raw_cases = []

    def take_case(call):
        cid = ev.ev(call.args[0])
        fam = ev.ev(call.args[1])
        text = ev.ev(call.args[3])
        kw = {}
        for k in call.keywords:
            try:
                kw[k.arg] = ev.ev(k.value)
            except Fail:
                kw[k.arg] = None
        raw_cases.append({
            "id": cid,
            "family": fam,
            "text": text,
            "tier": kw.get("tier") or "core",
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
    golden_cases = golden["cases"]
    programmes = []
    for c in raw_cases:
        g = golden_cases.get(c["id"])
        if g is None:
            raise Fail(f"case {c['id']} has no golden record")
        programmes.append({
            "id": c["id"],
            "family": c["family"],
            "sha256": sha256_text(c["text"]),
            "golden_ok": bool(g.get("ok")),
            "golden_error": (g.get("kind") or None) if not g.get("ok") else None,
            "tier": c["tier"],
            "namespace": c["namespace"],
            "extra": c["extra"],
        })
    if len(programmes) != len(golden_cases):
        raise Fail(f"extracted {len(programmes)} cases, golden carries {len(golden_cases)}")

    index = json.loads((space / "examples" / "index.json").read_text(encoding="utf-8"))
    items = index if isinstance(index, list) else index.get("examples", index)
    examples = []
    for item in items:
        slug = item["slug"] if isinstance(item, dict) else item
        licence = item.get("license", "") if isinstance(item, dict) else ""
        d = space / "examples" / slug
        examples.append({
            "slug": slug,
            "licence": licence,
            "pred_py_sha256": sha256_file(d / "pred.py"),
            "pred_glb_sha256": sha256_file(d / "pred.glb"),
        })

    manifest = {
        "registry_sha256": "87cf26981cb19d7ae35c75ca52d760054c337f4803428445ce1f699c92724483",
        "source": "geofunc 1.0.1 conformance suite (cases.py + golden/blender-5.0.1.json) and "
                  "the Code-Any-Shape Space examples (index.json), extracted parse-only",
        "programmes": programmes,
        "examples": examples,
    }
    out_path.write_text(json.dumps(manifest, sort_keys=True, indent=1) + "\n", encoding="utf-8")
    ok = sum(1 for p in programmes if p["golden_ok"])
    print(f"corpus manifest: {len(programmes)} programmes ({ok} ok / {len(programmes) - ok} not-ok), "
          f"{len(examples)} examples")


if __name__ == "__main__":
    main()
