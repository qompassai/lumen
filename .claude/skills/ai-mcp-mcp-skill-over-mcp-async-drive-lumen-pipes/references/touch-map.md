# Touch map — ai-mcp-mcp-skill-over-mcp-async-drive-lumen-pipes

What this skill touches across the estate, extracted from the
bundle's own text. Paths use $-variable form wherever a variable
form exists (path-variable convention, 2026-12-20) and are
machine-named (hatch / primo) where a concrete path remains.

mcp_servers:
  - lumen
mcp_tools:
  - none named in the bundle text
binaries:
  - cargo
  - geofunc_probe
  - git
  - gltf_ingest
  - gltf_rig
  - lumen
  - lumen-factory
  - pmx_census
  - pmx_convert
  - python3
paths_read:
  - $HOME/workspace/content-factory-20261103/sfw/PIPES.md (machine: hatch or primo (mirror trees exist on both))
  - $HOME/workspace/fleet-grill-evaluation-20261219/L04-lumen.md (machine: hatch or primo (mirror trees exist on both))
  - $HOME/workspace/tutorial-extraction-20261125/youtube/DISTILLED.md (machine: hatch or primo (mirror trees exist on both))
  - $XDG_CONFIG_HOME/lumen/lumen.toml (machine: per-machine binding)
  - $XDG_DATA_HOME/atelier/… (machine: per-machine binding)
  - $XDG_DATA_HOME/lumen/qompass/src (machine: primo)
  - $XDG_DATA_HOME/lumen/… (machine: per-machine binding)
  - $XDG_DATA_HOME/pax/sfw-pipes-20261103/ (machine: per-machine binding)
  - $XDG_DATA_HOME/pax/sfw-pipes-20261103/lumen-wt (machine: per-machine binding)
  - /opt/lumen/bin/geofunc_probe (machine: primo)
  - /opt/lumen/bin/lumen (machine: primo)
  - /opt/lumen/bin/lumen-factory (machine: primo)
  - /opt/lumen/specs/geofunc/registry_data.json (machine: primo)
  - /opt/lumen/tools/lumen-factory (machine: primo)
  - /opt/lumen/tools/lumen-gl-oracle (machine: primo)
paths_written:
  - $HOME/.GH/Qompass/lumen (machine: hatch or primo (mirror trees exist on both))
  - $HOME/workspace/canon-lock-fleet-20261202/PARITY-UPDATE-RECORD.md (machine: hatch or primo (mirror trees exist on both))
  - $HOME/workspace/character-builder-torogao-lumen-20261219/PHASE1-CENSUS.md (machine: hatch or primo (mirror trees exist on both))
  - $HOME/workspace/dual-usability-rewrites-20261201/GEN-REPRO-RECORD.md (machine: hatch or primo (mirror trees exist on both))
  - $HOME/workspace/dual-usability-rewrites-20261201/LUMEN-PARITY-RECORD.md (machine: hatch or primo (mirror trees exist on both))
  - $HOME/workspace/dual-usability-rewrites-20261201/SESSION-RECORDS-RECORD.md (machine: hatch or primo (mirror trees exist on both))
  - $HOME/workspace/dual-usability-rewrites-20261201/TOROGAO-TOOLBENCH-RECORD.md (machine: hatch or primo (mirror trees exist on both))
  - $HOME/workspace/skill-card-audit-20261201/buildout/D2.md (machine: hatch or primo (mirror trees exist on both))
  - $HOME/workspace/skill-card-audit-20261201/buildout/F20.md (machine: hatch or primo (mirror trees exist on both))
  - $HOME/workspace/tutorial-value-buildout-20261125/PLAN.md (machine: hatch or primo (mirror trees exist on both))
  - /opt/lumen (machine: primo)
  - /opt/lumen/specs/agent-card.json (machine: primo)
  - /opt/lumen/specs/server.json (machine: primo)
  - /opt/torogao/bin/geofunc_probe (machine: primo)
processes_services:
  - none named in the bundle text
sibling_skills:
  - ai-mcp-mcp-skill-async-develop-meister (SK-0008)
  - ai-mcp-mcp-skill-over-mcp-async-drive-lumen (SK-0025)
  - ai-mcp-mcp-skill-over-mcp-async-drive-lumen-sprite-to-3d (SK-0027)
  - game-2d-direct-sprite-acting (SK-0333)
  - game-3d-rigify-blender (SK-0337)
  - game-motion-add-game-feel-juice (SK-0393)
  - game-nsfw-character-build-fleet-parametric (SK-0285)
external_services:
  - none named in the bundle text

provenance:
  generated_from: bundle text (text-extracted)
  sources: SKILL.md, references/live-state-20261219.md, skill-card.md
  date: 2026-12-20
  verification: pending batch spot-verification

provisioning:
  generated: 2026-12-20, skill-flakes tranche, from this map's binaries field
  flake: flake.nix + flake.lock in the bundle root
  rows:
    - binary: cargo
      provisioned_by: host
      note: estate Rust toolchain is rustup-managed (nightly default, Owner ruling 2026-12-08); a nixpkgs cargo would silently substitute a different toolchain
    - binary: geofunc_probe
      provisioned_by: host
      note: estate /opt tool; flake output at its own refresh (N5)
    - binary: git
      provisioned_by: flake
      flake_attrs: git
    - binary: gltf_ingest
      provisioned_by: host
      note: estate torogao tool
    - binary: gltf_rig
      provisioned_by: host
      note: estate torogao tool
    - binary: lumen
      provisioned_by: mcp-server
    - binary: lumen-factory
      provisioned_by: host
      note: estate /opt tool; flake output at its own refresh (N5)
    - binary: pmx_census
      provisioned_by: host
      note: estate torogao tool
    - binary: pmx_convert
      provisioned_by: host
      note: estate torogao tool
    - binary: python3
      provisioned_by: flake
      flake_attrs: python3
