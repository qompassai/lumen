#!/usr/bin/env python3
"""Validate an anatomy-contract/1 document (FacialForge C3, estate form).

The contract is the executable prompt artefact for expression
authoring: source-cited mechanism claims, access-scope honesty, an
explicit no-automatic-certification flag, and the four-intensity
sweep. This validator refuses, by name, the failure modes the
contract exists to prevent:

  UNCITED_CLAIM <id>              a claim citing no declared source
  ACCESS_UNDECLARED <id>          a source with no access entry
  ACCESS_EVIDENCE_MISSING <id>    access level full/partial asserted
                                  without reader/date/scope evidence
  ACCESS_CLAIM_CONTRADICTION <id> the access note declares non-access
                                  while the level claims access
  UNACCESSED_SOURCE <id>          a certifying claim resting solely
                                  on sources nobody has accessed
  CERTIFICATION_FLAG              automatic_anatomy_certification
                                  missing or not exactly false
  SWEEP_INCOMPLETE                the sweep lacks one of the four
                                  intensities, an angle, or a checklist
  SCHEMA <detail>                 the document is not shaped like
                                  anatomy-contract/1

Usage:
  validate_anatomy_contract.py CONTRACT.json
  validate_anatomy_contract.py --selftest

Exit 0 = valid (advisory warnings may still print); 1 = refused.
Stdlib only.
"""

import copy
import json
import sys

REQUIRED_INTENSITIES = [0.25, 0.5, 0.75, 1.0]
REQUIRED_ANGLES = ["front", "three-quarter", "side"]
REQUIRED_STATES = ["pass", "needs_review", "not_assessed"]
ACCESS_LEVELS = ("full", "partial", "not_accessed")
WEIGHTS = ("certifying", "advisory")
NON_ACCESS_MARKERS = ("not accessed", "not read", "never accessed",
                      "never read", "no access")


def validate(doc):
    """Return (refusals, warnings). Refusals are named strings."""
    refusals = []
    warnings = []

    if not isinstance(doc, dict):
        return ["SCHEMA document is not a JSON object"], warnings
    if doc.get("format") != "anatomy-contract/1":
        refusals.append("SCHEMA format is not anatomy-contract/1")

    # The certification flag: absent is as much a refusal as true.
    if doc.get("automatic_anatomy_certification") is not False:
        refusals.append("CERTIFICATION_FLAG")

    sources = doc.get("sources")
    if not isinstance(sources, list) or not sources:
        refusals.append("SCHEMA sources missing or empty")
        sources = []
    source_by_id = {}
    for src in sources:
        sid = src.get("id") if isinstance(src, dict) else None
        if not sid:
            refusals.append("SCHEMA source without an id")
            continue
        source_by_id[sid] = src
        access = src.get("access")
        if not isinstance(access, dict) or "level" not in access \
                or not str(access.get("note", "")).strip():
            refusals.append(f"ACCESS_UNDECLARED {sid}")
            continue
        level = access["level"]
        if level not in ACCESS_LEVELS:
            refusals.append(f"SCHEMA source {sid} access level {level!r}")
            continue
        note = str(access["note"]).lower()
        if level != "not_accessed" and \
                any(m in note for m in NON_ACCESS_MARKERS):
            refusals.append(f"ACCESS_CLAIM_CONTRADICTION {sid}")
        if level in ("full", "partial"):
            ev = access.get("evidence")
            if not isinstance(ev, dict) or not all(
                    str(ev.get(k, "")).strip()
                    for k in ("reader", "date", "scope")):
                refusals.append(f"ACCESS_EVIDENCE_MISSING {sid}")

    claims = doc.get("claims")
    if not isinstance(claims, list) or not claims:
        refusals.append("SCHEMA claims missing or empty")
        claims = []
    for claim in claims:
        if not isinstance(claim, dict):
            refusals.append("SCHEMA claim is not an object")
            continue
        cid = claim.get("id", "<unnamed>")
        if claim.get("weight") not in WEIGHTS:
            refusals.append(f"SCHEMA claim {cid} weight not in {WEIGHTS}")
        citations = claim.get("citations")
        if not isinstance(citations, list) or not citations or \
                any(c not in source_by_id for c in citations):
            refusals.append(f"UNCITED_CLAIM {cid}")
            continue
        cited_levels = [source_by_id[c]["access"]["level"]
                        for c in citations
                        if isinstance(source_by_id[c].get("access"), dict)
                        and "level" in source_by_id[c]["access"]]
        if claim.get("weight") == "certifying" and cited_levels and \
                all(l == "not_accessed" for l in cited_levels):
            refusals.append(f"UNACCESSED_SOURCE {cid}")
        if cited_levels and all(l == "not_accessed" for l in cited_levels):
            warnings.append(
                f"advisory-only claim {cid}: every cited source is "
                "not_accessed — it informs authoring, it certifies nothing")

    sweep = doc.get("sweep")
    if not isinstance(sweep, dict):
        refusals.append("SWEEP_INCOMPLETE sweep section missing")
    else:
        intensities = sweep.get("intensities") or []
        missing = [i for i in REQUIRED_INTENSITIES if i not in intensities]
        angles = sweep.get("angles") or []
        missing_angles = [a for a in REQUIRED_ANGLES if a not in angles]
        if missing or missing_angles or not sweep.get("checklist"):
            refusals.append(
                "SWEEP_INCOMPLETE"
                + (f" intensities missing {missing}" if missing else "")
                + (f" angles missing {missing_angles}"
                   if missing_angles else "")
                + (" checklist empty" if not sweep.get("checklist") else ""))

    discipline = doc.get("verdict_discipline")
    if not isinstance(discipline, dict) or \
            discipline.get("states") != REQUIRED_STATES or \
            discipline.get("uninspected_is_not_assessed") is not True or \
            discipline.get("manual_mode_handover") is not True:
        refusals.append(
            "SCHEMA verdict_discipline must carry exactly the states "
            "pass/needs_review/not_assessed with uninspected_is_not_assessed "
            "and manual_mode_handover both true")

    return refusals, warnings


def _base_contract():
    """A minimal contract that must validate clean."""
    return {
        "format": "anatomy-contract/1",
        "contract_id": "selftest",
        "version": "0",
        "automatic_anatomy_certification": False,
        "sources": [
            {"id": "read-source", "name": "A read source",
             "locator": "example",
             "access": {"level": "full",
                        "note": "Read in full by the selftest lane.",
                        "evidence": {"reader": "selftest",
                                     "date": "2026-12-27",
                                     "scope": "the whole document"}}},
            {"id": "unread-source", "name": "An unread source",
             "locator": "example",
             "access": {"level": "not_accessed",
                        "note": "Not accessed; named as citation of record."}},
        ],
        "claims": [
            {"id": "cert-claim", "statement": "A certifying claim.",
             "weight": "certifying", "citations": ["read-source"]},
            {"id": "adv-claim", "statement": "An advisory claim.",
             "weight": "advisory", "citations": ["unread-source"]},
        ],
        "sweep": {"intensities": list(REQUIRED_INTENSITIES),
                  "angles": list(REQUIRED_ANGLES),
                  "checklist": ["one named check"]},
        "verdict_discipline": {
            "states": list(REQUIRED_STATES),
            "uninspected_is_not_assessed": True,
            "manual_mode_handover": True},
    }


def selftest():
    cases = []

    def plant(name, mutate, expect_refusal):
        doc = copy.deepcopy(_base_contract())
        mutate(doc)
        refusals, _ = validate(doc)
        hit = any(r.startswith(expect_refusal) for r in refusals)
        cases.append((name, expect_refusal, hit, refusals))

    refusals, _ = validate(_base_contract())
    cases.append(("base contract validates clean", "PASS",
                  refusals == [], refusals))

    plant("uncited claim (empty citations)",
          lambda d: d["claims"][0].update(citations=[]),
          "UNCITED_CLAIM")
    plant("uncited claim (undeclared source)",
          lambda d: d["claims"][0].update(citations=["ghost-source"]),
          "UNCITED_CLAIM")
    plant("false access claim (level full, no evidence)",
          lambda d: d["sources"][0]["access"].pop("evidence"),
          "ACCESS_EVIDENCE_MISSING")
    plant("false access claim (note contradicts level)",
          lambda d: d["sources"][0]["access"].update(
              note="Members-only content not accessed."),
          "ACCESS_CLAIM_CONTRADICTION")
    plant("access entry removed",
          lambda d: d["sources"][0].pop("access"),
          "ACCESS_UNDECLARED")
    plant("certifying claim on an unread source",
          lambda d: d["claims"][0].update(citations=["unread-source"]),
          "UNACCESSED_SOURCE")
    plant("certification flag set true",
          lambda d: d.update(automatic_anatomy_certification=True),
          "CERTIFICATION_FLAG")
    plant("certification flag absent",
          lambda d: d.pop("automatic_anatomy_certification"),
          "CERTIFICATION_FLAG")
    plant("sweep missing the 0.75 intensity",
          lambda d: d["sweep"].update(intensities=[0.25, 0.5, 1.0]),
          "SWEEP_INCOMPLETE")

    failed = 0
    for name, expect, hit, got in cases:
        status = "TRIPPED" if hit else "MISSED"
        if not hit:
            failed += 1
        print(f"[{status}] {name} — expected {expect}; refusals: {got}")
    print(f"selftest: {len(cases) - failed}/{len(cases)} legs as expected")
    return 1 if failed else 0


def main(argv):
    if argv == ["--selftest"]:
        return selftest()
    if len(argv) != 1:
        print(__doc__)
        return 2
    with open(argv[0], encoding="utf-8") as fh:
        doc = json.load(fh)
    refusals, warnings = validate(doc)
    for warning in warnings:
        print(f"warning: {warning}")
    if refusals:
        for refusal in refusals:
            print(f"REFUSED {refusal}")
        return 1
    print(f"PASS {doc.get('contract_id')} v{doc.get('version')}: "
          f"{len(doc.get('claims', []))} claims, "
          f"{len(doc.get('sources', []))} sources, sweep complete, "
          "automatic_anatomy_certification false")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
