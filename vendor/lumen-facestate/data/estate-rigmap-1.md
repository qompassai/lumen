# estate-rigmap/1 — pose/hand rig contract (lumen bundle)

The consumer contract that drives rig targets from
`estate-faceparams/1` group channels (grill item 3 follow-on,
lumen leg). The mapping is **data**: the canonical instance is
`estate-rigmap-1.json` beside this file. Code interprets the
document; no part of the mapping lives in code.

This document is lumen's statement of the contract, in lumen's
tree. The contract itself is engine-agnostic — torogao carries
its own bundle of the same map data in its own tree, under the
engine-separation doctrine — and the two drives reconcile on
the takes of record. What differs per engine is only the
surface naming: the driven stream here is `lumen-rigdrive/1`,
the report `lumen-rigdrive-report/1`, and refusal codes carry
the `LM-RD-` prefix (torogao's carry `TG-RD-`).

## The document

- `format`: `"estate-rigmap/1"`.
- `landmark_space` / `rig_space`: prose statements of the two
  spaces. Landmark space is the MediaPipe normalised image space
  the groups carry (x right, y down, z depth, more negative =
  closer to the camera). Rig space is right-handed: x right,
  y up, z toward the viewer.
- `to_rig_matrix`: the 3×3 rotation carrying landmark-space
  vectors into rig space (canonical: `diag(1, -1, -1)`, a 180°
  rotation about x; determinant +1, handedness preserved).
- `root`: `{id, group, point, scale}` — the rig root position
  per frame: the endpoint `point` evaluated in landmark space,
  carried through `to_rig_matrix`, multiplied by `scale`.
- `bones`: the named target set. Each bone:
  `{id, group, from, to}` where `from`/`to` are endpoints — a
  landmark name of the bone's group, or `{"midpoint": [a, b]}`
  for the midpoint of two landmarks. A bone's **direction** is
  `to − from`; its driven rotation is the shortest-arc
  quaternion carrying the rest direction onto the frame
  direction (below). Bone ids are `{group}.{Name}`; pose bones
  are named for their distal landmark, with `pose.Spine` and
  `pose.Head` the two midpoint bones.
- `rest_landmarks`: the canonical rest pose, per group, as
  `[x, y, z]` per landmark in landmark space (pose: standing
  figure facing the camera, T-pose arms; hands: flat, palm to
  camera, fingers extended). A map must carry a rest position
  for every landmark of every group it uses.

## The drive (`lumen-rigdrive/1`)

Input: one `estate-faceparams/1` take (validated against the
format **as amended 2026-12-28**: pose X −1..3, Y −1..6,
Z −5..5 — the sanity envelope, not the falsified 0..1/−2..2;
hand ranges unchanged) plus one rigmap. Output: a JSONL stream
— a header line `{format, rigmap, root, targets}`, then one
line per driven frame `{i, t, root: [x, y, z], bones:
{id: [w, x, y, z]}}` — and a report document
(`lumen-rigdrive-report/1`).

Per frame, per bone: direction = `to − from` in landmark
space, carried through `to_rig_matrix`, normalised. Rotation =
shortest-arc quaternion from the bone's rest direction to the
frame direction: `q = [1 + d, a × b]` normalised for
`d = a · b`; at the antiparallel singularity (`d ≈ −1`) the
axis is `a × e` normalised, where `e` is the first of the rig
axes x, y, z minimising `|a · e|`. Quaternion sign is
canonicalised (w > 0, else the first nonzero of x, y, z
positive), so the drive is a pure function of the take and the
map: twin runs are byte-identical.

Refusals are named, never silent:

- A take declaring no groups, or with the pose group absent in
  every frame, refuses whole (`LM-RD-NO-GROUPS`).
- A frame whose pose group is absent is refused whole
  (`pose_group_absent`, aggregated in the report with its
  frame list) — no root, no rest-pose fill, no held frame.
- A bone whose group is absent in a frame, whose endpoint
  channel is absent, or whose direction is degenerate
  (zero-length) is refused for that frame by name
  (`group_absent` / `channel_absent` /
  `degenerate_bone_direction`, aggregated per bone).
- Channels with no rig target — the pose face landmarks, the
  pose hand-detail landmarks, and every visibility channel
  (the mapping consumes positions only) — are listed in the
  report's `undriven` census, each named with reason
  `no_rig_target`. Nothing is dropped silently.
- A take header declaring pre-amendment ranges is driven
  against the current spec, with the divergence named per
  group in the report (`header_declared_ranges_superseded`) —
  the takes of record predate the amendment.

Face (`p`) channels and gesture events are outside this
contract: the face set has its own consumers, and gestures are
a side channel, not a pose.
