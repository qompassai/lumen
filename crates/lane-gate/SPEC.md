# lane-eligibility/1 — the generation-route eligibility gate, as a spec

Extracted 2026-12-03 from cartone's `decide()` (`src/decide.rs`) and
route model (`src/config.rs`) at cartone main `ce8e70d`, under the
Owner's retirement-and-transplant ruling of 2026-12-03 19:55 PT.
This spec is the semantics of record. The mechanism that implements
it is the `lane-gate` crate; cartone's own `decide()` is the
reference oracle for parity (see `vectors.json`: every case's
expected verdict, code, and reason were produced by cartone first).

## What the gate is

A pure function over (route, content class, job kind) that decides
whether a generation job may run on a route. It performs no I/O,
holds no state, and is the enforcement point for one security fact:
**a route's eligibility comes from the route's own terms** — a
hosted route whose terms bar adult content is SFW-only — and is
enforced by the route table, never inferred from prompt wording.

The mechanism is generic and crosses the Bloch line; route content
never does. Each engine keeps its own route table, on its own side,
naming its own routes and their terms.

## Inputs

- **Route** — one generation backend in the deciding engine's own
  table:
  - `name` — the route's identity in that table (unique per table).
  - `kind` — the job kind the route serves (below).
  - `enabled` — whether the route accepts jobs at all. A disabled
    route is still listed — honestly, as disabled — but the gate
    denies every job for it.
  - `terms` — the route's **terms class**: the ordered set of
    content classes the route's terms permit. Never empty (a route
    whose terms permit nothing cannot be decided honestly, and a
    table entry declaring no permitted class is refused at table
    validation). The common shapes have names: `local` (both
    classes — a local route with no terms bar), `sfw_only`,
    `nsfw_only`.
- **Content class** — the job's class, declared by the caller:
  `sfw` | `nsfw`. There is no default and no third value; an
  unparseable class does not exist as a class.
- **Job kind** — what the job asks the route to make:
  `image` | `video` | `tts`. The vocabulary is cartone's; it has
  no music or mesh kind (see "Vocabulary limits").

## The decision

Checks run in a fixed order — the order is part of the contract,
because a denial always names the first rule that fires:

1. **Kind.** If the route's kind ≠ the job's kind, deny
   `kind_mismatch`: the route cannot make that at all.
2. **Terms.** Else, if the route's terms do not permit the job's
   content class, deny `lane_not_eligible`: the route's terms bar
   this class — the security fact a caller most needs, named
   before enablement (a route that is both SFW-only and disabled
   still reports the lane fact to an NSFW job).
3. **Enablement.** Else, if the route is disabled, deny
   `route_disabled`: the route is off until configured.
4. Else, **allow**.

A denial carries a machine-readable `code` (above) and a
human-readable `reason` that names the route, the classes/kinds
involved, and — for `lane_not_eligible` — the route's eligible
classes. Reason formats are cartone's, character for character;
the parity battery compares them exactly.

## Table validation (fail-closed)

A route table refuses to load when: a route name is empty or
duplicated; a route declares an empty terms set. (Cartone's table
also validated broker concerns — unit cost, timeouts, command
templates. Those are broker state, not gate semantics, and are not
part of this spec.)

## What is not in the mechanism

- Execution: command templates, queues, workers, retries.
- Cost: unit costs and the per-job ledger (broker state; see the
  retirement record for the queue/ledger disposition).
- Custody: torogao-comfy's `Lane` (C1 §9) segregates records and
  outputs by lane in storage. That is a different mechanism with
  the same vocabulary; the gate neither replaces nor consults it.

## Vocabulary limits (recorded, not stretched)

- No **music** kind: lumen's unimplemented `aria` roster name has
  no route in this vocabulary and is not tabled.
- No **mesh** kind: torogao's `trellis2-blockout` workflow takes an
  image artefact and produces a 3D blockout; in this vocabulary its
  job kind is `image` — the class of the artefact the job submits.
  If a future route's submitted artefact is not image/video/tts,
  the vocabulary must be extended by a spec revision, with the
  oracle re-run, not by a local improvisation.

## Engine tables (each engine's own content; not part of the crate)

- **torogao** (`torogao-gen-broker`): `origination` (image, local),
  `edit` (image, local), and one entry per production workflow in
  the torogao-comfy registry (variant graphs included), keyed by
  the workflow's canonical graph SHA-256 — the identity a comfy
  declaration actually carries — all local terms. The registry's
  evidence-class graphs are tabled **disabled** under their
  registry name (evidence is registered for identity, never for
  submission). A comfy graph hash with no table entry is not
  gate-decided: the broker's parser is registry-free by design,
  and the C1 driver refuses unregistered graphs against the live
  registry at submit, gate or no gate. A broker test binds the
  table to the registry of record, so a registry edit without a
  table edit fails the suite.
- **lumen** (generation lane): `lumen_txt2img` (image, sfw_only),
  `lumen_img2img` (image, sfw_only), `vera` (video, sfw_only,
  disabled — an unimplemented roster name carried as data).

## Caller contracts (a named divergence from cartone)

Cartone required every submitted job to declare its lane. The
engines' existing job contracts predate the gate, so the transplant
takes the surgical form: **a job that declares a content class is
gated, unconditionally** (torogao: the optional top-level `lane`
field on origination/edit documents; the comfy declaration's
already-required `lane` field; lumen: the optional `lane` field on
the two generation requests). A job that declares no class is not
gated — it runs under the engine's custody, exactly as it did
before the transplant. This divergence is deliberate and recorded
in the retirement record; closing it is a contract revision for
the engines' callers, not a silent change made here.
