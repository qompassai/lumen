# Bloch candidate — DeepPhase (PAE) vs atlas incumbent on estate cycles (D-1100 spike)

origin_lane: qompassai/sfw (methods evaluation; corpus was NTRanch-lane
Torogao motion clips, consumed as measurements only)
content_label: sfw

## Lesson (gate verdict)

Learned phase features (Starke's Periodic Autoencoder, run unmodified,
three configurations incl. the vendor's native 121 fr / 2.0 s window)
did NOT beat the animation-grammar atlas's deterministic instruments
(autocorrelation period, cross-correlation alignment,
profile-correlation similarity, per-channel peak signatures) on any
test over the estate's own cyclical motion — Torogao motion clips:
9 D-1 contact-loop clips (78 fr), 2 method loops, 2 × 3,600 fr tiled
long-form clips with planted C1 tempo / C2 spring-lag (+8 samples) /
C3 jitter, 6 × 900 fr arcs (period 225), 6 × 240 fr neutrals
(period 60). Incumbent: exact on period, full-cycle alignment (0.0
samples), retrieval (top-1 1.00 incl. 4-class T3b), per-channel peak
lag error 0.75 samples. PAE: at best ties (classification 1.00,
147-ch offsets 0.0), loses on offsets with root channels (0.24),
lag sensitivity (3.4× vs incumbent 12.1×; inverted at 150 ch),
retrieval (0.941), and cannot represent the 225-fr arc cycle at all
(0.267 Hz fundamental is below the 2 s window's 0.5 Hz FFT floor; no
channel locks, |ρ| ≤ 0.36 in any config). Verdict: REJECT
adopt-technique-cleanroom; park the dense phase-field idea behind a
named trigger (mocap-scale multi-action corpora or a per-frame
phase-field consumer).

## Transferable sub-lessons

- A spring follow-lag is not a time shift: every correlation/phase
  estimator underestimates it (xcorr-speed 5.75, xcorr-twist 3.75,
  FFT-phase 2.75 samples mean err) except the dominant-peak signature
  (0.75). Estimator ranking for lag measurement: peak > FFT phase >
  xcorr-twist > xcorr-speed. Applies to 2D puppet spring followers
  (Light Show breathing glow class) unchanged.
- Learned phase channels reshuffle when the input channel set changes
  (147 vs 150 ch lock different channels) — an instrument a gate
  cannot name is not a gate instrument.
- A PAE-class model is bound to one skeleton topology (estate's
  19-bone neutral skeleton is outside the 49-bone model entirely).
- Estate retargets preserve joint trajectories ~verbatim (cross-girl
  rotvec Δ ≈ 0.002 rad; D-1 same-role clips rotation-identical):
  cross-character retrieval/alignment tests on this corpus are
  near-duplicates by construction — design discriminators accordingly
  (planted offsets, per-channel lags, window starvation).
- Naive full-cycle tests saturate when all clips share one authored
  grid: the incumbent scored a perfect 0.0/1.00 on the brief's original
  tests; the discriminating tests had to target planted structure.

## Friction (process)

- AI4Animation clone via egress proxy crawls; codeload tarball is
  multi-GB (2.4 GB / 35 min, abandoned). Working route: git-trees API
  discovery + file-exact raw fetches at a pinned commit.
- A primo `nohup ... & echo launched` reports success even when the
  preceding tar extraction failed — verify payload presence before
  trusting a background launch (one training run was lost this way).
- Estate motion-clip inventory is not discoverable from goal notes;
  the torogao-models arcs/neutrals surfaced only via a slow
  workspace-wide grep.

evidence:
- ~/workspace/deepphase-spike-20261108/REPORT.md (§5 scoreboard, §6 verdict)
- ~/workspace/deepphase-spike-20261108/results/ (baseline_results.json,
  hard_deterministic.json, bprime_deterministic.json, pae_results*.json,
  p1b_root.json, t3b_retrieval.json, arc_neutral_periods.json,
  train_log_*.json)
- ~/workspace/deepphase-spike-20261108/prep/ (extraction + eval harnesses)
- vendor revision: AI4Animation @ 98aff6c87d73e4af0cbf50df2586f58532475662,
  hashes in logs/vendor-sha256.txt
