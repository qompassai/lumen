# CLAUDE.md — lumen-pen3

Read `AGENTS.md` first: it is the primary instruction file for
this repo. Do not assume another instruction file was auto-loaded.
If anything here conflicts with `AGENTS.md`, surface the conflict
instead of silently weakening the repo rules in `AGENTS.md`.

## Claude Code notes

- Repo shape, from its own README: this is a lumen tree —
  `ai.qompass/lumen`, a cross-platform, cross-media conversion
  engine in Rust (edition 2024, `rmcp` 3.8.0) with one operation
  core behind MCP tools, an A2A agent surface (`A2A_DESIGN.md`),
  and a deterministic policy layer checked against
  `lumen-policy.toml` (`POLICY_DESIGN.md`). The workspace members
  are the `crates/` set listed in the root `Cargo.toml`.
- Skills discovery: `.claude/skills/` is the Claude Code skills
  slot; no skills directory was in evidence at authoring time, so
  check for one before relying on it. The memory in `.ai/` names
  an external lumen sprite-to-3D skill path — treat that as a
  pointer to verify, not as a repo-local skill.
- Memory: current-work notes live at `.ai/memory/current.md`, and
  the roadmap at `.ai/roadmap.md`. The roadmap's own instructions
  say to run its `bloch task start` / `bloch task done` flow for
  roadmap tasks, with `verify:` commands as the gate; the memory
  records the curative-fix policy (fix failures in code, never
  file them as known limitations) and scoped push authorization
  with byte-identical remote verification, never force-push.
- Flake note from its header: the package build is not hermetic
  yet (render/GUI crates), the flake provides the pinned devShell,
  `nix flake check` is its gate, and cargo on the host remains the
  build path until that blocker clears.
