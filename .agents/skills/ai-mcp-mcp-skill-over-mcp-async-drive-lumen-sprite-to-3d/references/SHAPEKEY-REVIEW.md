# The fresh-context shape-key review pass (FacialForge C2)

The QA pass for a single facial shape key, adopted clean-room
from the FacialForge census (hatch
`~/workspace/facialforge-census-20261227/CENSUS.md` §1 stage 5,
§4-C2) on 2026-12-27. Guard tool: `scripts/shapekey_review.py`
(stdlib only). Design + gate record: hatch
`~/workspace/facialforge-candidates-20261227/`.

## Why this shape

A key's author cannot review it: the authoring context already
believes the key is right, and an unguarded reviewer can "fix" a
key by quietly moving something else. This pass therefore makes
three things mechanical — **fresh context**, **a protected state**,
and **bounded rounds** — and leaves the judging itself to the
reviewer, under the anatomy contract.

## The pass

1. **Freeze.** When authoring ends, the authoring lane dumps the
   canonical state document (`shapekey-state/1`: per-key
   coordinate arrays plus the protected sections — bones, weights,
   modifiers, materials, transforms — as dumped from the blend)
   and freezes a review pack:
   `shapekey_review.py freeze --state S --target KEY
   --author-session ID --allowlist i,j,k --inputs name=path,...
   --contract estate-fac-anatomy@1.0.0 --out pack.json`.
   The pack records a **protected-state hash** over everything
   except the target key's coordinates, the target's own hash, the
   affected-vertex allowlist from the authoring job, and the
   SHA-256 of every review input — the five-angle captures, the
   neutral set, the intent image, and the anatomy contract. A
   changed input after freeze aborts the review
   (`INPUT_HASH_MISMATCH`): frozen means frozen.
2. **Begin, fresh.** A round opens only under a session id
   different from the author's (`SAME_CONTEXT`). The reviewer is a
   fresh session that never inherits the authoring conversation;
   the pack is its whole world: frozen inputs, the contract, the
   target key isolated (all other keys read as zeroed — the state
   document carries them, the reviewer judges the target alone).
   `begin` re-verifies the input hashes and records the round's
   capture hash of the target key.
3. **Observe.** The reviewer records each angle actually observed
   (`observe --angle front|left45|right45|left90|right90`). The
   intent image is intent evidence, not a ground truth to re-fit
   to. The anatomy contract's sweep (0.25/0.5/0.75/1.0, its
   checklist) is the inspection form.
4. **Correct, guarded — rounds 1–2 only.** A correction is a new
   state document submitted through `apply`. The guard
   re-computes the protected-state hash and refuses by name:
   `PROTECTED_STATE_CHANGED <section>` for anything outside the
   target key that moved, `OUT_OF_TARGET_CHANGE <key>` for another
   key's coordinates, `VERTEX_NOT_ALLOWED <i>` for a changed
   vertex outside the allowlist. An applied correction closes the
   round as corrected; the key loops back for re-capture and
   re-review in the next round.
5. **Verdict, three-state.** `passed | needs_review |
   not_assessed` — no fourth state, no silent pass. `passed`
   requires **all five angles observed** and the target key's
   current hash **equal to the round's capture hash** (the
   geometry that ships is the geometry that was observed);
   anything missing refuses with `VERDICT_PRECONDITION`, naming
   the gap. What the round did not inspect is `not_assessed`.
   Unresolved items close `needs_review`.

## The bounds

- **At most 3 rounds.** A fourth `begin` refuses (`ROUND_CAP`).
- **The final round is read-only.** In round 3, `apply` refuses
  (`FINAL_ROUND_READ_ONLY`); the round observes and verdicts only.
- A key that has not passed in 3 rounds is `needs_review` and
  goes back to authoring as a new job — it does not accumulate
  rounds, and it does not pass by exhaustion.

## Where it sits

Key-level QA beside the A10 gates in this factory's pipeline
(steps 3–4 produce the keys; this pass reviews them before pin
admission). Meister's branch-level fit review governs a different
artefact class and does not substitute; character productions
route key-level QA here (pointer in the coordinate-character-
production skill).
