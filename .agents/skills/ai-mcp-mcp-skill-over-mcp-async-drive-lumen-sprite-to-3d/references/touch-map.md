# Touch map — ai-mcp-mcp-skill-over-mcp-async-drive-lumen-sprite-to-3d

What this skill touches across the estate, extracted from the
bundle's own text. Paths use $-variable form wherever a variable
form exists (path-variable convention, 2026-12-20) and are
machine-named (hatch / primo) where a concrete path remains.

mcp_servers:
  - lumen
mcp_tools:
  - none named in the bundle text
binaries:
  - git
  - pmx_convert
paths_read:
  - $HOME/.GH/Qompass/lumen (machine: hatch or primo (mirror trees exist on both))
  - $HOME/sprite-mcp (machine: per-machine binding)
  - $HOME/workspace/bin/primo-ssh (machine: hatch or primo (mirror trees exist on both))
  - $HOME/workspace/engine-terminology-20261103/TERMINOLOGY.md (machine: hatch or primo (mirror trees exist on both))
  - $HOME/workspace/fleet-grill-evaluation-20261219/L04-lumen.md (machine: hatch or primo (mirror trees exist on both))
  - $HOME/workspace/lumen-2d3d/format-research.md (machine: hatch or primo (mirror trees exist on both))
  - /opt/lumen/tools/lumen-factory (machine: primo)
paths_written:
  - $HOME/workspace/character-builder-torogao-lumen-20261219/PHASE1-CENSUS.md (machine: hatch or primo (mirror trees exist on both))
  - $HOME/workspace/fleet-buildout-20261201/RIGS-BATCH1-RECORD.md (machine: hatch or primo (mirror trees exist on both))
  - $HOME/workspace/img-video-mesh-pipeline-20261129/BUILD-LOG.md (machine: hatch or primo (mirror trees exist on both))
  - $HOME/workspace/prima-glb-census-20261207/CENSUS-GATE-20261207.md (machine: hatch or primo (mirror trees exist on both))
processes_services:
  - none named in the bundle text
sibling_skills:
  - ai-mcp-mcp-skill-over-mcp-async-drive-lumen (SK-0025)
external_services:
  - none named in the bundle text

provenance:
  generated_from: bundle text (text-extracted)
  sources: SKILL.md, references/backlog.md, references/live-state-20261219.md, skill-card.md, skill.yaml
  date: 2026-12-20
  verification: pending batch spot-verification

provisioning:
  generated: 2026-12-20, skill-flakes tranche, from this map's binaries field
  flake: flake.nix + flake.lock in the bundle root
  rows:
    - binary: git
      provisioned_by: flake
      flake_attrs: git
    - binary: pmx_convert
      provisioned_by: host
      note: estate torogao tool
