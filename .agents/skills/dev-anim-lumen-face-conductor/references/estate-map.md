# Estate Map — lumen-face-conductor

Tools, MCPs, and paths this skill touches (Owner rule
2026-12-20: every skill carries its references map).

## Engine of record

- **lumen** (SFW engine): repo `qompassai/lumen`; primo mirror
  `~/.GH/Qompass/lumen` (primo); the ZZZ-gap foundations landed
  on main `f80fca8a6f7fab2af5e76c417980e53e7d7c337e` (2026-12-25).
  Landing seat of record: primo
  `~/.local/share/pax/zzz-gaps-lumen-20261225/lumen` (worktree;
  its `crates/lumen-face-conductor/src/lib.rs` is the surface this
  skill was written against, read firsthand 2026-12-25).
- This crate: primo `crates/lumen-face-conductor` in the lumen tree.
- Drive skill: `ai-mcp-mcp-skill-over-mcp-async-drive-lumen`;
  pipes: `ai-mcp-mcp-skill-over-mcp-async-drive-lumen-pipes`.

## Sibling skills (the ZZZ-gap lumen family, SK-0711–SK-0715)

- `dev-anim-lumen-batch-sampler` (SK-0711) — lumen-batch-sampler (B1)
- `dev-anim-lumen-cine-vocab` (SK-0712) — lumen-cine (B5)
- `dev-anim-lumen-crowd` (SK-0713) — lumen-crowd (B4)
- `dev-anim-lumen-face-conductor` (SK-0714) — lumen-face-conductor (B2)
- `dev-anim-lumen-pbd-deform` (SK-0715) — lumen-pbd (B3)

(IDs as assigned by the registry build of record, 2026-12-25.)

NSFW-side equivalents live in the separate torogao tree and
the NTRanch skills repo under bloch lane law — not this skill's
surface.

## Records

- Gap census: hatch `~/workspace/zzz-capability-gaps-20261225/RECORD.md` (§3, §5).
- Landing account: hatch `~/workspace/zzz-capability-gaps-20261225/child-lumen.md`.
- In-tree ledger: `docs/programme/parity-ledger.md` in the lumen tree (ZZZ capability-gap foundations section, 2026-12-25).

## Gates

- Crate tests: `cargo test -p lumen-face-conductor` on primo (RUSTC_WRAPPER= per the sccache note).
- Skill gates: `check_skill_spec.py` + `skill_maint` (fleet-skills-write).
