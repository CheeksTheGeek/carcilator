# v9-xpart: static X-exposure cluster split (negative: the profile oracle itself loses on Servant, handed back early)

Base d45d6b72. Servant qerv dhry `+iterations=1500`, LRM default, CPU 7 (23 idle), interleaved base/new, instructions exact.
Oracle = the existing profile split (`CARC_XLIVE`, `fuse::xlive_profile`): profiling build `CARC_XSPEC_STATS=1`, run with
`CARC_RT_STATS=1 CARC_XSPEC_ALL=1 +iterations=300`, `tools/xlive_profile.py`, rebuild with `CARC_XLIVE=<file>`. 108 units profiled, 40 of 173
steps live. A profile is perfect knowledge of which units run their four-state body, so it bounds any static X-exposure rule
(a static rule can only mark a subset/superset of these units) that only changes the clustering.

| build (live steps / dead steps) | clusters | instructions | cycles min / med | branch misses |
|---|---:|---:|---:|---:|
| base (12 everywhere) | 16 | 156.23 G | 48.00 / 48.15 G | 0.067 G |
| oracle 4 / 16 (default of the mode) | 24 | 164.42 G | 52.00 / 52.14 G (+8.3 %) | 0.088 G |
| oracle 8 / 12 | | 162.96 G | 51.57 / 51.70 G (+7.4 %) | 0.087 G |
| oracle 12 / 24 | | 169.14 G | 52.49 / 52.58 G (+9.3 %) | 0.078 G |
| oracle 2 / 12 | | 156.37 G | 51.04 / 51.10 G (+6.3 %) | 0.091 G |

(first pair: base 48.36 G vs oracle 4/16 52.00 G; second set above, 3 runs each.)

## Result
Every perfect-knowledge split is 6-9 % **slower** in cycles than the 12-step uniform clustering on Servant, with more branch misses
(0.067 -> 0.078-0.091 G): the units whose four-state body runs are spread through the schedule and the activity reorder
(`activity_order` with the live bit added to the class) that is needed to gather them costs more than the saved slow runs
(consistent with v9-xclus: cluster size is not the lever on Servant; 6 steps gives -2 % instructions, 32 steps +7 %). The profile split
was an EL2-only win (v8-xbody: -5.5 % cycles on EL2, "does not help E902"). A static X-exposure marker cannot beat its own oracle, so
no static marking was implemented, nothing was made default-on, and no code was changed. BlackParrot 1x1 oracle was not built (a
full BP build is tens of minutes and the Servant result, the lane's fixture, is already negative at every cap).

Recommendation: leave `XCLUSTER_STEPS=12`; the Servant four-state gap is in the clocked arms / NBA shadows (v9-xarm) and the X traffic
itself (v9-xdom), not the cluster partition.

# v9-xpart2: cluster size by X exposure on EH1 and BlackParrot (negative: no static rule exists, nothing landed)

Base 3bfb7f3c, CPU 7 (CPUs 4-7,20-23 shared with the lane's own builds, never measured while one ran, except where noted), instructions exact, cycles min of >= 3 (BP: 6-9 runs).
`CARC_CLUSTER=n` below always with `CARC_MINCUT=1` (nominal size n, the cut by the cost model); base = LRM default (12).

## 1. Oracles and uniform sizes

| design / test | base 12 | 32 | 24 | oracle live 4 / dead 32 | oracle live 12 / dead 32 | other |
|---|---:|---:|---:|---:|---:|---|
| EH1 dhry 3000 it, cycles (instr 71.3 G base, 78.0 G at 32) | 25.91 G | **24.23 G (-6.5 %)** | 25.00 G (-3.5 %) | 26.25 G (+1.3 %) | 25.96 G (+0.2 %) | |
| EL2 dhry, cycles (instr 25.66 G / 28.17 G at 32) | 8.71 G | 9.23 G (+6 %) | | | | |
| E902 cmark, cycles (instr 14.78 G / 17.10 G at 32) | 5.27 G | 5.96 G (+13 %) | | | | |
| BlackParrot 1x1 cmark, cycles (instr 424.3 G / 555.8 G at 32) | ~226 G | 315 G (+39 %) | | | | 8: instr 399.0 G (-6 %), cycles 221-227 G |
| Servant qerv dhry (v9-xpart, fourstate-gap) | 48.1 G | 51.7 G (+7 %) | | oracle +6..9 % | | 6: 49.2 G |

(EH1 oracle: `CARC_XSPEC_STATS=1` profile build, `CARC_RT_STATS=1 CARC_XSPEC_ALL=1 +iterations=300`, `tools/xlive_profile.py` -> 43 units with >= 1000 four-state runs, rebuild with `CARC_XLIVE` + `CARC_XLIVE_STEPS/DEAD`.)

**The perfect-knowledge X split does not reproduce the EH1 win**: with exactly the live units gathered into small clusters and everything else at 32, EH1 is as slow as the base (26.0-26.3 G against 24.2 G for plain 32). The win is a property of uniform large clusters (fewer dirty tests and branch misses: 0.10 G -> 0.03 G), not of separating X-exposed units, so no static X-exposure partition (a subset or superset of the profile's marking) can beat plain 32 on EH1, and per-region sizing by X exposure is closed by the oracle.

## 2. A per-design size

Slow-run share of the cluster runs at the default (`CARC_XCL_STATS=1`, `CARC_RT_STATS=1`): EH1 2.2 % (1055 clusters), E902 6.2 % (844), EL2 7.7 % (1199), BP 1x1 ~11 %, Servant 52 %. The preferred size falls as the share rises (EH1 32, E902/EL2/Servant 12, BP lower), because the slow runs are about the same number at either size (E902: 9.2 M at 12 and 9.3 M at 32) and each costs `size` units' four-state bodies; the fast runs halve. But the share is a dynamic quantity, and the static features do not order the designs the same way:
* X sources named by the firing keys (`XCLVAR`/`fired_total`): EH1 and EL2 are the same list (I-cache `wb_dout`, ICCM read data, `ICCM_ECC_CHECK.ecc_decode.*`: RAM read data of never-written RAM) yet want opposite sizes (EH1 -6.5 %, EL2 +6 % at 32). E902's are unreset debug-unit flops (`x_cr_had_top.regs_bkpta_base`, `had_idu_wbbr_data`, the JTAG shifter), not RAM reads at all. A RAM-read / array / undriven-net seed cannot tell EH1 from EL2 and misses E902.
* Units without a fast body (X/Z constants, four-state-result sysfns: `has no fast body`): BP 1555 of ~24 k (6 %), EH1 85 (0.3 %), E902 56 (0.4 %), EL2 20 (0.1 %), Servant below the threshold. Only BP stands out, and for BP the smaller size is the wrong direction for the brief (large clusters lose 39 % there).

One rule was implemented and measured: "at least 2 % of the units have no fast body -> 8 steps" (a counter in the unit emitter, `CARC_NO_XSIZE=1` off). It fired on BP only (instructions 424.3 -> 399.0 G, equal to `CARC_CLUSTER=8`; EH1, EL2, E902, Servant instructions byte-for-byte unchanged: 71.275, 25.658, 14.780, 156.226 G). Cycles on BP: base 225.0 / 225.9 / 226.2 / 228.2 / 239.4 / 244.0 G, new 222.2 / 223.5 / 230.4 / 237.8 / 239.7 / 240.9 G: BP's run-to-run spread (5-8 %, bimodal) is larger than the effect (min -1.3 %, median +2 %), branch misses +10 %. Not a measurable win, so reverted (nothing is default-on, no code kept).

## Result and what remains
* No static rule found: the profile oracle (perfect X knowledge) cannot beat uniform 32 on EH1, and the EH1 gain is not an X effect; the static X features (RAM-read seeds, no-fast-body share) do not separate EH1 (wants 32) from EL2 / E902 (want 12); BP's cycle gain at 8 is inside its noise.
* The per-design optimum exists (EH1 32: -6.5 % cycles, 118.0 -> 129.1 G instructions, 0.17 -> 0.04 G branch misses) but only a dynamic quantity (the slow-run share) predicts it. If the integrator wants it, it is a per-design bench setting (`CARC_CLUSTER=32 CARC_MINCUT=1` for VeeR-EH1 only), not a generator rule; or a profile hook of the same kind as `CARC_XLIVE` that picks the size from the measured slow-run share (< ~3 % -> 32).
* xspec/`CARC_XB_CHECK`, fmt, clippy not run: no code changed (the lane's only commit is reverted).
