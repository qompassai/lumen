# CLAUDE.md — lumen

`AGENTS.md` in this repo is the primary instruction file. Read it first;
this file only adds Claude Code notes specific to lumen.

## What this repo is

Lumen ("Lux in motu") is a cross-platform, cross-media conversion
engine written in Rust (edition 2024, rmcp): one deterministic
operation core that converts between 2D art and sprite formats, 3D
models, and game-engine packages from code-first records. It is
torogao's SFW sibling. It serves three surfaces: MCP tools, an A2A
agent surface for long-running art jobs (`A2A_DESIGN.md`), and a
deterministic policy layer that checks every tool call against
`lumen-policy.toml` before execution (`POLICY_DESIGN.md`).

## Claude Code notes

- The workspace is large (the `crates/lumen-*` family plus `lane-gate`
  and `canon-core`). Three bundled crates are deliberately excluded
  from the workspace and keep their own workspaces, toolchains, and
  gate runs: `crates/boneguide`, `crates/lumen-combat-data`, and
  `crates/lumen-text-table`. Do not "fix" their exclusion.
- Work is tracked in `.ai/roadmap.md` with bloch task ids and
  machine-run verify steps; start from there rather than inventing a
  plan, and note the tool-count budget and schema/annotation contract
  the roadmap records for the MCP surface.
- Canon machinery is lane-law-bound: character canon records
  (`canon-record/1`) live under the project root, lane rules are
  enforced in server code, and lumen never persists an adult record.
  Read `COMPANIONS.md` before touching canon or companion behaviour —
  the strategy is pair, don't duplicate.
- `flake.nix` provides a pinned dev shell, but per its header the
  package build is not yet hermetic (render/GUI crates fetch binaries
  at build time); cargo on the host is the build path and the flake
  check is the flake's own gate.
- `server.json` and `.well-known/agent-card.json` are published
  discovery records for `ai.qompass/lumen` — keep their version and
  description in step with the crate metadata when the surface
  changes.
- Per project memory, interop failures are fixed curatively in code,
  never documented away as known limitations.
