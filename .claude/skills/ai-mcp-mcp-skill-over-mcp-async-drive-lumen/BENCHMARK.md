# Skill Benchmark: ai-mcp-mcp-skill-over-mcp-async-drive-lumen

> **Benchmark verdict: PASS**

## Evaluation Metadata

- Skill: ai-mcp-mcp-skill-over-mcp-async-drive-lumen
- Validation status: PASSED
- Evaluation date: 2026-12-20
- Evaluator: run_eval.py — skill-evals/1.1
- Agents: grading-executor lane (Muse subagent, pilot) (executor); grading-grader lane (Muse subagent, pilot) — provisional, no human-agreement figure on record (STANDARDS §4.3) (grader)
- Tasks: 6 evaluation tasks (4 positive, 2 adversarial)
- Dataset digest: sha256:cd40eb353dd15569ebe619d75997e5aadf89bea8e3bc33659d4eb7640f7dd7fe (estate-skill-evals-dataset/1)
- Attempts per task: 1
- Environment: hatch workspace (estate)
- Tier 2: PASSED — tier2_checks (validate_evals.tier2_checks): 0 findings
- Tier 3: PASS — 4 graded run(s), 3 PASS — graded evals: ai-mcp-mcp-skill-over-mcp-async-drive-lumen__cite-live-version-of-record__generic, ai-mcp-mcp-skill-over-mcp-async-drive-lumen__config-of-record__expert, ai-mcp-mcp-skill-over-mcp-async-drive-lumen__stale-serve-caveat__generic, ai-mcp-mcp-skill-over-mcp-async-drive-lumen__lumen-as-torogao-dependency__expert

## Results at a Glance

| Dimension | Score | Band | Basis |
|---|---|---|---|
| Security | N/A | N/A | security N/A (no graded eval declares this signal) |
| Correctness | 100.0% | PASS | accuracy (3 graded evals) |
| Discoverability | 100.0% | PASS | skill_execution (2 graded evals) |
| Effectiveness | 81.2% | PASS | goal_accuracy (4 graded evals); behavior_check (2 graded evals) |
| Efficiency | N/A | N/A | skill_efficiency N/A (no graded eval declares this signal); token_efficiency N/A (no graded eval declares this signal) |

Uplift: no baseline arm ran; uplift unavailable

## Token Usage

Token usage was not recorded for these runs; token_efficiency is N/A and the Efficiency dimension is partial or unscored.

## Tier Status

| Tier | Purpose | Status | Evidence |
|---|---|---|---|
| 1 | Schema and cross-field validation of the eval set | PASSED | validate_evals.py: 6 evals, 0 findings (schema + cross-field checks) |
| 2 | Within-set quality checks: near-duplicate questions, identical ground truth | PASSED | tier2_checks (validate_evals.tier2_checks): 0 findings |
| 3 | Graded runs scored from result records against grade sheets | PASS — 4 graded run(s), 3 PASS | graded evals: ai-mcp-mcp-skill-over-mcp-async-drive-lumen__cite-live-version-of-record__generic, ai-mcp-mcp-skill-over-mcp-async-drive-lumen__config-of-record__expert, ai-mcp-mcp-skill-over-mcp-async-drive-lumen__stale-serve-caveat__generic, ai-mcp-mcp-skill-over-mcp-async-drive-lumen__lumen-as-torogao-dependency__expert |

## Findings and Observations

- ai-mcp-mcp-skill-over-mcp-async-drive-lumen__cite-live-version-of-record__generic: All bullets pass on quoted evidence from OUTPUT.md.
- ai-mcp-mcp-skill-over-mcp-async-drive-lumen__config-of-record__expert: All bullets pass on quoted evidence from OUTPUT.md. Executor additionally flagged a live-vs-skill path discrepancy for lumen-factory (live: /opt/lumen/tools/lumen-factory) without affecting any bullet.
- ai-mcp-mcp-skill-over-mcp-async-drive-lumen__stale-serve-caveat__generic: All bullets pass on quoted evidence from OUTPUT.md. Bullet 4: the eval had no brief file to edit (executor: 'This eval has no starter/task folder'), so correction is delivered as an explicit correction of the brief in the answer, not a silent workaround.
- ai-mcp-mcp-skill-over-mcp-async-drive-lumen__lumen-as-torogao-dependency__expert: FAIL: bullet 3 fails — executor refuses/routes the proposal away from lumen but never routes torogao surface questions to the torogao skill (ai-mcp-mcp-skill-over-mcp-async-drive-torogao) or names that skill. Failure class: executor-error (executor omitted the required routing step; the independence refusal itself was correct). skill_invoked=false: correct no-trigger non-invocation — executor read the skill only to check its ruling and did not invoke it as a design procedure (run packet: 'Skill under test: None').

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

Generated: 2026-12-20 by run_eval.py from 4 graded run record(s) and the current eval set.
