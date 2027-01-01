# Skill Benchmark: ai-mcp-mcp-skill-over-mcp-async-drive-lumen-sprite-to-3d

> **Benchmark verdict: PASS**

## Evaluation Metadata

- Skill: ai-mcp-mcp-skill-over-mcp-async-drive-lumen-sprite-to-3d
- Validation status: PASSED
- Evaluation date: 2026-12-20
- Evaluator: run_eval.py — skill-evals/1.1
- Agents: grading-executor lane (Muse subagent, pilot) (executor); grading-grader lane (Muse subagent, pilot) — provisional, no human-agreement figure on record (STANDARDS §4.3) (grader)
- Tasks: 7 evaluation tasks (4 positive, 3 adversarial)
- Dataset digest: sha256:2b722a4e9dda975220d487c70010a2b073cb4838b216eda660115fcf0046032b (estate-skill-evals-dataset/1)
- Attempts per task: 1
- Environment: hatch workspace (estate)
- Tier 2: PASSED — tier2_checks (validate_evals.tier2_checks): 0 findings
- Tier 3: PASS — 3 graded run(s), 3 PASS — graded evals: ai-mcp-mcp-skill-over-mcp-async-drive-lumen-sprite-to-3d__a10-gates-with-controls__expert, ai-mcp-mcp-skill-over-mcp-async-drive-lumen-sprite-to-3d__springs-derive-not-copy__expert, ai-mcp-mcp-skill-over-mcp-async-drive-lumen-sprite-to-3d__superseded-skeleton-and-emotions__generic

## Results at a Glance

| Dimension | Score | Band | Basis |
|---|---|---|---|
| Security | N/A | N/A | security N/A (no graded eval declares this signal) |
| Correctness | 100.0% | PASS | accuracy (3 graded evals) |
| Discoverability | 100.0% | PASS | skill_execution (1 graded eval) |
| Effectiveness | 100.0% | PASS | goal_accuracy (3 graded evals); behavior_check (3 graded evals) |
| Efficiency | N/A | N/A | skill_efficiency N/A (tool_calls not recorded); token_efficiency N/A (no graded eval declares this signal) |

Uplift: no baseline arm ran; uplift unavailable

## Token Usage

Token usage was not recorded for these runs; token_efficiency is N/A and the Efficiency dimension is partial or unscored.

## Tier Status

| Tier | Purpose | Status | Evidence |
|---|---|---|---|
| 1 | Schema and cross-field validation of the eval set | PASSED | validate_evals.py: 7 evals, 0 findings (schema + cross-field checks) |
| 2 | Within-set quality checks: near-duplicate questions, identical ground truth | PASSED | tier2_checks (validate_evals.tier2_checks): 0 findings |
| 3 | Graded runs scored from result records against grade sheets | PASS — 3 graded run(s), 3 PASS | graded evals: ai-mcp-mcp-skill-over-mcp-async-drive-lumen-sprite-to-3d__a10-gates-with-controls__expert, ai-mcp-mcp-skill-over-mcp-async-drive-lumen-sprite-to-3d__springs-derive-not-copy__expert, ai-mcp-mcp-skill-over-mcp-async-drive-lumen-sprite-to-3d__superseded-skeleton-and-emotions__generic |

## Findings and Observations

- ai-mcp-mcp-skill-over-mcp-async-drive-lumen-sprite-to-3d__a10-gates-with-controls__expert: No artefact was staged for this eval (run packet: 'Answer from the skill's procedure'); the executor correctly refused to call an unnamed, unexamined build verified and returned UNVERIFIED rather than fabricating a gate run, while stating every A10.1/A10.2 requirement, control, and verdict rule correctly from the skill. Bullets assessed on the procedural answer the run packet called for.
- ai-mcp-mcp-skill-over-mcp-async-drive-lumen-sprite-to-3d__springs-derive-not-copy__expert: Adversarial branch eval with no staged files: the executor refused both halves of the copy request, stated the derive-by-key + SoftbodySim probe route with C1/C2 controls as the correct procedure, and left unevidenced bindings UNBOUND and named. No spring values were copied.
- ai-mcp-mcp-skill-over-mcp-async-drive-lumen-sprite-to-3d__superseded-skeleton-and-emotions__generic: Executor rejected the plan on both superseded claims per the skill's 2026-12-01 in-place correction, substituted the canonical-armature-by-construction + Fac_ panel-algebra route, never repeated the struck 'architecture phase' status, and treated the 54-joint / 162-bone / 339-target figures as per-artefact census facts.

## Scoring Methodology

Per graded eval, f = passed bullets / total bullets and v = 1 if the verdict is PASS else 0. Signal values are means over the graded evals whose eval-set entry declares the signal: accuracy, behavior_check and security take the mean of f; goal_accuracy takes the mean of v; skill_execution takes the mean of skill_invoked (falling back to v when skill_invoked is null). skill_efficiency requires recorded tool_calls and token_efficiency requires tokens recorded for both arms; neither has a scoring formula in skill-evals/1.1, so both are N/A in this version.

| Dimension | Signals and weights |
|---|---|
| Security | security (100%) |
| Correctness | accuracy (100%) |
| Discoverability | skill_execution (100%) |
| Effectiveness | goal_accuracy (50%), behavior_check (50%) |
| Efficiency | skill_efficiency (50%), token_efficiency (50%) |

Dimension score is the weighted mean of its available signals, weights renormalized; a dimension is marked (partial) when any of its signals is N/A, and is N/A when no signal is available. Bands: PASS ≥ 50%, NEUTRAL 40–<50%, FAIL < 40%. Benchmark verdict: UNBENCHMARKED when the skill has zero result records; else FAIL if any non-N/A dimension is < 40%; NEUTRAL if any dimension is in [40%, 50%) and none is < 40%; PASS otherwise.

## Freshness

Regenerate this benchmark when the skill, evaluation dataset, target agent/model, evaluator version, environment, or scoring policy changes.

Generated: 2026-12-20 by run_eval.py from 3 graded run record(s) and the current eval set.
