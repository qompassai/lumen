# The anatomy contract — carried into expression authoring (FacialForge C3)

This is the prompt-side form of the anatomy contract. The artefact
of record is `anatomy-contract.json` beside this file
(`anatomy-contract/1`, schema `anatomy-contract.schema.json`,
validator `scripts/validate_anatomy_contract.py`). This rendering
and the JSON are one contract: if they ever disagree, the JSON
governs and the disagreement is a defect to file, not a choice to
make silently.

**Why it exists.** Hero-review Rule 10 — *pass an expression
component only from judged-size stills with its moving mechanism
named and probe-verified; a morph's name is never evidence of what
it moves* — binds at verdict time. This contract carries the same
discipline into the authoring prompt itself, so the mechanism is
named before the key is built, not reconstructed after. (Adopted
2026-12-27 from the FacialForge census, hatch
`~/workspace/facialforge-census-20261227/CENSUS.md` §2/§4-C3;
clean-room, mechanism only.)

## The contract, as read into an authoring or review prompt

You are authoring (or reviewing) a facial shape key. The following
mechanism contract governs the work. It is not decoration: a key
that violates a named mechanism fails, however clean it renders.

**No automatic certification.** `automatic_anatomy_certification`
is `false`, permanently. Geometry metrics — ranges, smoothness,
hash equality — are evidence for a verdict, never the verdict.
Anatomical correctness is judged, by a named method, or it is
reported `not_assessed`.

**Mechanism before shape.** Every key names its moving mechanism
from the contract's claims before it is authored: soft-tissue
muscle action and skeletal jaw motion are different mechanism
classes, and a key states which it moves. In particular:

- Jaw opening is TMJ rotation **and** translation — never a
  vertical stretch of the lower face.
- In a jaw key the lower teeth follow the jaw; the upper teeth
  and the head are held.
- Lip, corner, and cheek deformation preserves thickness and
  volume at every intensity.
- A key adds no unintended activity in regions it does not name.
- FACS/AU labels describe movement; they are not deformation
  targets, and no key is equated 1:1 with a single muscle or AU.

**Source honesty.** Every claim in the contract cites a declared
source, and every source declares its access scope — what was
actually read, by whom, and what was not read. A source nobody has
read may advise; it may never certify. Do not claim wider reading
than the contract's access entries state, and do not upgrade an
entry you have not earned: upgrading means a lane actually read
the source and recorded the evidence (reader, date, scope).

**The intensity sweep.** After authoring, inspect the result at
intensities **0.25 / 0.5 / 0.75 / 1.0**, from front, three-quarter,
and side, against the contract's checklist: jaw motion form; lip
thickness and volume; corner/cheek continuity; teeth–lip
penetration; inverted faces / self-intersection; eye-area
interference; leakage into held regions. The sweep is part of the
authoring act, not a later favour: a key that has not been swept
has not been authored, only drafted.

**Honest verdicts.** Every inspected item is reported `pass`,
`needs_review`, or `not_assessed`, with method and evidence. An
item nobody inspected is `not_assessed` — never implied covered.
In manual-review mode the visual sweep is handed to the human
reviewer explicitly, and automation reports those items
`not_assessed` rather than implying coverage it did not perform.

## Using it

- **Authoring (factory steps 3–4):** the prompt that authors or
  completes a `Fac_` key carries this contract and names the key's
  mechanism class against its claims. The sweep runs before the
  key is offered to the A10 gates.
- **Review (C2 pass and verdict packs):** the contract is a frozen
  input to the fresh-context shape-key review, and an expression
  item's verdict-pack section names the contract id/version and
  files the sweep record beside its stills.
- **Validation:** `python3 scripts/validate_anatomy_contract.py
  references/anatomy-contract.json` must pass before any lane
  consumes the contract; `--selftest` runs the planted controls
  (uncited claim, false access claim, certification flag, partial
  sweep — each refused by name).
