# lifesim/1 — lumen life-sim stat/schedule format

Version 1.0. Crate: `lumen-lifesim` (self-contained; lumen bundles
it, no engine is a runtime dependency of another).

Mechanism only. This format carries the M-12 life-sim mechanism
family — table shapes, derivation rules, and a deterministic
evaluator. It carries no value, name, location, trait, or example
from any source title; test fixtures are synthetic and labelled
as such in the test file.

## Stat block (`declare_stat_block` shape)

Fields: `format` (`lifesim/1`), `money` (integer, ≥ 0), `level`,
`energy_current`, `energy_base_cap`, `energy_growth_per_level`,
`energy_cap`, `stamina_current`, `stamina_max`, `exp`,
`exp_per_skill_point`, `skill_points_spent`, `skill_points`,
`traits` (unique ids; ids are title data, never interpreted).

Derivation rules (validated at declaration, named refusals):

- **Cap growth** — effective cap = base + growth × level; the
  declared `energy_cap` must equal it (`LMN-LIFESIM-CAP-GROWTH`).
  `energy_current` may not exceed it (`LMN-LIFESIM-OVER-CAP`).
- **EXP→skill-points** — unspent = ⌊exp / exp_per_skill_point⌋ −
  spent; the declared `skill_points` must equal it
  (`LMN-LIFESIM-SKILL-POINTS`).
- **Sleep** — restores energy to the effective (grown) cap and
  stamina to `stamina_max`; nothing else changes.
- **Same-trait affection bonus** — bonus = per-shared × |traits
  shared by two blocks|. The multiplier is caller-supplied; the
  shared-count rule shape is the mechanism.

## Schedule (`upsert_schedule` shape)

Fields: `format`, `days` (calendar length; event days are
`0..days`), `slots` (named, ordered), `predicates` (the predicate
catalogue), `locations` (`id`, optional `night_unlock_flag`),
`events` (`id`, `day`, `slot`, optional `predicate`, `one_shot`,
optional `location`), `missions` (`id`, `predicate`).

Rules (validated at upsert, named refusals):

- Every predicate an event or mission names must be declared in
  the catalogue (`LMN-LIFESIM-UNDECLARED-PREDICATE`, naming the
  offending event/mission id). Missions are exactly this: an id
  bound to one catalogue predicate.
- Event days must lie inside the calendar
  (`LMN-LIFESIM-DAY-RANGE`); slots and locations must be declared
  (`LMN-LIFESIM-UNKNOWN-SLOT`, `LMN-LIFESIM-UNKNOWN-LOCATION`);
  event ids are unique (`LMN-LIFESIM-DUPLICATE-EVENT`).

Evaluator (deterministic; pure functions of the documents and the
explicit `ScheduleState`):

- **Resolution** — events due at (day, slot) fire in declaration
  order. A `one_shot` event is consumable: firing records it in
  `ScheduleState.consumed` and it never fires again.
- **Night gate** — a location with a `night_unlock_flag` is
  inaccessible at night until that flag is present; day access is
  never gated by this rule; an ungated location is always
  accessible; an undeclared location is inaccessible.

## Determinism

All sets are ordered (`BTreeSet`); structs serialise in declared
field order via `canonical_json`. Equal inputs evaluate to
byte-identical canonical output (twin-run gate in
`tests/lifesim.rs`).
