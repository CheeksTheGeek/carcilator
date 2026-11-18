# v10-sclus: a tier-S comb cluster plan (hot steps small, cold steps large): NEGATIVE, three variants all slower; opt-in only (`CARC_TIERS=1 CARC_TIER_SPLAN=1|2`)

Lane v10-sclus (2026-11-18), branch `lane/v10-sclus`, merged with main 8e306fb7 (v10-cover arm twins + lvi fix) before measuring.
Code: `tiers::splan_on/plan_hot/SPLAN_DEAD` and a branch in `stat.rs` next to the v8-xbody XLIVE path (`xlive_starts`, `activity_order`).

## What was built
Instead of a second plan with second dirty words and a mark translation on deopt, ONE plan made for tier S under `CARC_TIERS`: a step is *hot* when it reads or
writes an X-region variable (the recorded region; births are not known at plan time), hot steps get clusters of `CARC_XLIVE_STEPS` (4), cold ones of `CARC_XLIVE_DEAD` (32).
Tier G (start-up, deopts) then runs the same plan, only slower; this needs no new marks, no translation, the existing deopt rules stay exact. A separate G plan would
only pay off if G runs a lot, which it does not (Vortex saxpy: 1 entry, 0 deopts). Variants:
* `CARC_TIER_SPLAN=1`: reorder with `activity_order` (class = clock-reader + 2*hot).
* `CARC_TIER_SPLAN=2`: keep the schedule's order, cut where hot and cold meet.
* `=2` with `CARC_XLIVE_STEPS=12 CARC_XLIVE_DEAD=32`.

## Measurements (Vortex mini saxpy `+iterations=1`, twin build `CARC_TIER_HOT=twin`, hello-region `xres.vortex.txt`, CPU 9, 3 interleaved runs; stdout md5 identical, 633 X lines)
| build | cycles G | instr G | ic_fill_miss G | branch-miss G |
|---|---:|---:|---:|---:|
| twin, main plan (12 steps) | 33.0-34.1 (one session 34.2-36.6) | 69.86 | 0.40-0.50 | 0.21 |
| SPLAN=1 (reorder, 4/32) | 46.1-46.5 | 85.85 | 1.24-1.30 | 0.30 |
| SPLAN=2 (order kept, 4/32) | 37.0-37.2 | 76.00 | 0.50-0.60 | 0.23 |
| SPLAN=2, 12/32 | 37.2-39.4 | 75.07 | 0.57-0.65 | 0.22 |

## Why
* Reordering moves producers from their readers: fewer wires stay cluster locals (same finding as v8-cluster modes 1-3), +23 % instructions, 3x the i-cache fills.
* Without reordering, hot and cold steps interleave in the topological order, so the cold runs between hot steps are short; the cut gives MORE clusters, not fewer, and each
  extra cluster costs its dirty test, marks, compare and a mispredicted branch (+9 % instructions). Cluster runs were not profiled (`CARC_PROF_CL` per tier not run).
* The premise (cold clusters are cheaper when big) is also weak in the exact model: cold twins already fold their guards, so a cold cluster's cost is per-run overhead that
  v9-xclus found to be 1-2 % per lever.
Not tried: BlackParrot (Vortex was negative on every variant), the translation-based second plan (it cannot beat the single plan's cluster count, which is the same problem), a
cut that moves only cold steps (needs dependence-safe hoisting: the real lever left, a lane of its own).
Tests: `tests/tiers.rs` passed with `CARC_TIER_SPLAN=1` (7 passed); no new hand test (nothing default-on to protect; deopt-while-pending was not needed as no second plan exists).
