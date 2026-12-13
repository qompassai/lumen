# Patterns — lumen

## Export gotchas (from format research)

13 concrete gotchas documented in `~/workspace/lumen-2d3d/format-research.md`.
Key ones: Unreal Interchange route (not native), Unity plugin-only GLB,
VRM license defaults must be set deliberately, Mixamo naming provisional.

## Testing

- Unit suite: 372 tests (after raw-bytes-bridge + Godot-loop fixes).
- Live interop gate: Aseprite half run live (inbox 20261013T030835Z):
  3 passed / 0 failed - current.md live-interop item 1 (Aseprite
  truncated-file behavior) CLOSED with live evidence. Bevy half not
  runnable (fixture /home/phaedrus/bevy_mcp absent); current.md items 2-3
  UNVERIFIED, not passing and not failing. Never call interop proven
  until the full live gate passes.
- Treat external tools' actual behavior as the contract, not assumptions.

## Push

- Scoped auth: qompassai/lumen. Remote main == local, byte-identical.
- Repo-seeding lesson: zero-commit repos 409 on blob endpoint — seed via
  one Contents-API PUT, then force-update to real root commit.

## Skill

`~/workspace/skills/lumen-sprite-to-3d/SKILL.md` — mirrored to primo
`~/.claude/skills/`, `~/.local/share/skills/`, `~/.local/share/pax-skills/`.
Status banner updated as milestones land.

## Repomap (codebase map for agents)

One-shot generation (no flake wiring in this repo):

```
bloch /path/to/repo --budget 15000 --out .repomap.txt
```

`.repomap.txt` is a derived artifact — gitignore it, never commit it.
Bloch is a standalone binary — no flake wiring: `cargo install` from
the bloch repo, or `~/.cargo/bin/bloch` on primo. Regenerate manually
when the map goes stale.
