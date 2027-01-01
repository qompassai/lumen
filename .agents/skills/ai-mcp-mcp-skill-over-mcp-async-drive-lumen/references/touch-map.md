# Touch map — ai-mcp-mcp-skill-over-mcp-async-drive-lumen

What this skill touches across the estate, extracted from the
bundle's own text. Paths use $-variable form wherever a variable
form exists (path-variable convention, 2026-12-20) and are
machine-named (hatch / primo) where a concrete path remains.

mcp_servers:
  - lumen
mcp_tools:
  - geofunc_probe
binaries:
  - geofunc_probe
  - lumen
  - lumen-factory
paths_read:
  - $HOME/.cargo/bin/lumen (machine: per-machine binding)
  - $XDG_DATA_HOME/atelier/qompass/src (machine: per-machine binding)
  - /opt/lumen (machine: primo)
  - /opt/lumen/bin/geofunc_probe (machine: primo)
  - /opt/lumen/bin/lumen (machine: primo)
  - /opt/lumen/bin/lumen-factory (machine: primo)
  - /opt/lumen/config/geofunc.env (machine: primo)
  - /opt/lumen/specs/geofunc (machine: primo)
  - /opt/lumen/specs/geofunc/ (machine: primo)
  - /opt/lumen/specs/server.json (machine: primo)
  - /opt/lumen/tools/blender-5.0.1-linux-x64/ (machine: primo)
  - /opt/lumen/tools/geofunc-venv/ (machine: primo)
  - /opt/lumen/tools/lumen-gl-oracle (machine: primo)
paths_written:
  - /opt/lumen/config/lumen-policy.toml (machine: primo)
processes_services:
  - none named in the bundle text
sibling_skills:
  - ai-mcp-mcp-skill-over-mcp-async-drive-lumen-pipes (SK-0026)
  - ai-mcp-mcp-skill-over-mcp-async-drive-lumen-sprite-to-3d (SK-0027)
external_services:
  - none named in the bundle text

provenance:
  generated_from: bundle text (text-extracted)
  sources: SKILL.md
  date: 2026-12-20
  verification: pending batch spot-verification

provisioning:
  generated: 2026-12-20, skill-flakes tranche, from this map's binaries field
  rows:
    - binary: geofunc_probe
      provisioned_by: host
      note: estate /opt tool; flake output at its own refresh (N5)
    - binary: lumen
      provisioned_by: mcp-server
    - binary: lumen-factory
      provisioned_by: host
      note: estate /opt tool; flake output at its own refresh (N5)
