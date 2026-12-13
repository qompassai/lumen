# Two-body contact model lessons (pax, D-847 Stage 1, 2026-11-03)

origin_lane: qompass
content_label: sfw

Four measured lessons from building lumen-rig-core's two-body
contact solver (branch `pax/lumen-twobody-stage1` @ `368a4a1`,
evidence: `~/workspace/lumen-twobody-20261103/TWOBODY-REPORT.md`,
`TWOBODY-CRITERIA.md`, `verdict-pack/`; reads SHA-256
cb29363befa1c9871d9d1043adb0420644025eaf7859b88d29440a9d888b034b):

1. **Alternating translation/rotation contact solves stall at
   distance.** Solving a two-hand grasp by alternating a
   translation pass and a rotation pass about the rig origin
   converged at ratio ~1 − (contact separation / pivot
   lever)² per sweep — 7.2 → 1.06 units over 8 sweeps with
   the contacts 110 units from the pivot and 13.3 apart —
   because rotation about a distant pivot is nearly a
   translation, so the two passes fight. A centroid
   (Kabsch) rigid-fit step — rotate about the driven
   endpoints' own centroid, then translate centroid to
   centroid — solves a rigid-consistent contact set exactly
   in one step at any pivot distance. Final scene slip:
   2.94e-7 units (the f32 keyframe floor).

2. **A contact offset's frame decides whether the contact is
   rigid.** Offset in scene axes: targets' separation drifts
   as the driver rotates — constant 0.585-unit hold slip no
   solver step could remove. Offset in the b endpoint's
   model axes: the point slides when the endpoint's own
   deformer chain deforms — 0.060-unit residual. Offset in
   the endpoint's *deformed* frame (rotated by the chain's
   accumulated rotation) is the rigid one: slip fell to the
   2.94e-7 floor everywhere.

3. **Never probe a contact endpoint for penetration.** A
   healthy grasp places the endpoint at/inside the grasped
   surface by design (grip offset), so a probe there reads
   the authored grip as a violation and the separation pass
   then fights the contact solve every frame (residual slip
   ~1.06 with probes on endpoints vs 2.94e-7 without).
   Probes belong on non-contact body points; contact-surface
   state is the contact's own slip read.

4. **Root dips must be IK-paired or the feet sink.** A
   placement-track crouch translates the whole rig: the
   pelvis dip read was perfect (2.2 units) while the feet
   sat 2.17 units *below* the ground line. Pairing the dip
   with hip +θ / knee −θ leg keys (θ ≈ 17.25° for a
   2.2-unit dip) keeps both foot bottom corners on the
   ground line through the crouch. Root trajectories alone
   do not prove a weight transfer is grounded; read the
   feet too.
