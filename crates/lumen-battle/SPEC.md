# battle/1 — Shared-Core Battle Spec

**Format name:** `battle/1` · **Version:** 1.0 · **Status:** spec of record,
Lane B1 of the extraction→adaptation implementation programme, 2026-12-07.
**Fork of record:** F-SM-3 (ruled 2026-12-07) — one shared-core battle
spec, versioned once, bundled by both engines; no parallel per-engine
tables. **Family:** M-05, M-06, M-07, M-10, M-14, M-27, M-28, M-39
(`MAPPING.md` Part 2).

**Bloch discipline.** This spec is mechanism only: table shapes, the
algebra, the state machine, the derivation rules. No value, name, or
example from any source title appears in this spec, its fixtures, or
its reference implementation. Every illustrative value is synthetic
and labelled synthetic. All fixtures under `fixtures/` are synthetic.

**F-SM-1 boundary (stated, not pre-decided).** This spec's construction
is mechanism-only by construction. Whether the battle family is
reclassified as an SFW extract so the SFW engine may bundle it is a
separate Owner ruling (F-SM-1, family 1 in `IMPLEMENTATION.md`).
This spec does not pre-decide that ruling; it is written so that
either bundling outcome consumes the identical artefact.

**Conventions.** Tiger Style: bounded, explicit, no hidden behaviour.
All quantities are integers. Multipliers are milli-units
(`1000` = ×1.0). Percents are integer percent points. Division is
floor division throughout. There are no floats anywhere in a
`battle/1` artefact; a float is refused (`E_NON_INTEGER`).

---

## 1. Canonical serialisation (all table shapes)

Every `battle/1` table is one JSON object:

```json
{"format": "battle/1", "kind": "<kind>", "rows": [ ... ]}
```

Canonical form — the only form a conforming parser accepts:

- UTF-8, keys sorted lexicographically at every depth, separators
  `(",", ":")` (no insignificant whitespace), exactly one trailing
  newline.
- Integers only; no floats, no `NaN`/`Infinity`.
- Row `id`s are non-empty strings, unique within a table
  (`E_DUPLICATE_ID`).
- A byte stream that parses but is not in canonical form is refused
  (`E_NON_CANONICAL`). Round-trip law: parse → serialise is
  byte-identical for every conforming artefact.

Kinds defined by this version: `difficulty`, `skill`, `combo`,
`elite_effect`, `buff`, `statblock_cases`, `recovery_cases`,
`phase_fsm`, `judge_cases`, `frame_row`, `frame_sim_cases`,
`subsystem`. Case kinds (`*_cases`) carry evaluator fixtures: inputs
plus the expected outputs the algebra must reproduce exactly.

## 2. Difficulty table — M-05 (`kind: difficulty`)

One row per difficulty tier. A row is a vector of multiplicative
fixes applied over base stats:

| Field | Type | Rule |
|---|---|---|
| `id` | string | unique |
| `fixes.hp_milli`, `fixes.damage_milli`, `fixes.attack_rate_milli` | int > 0 | milli-unit multipliers (`E_FIX_NONPOSITIVE`) |
| `combined_milli` | int | the declared product of the fixes |

**Derivation rule.** `combined_milli` must multiply out:
`combined_milli = floor(hp_milli × damage_milli × attack_rate_milli / 1_000_000)`.
A row whose declared combined value differs is refused —
`E_FIX_PRODUCT_MISMATCH`. (This is the M-05 control of record,
generalised: the table carries its own product so a reader can check
the row without a second artefact, and the check is mechanical.)

**Application.** `fixed(stat) = floor(base(stat) × fix_milli / 1000)`
per stat, independently.

## 3. Skill table — M-06 (`kind: skill`)

| Field | Type | Rule |
|---|---|---|
| `id` | string | unique |
| `cost_type` | enum | `sp` \| `hp` \| `none` (`E_SKILL_COST_TYPE`) |
| `cost_amount` | int ≥ 0 | must be 0 when `cost_type` is `none` |
| `cast_time_ticks`, `need_time_ticks`, `cooldown_ticks`, `range` | int ≥ 0 | negative refused (`E_SKILL_NEGATIVE_FIELD`) |

Cost type + amount, cast time, and need (charge) time are the row's
whole semantics in v1; effect payloads are title config and are not
part of the shared shape.

## 4. Combo table — M-07 (`kind: combo`)

A combo is a timed chain: an ordered list of steps, each naming a
skill and the tick window in which the next input must land.

| Field | Type | Rule |
|---|---|---|
| `id` | string | unique |
| `steps[].skill_id` | string | must exist in the bundle's skill table (`E_COMBO_UNKNOWN_SKILL`) |
| `steps[].window_start_tick` | int ≥ 0 | |
| `steps[].window_end_tick` | int | must be > start (`E_COMBO_WINDOW`) |

Steps are non-empty (`E_COMBO_EMPTY`) and strictly ordered: each
step's window starts after the previous step's window ends
(`E_COMBO_WINDOW_ORDER`). Windows are **closed**: a step is
satisfied by an input at tick `t` with `start ≤ t ≤ end`; the
ordering rule is stated over window ends so closed windows of
consecutive steps never overlap.

## 5. Buff algebra — M-28 (`kind: buff`)

| Field | Type | Rule |
|---|---|---|
| `id` | string | unique |
| `series_id` | string | buffs sharing a series share one max-stack |
| `max_stack` | int ≥ 1 | (`E_BUFF_MAX_STACK`); two rows of one series declaring different maxima conflict (`E_BUFF_SERIES_MAX_CONFLICT`) |
| `per_stack` | object string→int | per-stack numeric contributions, field names are the consumer's stat vocabulary |
| `trigger_timepoint`, `tick_timepoint` | enum | `on_apply` \| `begin_turn` \| `end_turn` \| `on_hit` \| `on_suffer` \| `never` (`E_BUFF_TIMEPOINT`) |
| `required_buff_id` | string \| null | must name a buff in the table (`E_BUFF_GATE_UNKNOWN`) |
| `blocked_buff_id` | string \| null | same; required ≠ blocked (`E_BUFF_GATE_CONTRADICTION`) |
| `absorb` | object \| null | per-user dictionaries: `absorb[user][resource] = percent`, resource ∈ `hp` \| `sp` \| `discipline` (`E_BUFF_ABSORB_RESOURCE`), percent ∈ [0, 100] (`E_BUFF_ABSORB_RANGE`) |

**Stack algebra (BuffSum × stack).** The summed contribution of a
buff at stack `s` is every numeric `per_stack` field multiplied by
`s`, and every absorb percent multiplied by `s`, summed per user per
resource across buffs. Applying a stack above the series max-stack
is refused — `E_BUFF_STACK_EXCEEDS_SERIES_MAX`; a negative stack is
`E_BUFF_STACK_RANGE`.

**Gates.** A buff may be applied to a target only if its required
buff is active on that target (`E_BUFF_GATE_REQUIRED_MISSING`) and
its blocked buff is not (`E_BUFF_GATE_BLOCKED_PRESENT`).

**Timepoints.** `trigger_timepoint` is when the buff's gated effect
fires; `tick_timepoint` is when its duration/stack bookkeeping
advances. Both are data, never code paths chosen by the consumer.

## 6. Elite-effect table — M-10 (`kind: elite_effect`)

Named modifier rows attached to elite encounters. A row is
`{id, buff_id, stack}`: `buff_id` must name a row of the bundle's
buff table (`E_ELITE_UNKNOWN_BUFF`) and `stack ≥ 1`
(`E_ELITE_STACK`). Elite effects have no algebra of their own — they
are applications of §5 at the declared stack, so the buff algebra's
refusals (including the series max-stack refusal, evaluated when the
effect is applied) govern them.

## 7. Percent-multiplier stat block — M-27

A combatant's stat state is:

```json
{"base_max": {"hp": int, "sp": int, "discipline": int},
 "current":  {"hp": int, "sp": int, "discipline": int},
 "total_percent": {"hp": int, "sp": int, "discipline": int}}
```

**Total rule.** Per resource, `Total% = Upgraded% + Buffed%` — the
sum of the upgrade-derived percent and the buff-derived percent.
The two summands are carried separately by the consumer; the block
stores their total.

**Actual-max rule.** Per resource,
`actual_max = floor(base_max × (1 + Total% × 0.01))`
`= floor(base_max × (100 + Total%) / 100)`.

**RULE-RESCALE-ASYMMETRY (named rule of record).** When a resource's
total percent *increases*, its current value scales by the delta
factor: `current' = floor(current × new_actual_max / old_actual_max)`
— **for HP and SP only. The discipline current does NOT scale on
increase.** This asymmetry is preserved exactly as measured in the
source mechanism; it is a rule, not a defect to be normalised away.
On a decrease or an unchanged total, no current scales. After any
total change, every current is clamped to `[0, actual_max]`.

A claimed transition whose expected currents violate the algebra is
refused: discipline scaled on increase is
`E_RESCALE_DISCIPLINE_SCALED`; any other mismatch is
`E_STAT_TRANSITION_MISMATCH`. Transitions are carried as
`statblock_cases` (`{before, after_total_percent, expected_current}`).

**BeginTurn recovery algebra.** At the begin-turn phase (§8):
`HP += Total.HPRecovery`; `SP += own SPRecovery + Total.SPRecovery`;
discipline is not recovered by this rule. Results clamp to
`[0, actual_max]`. Carried as `recovery_cases`
(`{state, own_sp_recovery, total_recovery, expected_current}`).

## 8. Phase FSM — M-27 (`kind: phase_fsm`)

One row: `{id, order, judge_removal_before_verdict}`. The order is
fixed by this spec:

```
begin_turn → pre_handle → handle → judge → end_turn → begin_turn …
```

Any other order is refused (`E_PHASE_ORDER`). Semantics per phase:

- **begin_turn** — flush pending entrants; run the BeginTurn
  recovery algebra (§7) for every participant.
- **pre_handle** — declarations for the turn are collected.
- **handle** — declared actions resolve in participant order;
  per-action timers (cast/need ticks) decrement once per handle.
- **judge** — **judge-after-removal ordering (named rule):** first
  remove every participant with `hp ≤ 0`, *then* evaluate the
  verdict over the survivors: no player-side survivor → `defeated`;
  else no enemy-side survivor → `win`; else `in_battle`. A table
  declaring removal after (or interleaved with) the verdict is
  refused — `E_JUDGE_ORDER`.
- **end_turn** — cooldowns tick down by 1, floored at 0;
  end-turn-timepoint buffs tick (§5).

Judge behaviour is carried as `judge_cases`
(`{participants: [{id, side, hp}], expected_removed, expected_verdict}`),
`side ∈ player | enemy`.

## 9. Battle-as-subsystem seam — M-14 (`kind: subsystem`)

Battle is a *subsystem* of a host game, not a standalone economy.
One row declares the seam:

| Field | Rule |
|---|---|
| `cast_ref`, `economy_ref` | non-empty strings naming the host's shared cast and economy (`E_SUBSYSTEM_SEAM`) |
| `shares_cast`, `shares_economy` | must be `true` — battle references the host's cast and economy; it never copies them |
| `reward_currency`, `entry_currency` | names in the host economy's currency vocabulary |

Battle outcomes (rewards, costs) are denominated in the host
economy through this seam; the spec defines no currency, shop, or
roster of its own.

## 10. Frame-timer combat rows — M-39 (`kind: frame_row`)

Real-time combat rows driving a deterministic frame sim:

| Field | Type | Rule |
|---|---|---|
| `id` | string | unique |
| `damage` | int ≥ 0 | per landed hit |
| `hit_stun_frames` | int ≥ 0 | frames the target is stunned after a landed hit |
| `invincibility_frames` | int ≥ 0 | post-hit invincibility frames granted to the target |
| `knockback_milli` | int ≥ 0 | milli-unit knockback impulse per landed hit |

Any negative field is refused: frame fields with
`E_NEGATIVE_FRAMES`, others with `E_FRAME_ROW_NEGATIVE`.

**Frame sim (deterministic).** Input: one row, a target HP, and a
list of hit frames. Frames process in ascending order. A hit at
frame `f` is a no-op while `f < invincible_until`. A landed hit:
`hp = max(0, hp − damage)`; `stun_until = f + hit_stun_frames`;
`invincible_until = f + invincibility_frames`;
`knockback_total += knockback_milli`. Output:
`{hp, landed_hits, stun_until, invincible_until, knockback_total_milli}`
(with `*_until = −1` when no hit has landed). Pure integer
arithmetic over sorted inputs — twin runs are byte-identical.
Carried as `frame_sim_cases` (`{row_id, target_hp, hits, expected}`).

## 11. Refusal codes (complete for v1)

`E_FORMAT` · `E_KIND` · `E_SHAPE` · `E_NON_CANONICAL` ·
`E_NON_INTEGER` · `E_DUPLICATE_ID` · `E_FIX_NONPOSITIVE` ·
`E_FIX_PRODUCT_MISMATCH` · `E_SKILL_COST_TYPE` ·
`E_SKILL_NEGATIVE_FIELD` · `E_COMBO_EMPTY` ·
`E_COMBO_UNKNOWN_SKILL` · `E_COMBO_WINDOW` · `E_COMBO_WINDOW_ORDER` ·
`E_BUFF_MAX_STACK` · `E_BUFF_SERIES_MAX_CONFLICT` ·
`E_BUFF_TIMEPOINT` · `E_BUFF_GATE_UNKNOWN` ·
`E_BUFF_GATE_CONTRADICTION` · `E_BUFF_GATE_REQUIRED_MISSING` ·
`E_BUFF_GATE_BLOCKED_PRESENT` · `E_BUFF_STACK_RANGE` ·
`E_BUFF_STACK_EXCEEDS_SERIES_MAX` · `E_BUFF_ABSORB_RESOURCE` ·
`E_BUFF_ABSORB_RANGE` · `E_ELITE_UNKNOWN_BUFF` · `E_ELITE_STACK` ·
`E_RESCALE_DISCIPLINE_SCALED` · `E_STAT_TRANSITION_MISMATCH` ·
`E_PHASE_ORDER` · `E_JUDGE_ORDER` · `E_SUBSYSTEM_SEAM` ·
`E_NEGATIVE_FRAMES` · `E_FRAME_ROW_NEGATIVE`.

Every refusal is a named code; there is no silent clamp, default, or
fallback anywhere in this spec. (The clamps in §7/§8/§10 are algebra
— stated rules of the mechanism, applied identically by every
consumer — not error handling.)

## 12. Reference implementation and gates

`reference/battle.py` — stdlib-only Python: canonical
parser/serialiser, one validator per table shape, cross-table
validators (combo→skill, elite→buff), the stat/buff algebra
evaluators, the judge, and the frame sim.
`reference/run_gates.py` — the gate runner:

- **G1 round-trip** — every fixture parses, validates, and
  re-serialises byte-identical; all case expectations reproduce.
- **G2 determinism** — twin-run of the frame sim and the algebra
  evaluators over all fixtures; outputs byte-identical.
- **G3 planted controls** — four planted violations under
  `fixtures/controls/`, each refused with its named code:
  difficulty product mismatch, buff stack above series max,
  discipline rescaled on increase, negative frames.

Gate results are recorded in the lane record
(`lanes/SPEC-B1-battle.md`) with evidence. A clean run without its
control in the same session is UNVERIFIED, not PASS.

## 13. Versioning

This directory is `specs/battle/1.0/`. A change that alters any
table shape, algebra rule, phase order, or refusal code is a new
minor/major version in a sibling directory; v1 artefacts are never
rewritten in place (rule 13 discipline). Each engine bundles the
version it consumes; neither engine's bundle is a runtime
dependency of the other (independence ruling, 2026-12-01).
