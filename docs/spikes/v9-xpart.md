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
