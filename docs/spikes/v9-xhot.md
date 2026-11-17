# v9-xhot: X-hot clusters in four-state form only -- the oracle wins a little (BP -2 %, Vortex -5 %), every static selector loses (nothing default-on)

Base b047c61b, LRM default, fixtures from `tools/bench/v9hot/gen.py` (BP1x1 cmark `+init_mem=prog.mem +iterations=2`, Vortex mini saxpy `+iterations=1`), `perf stat` on CPU 7
(CPU 23 idle), interleaved base/variant, 5 runs each, min / median cycles:u. stdout md5 equal to base for BP and Vortex oracle builds. Scratch `/mnt/ssd/carc-lanes/v9-xhot`.

## Mechanism (opt-in, generation time, measurement; default output unchanged)

* `CARC_XHOT=<prefix>` (+ `CARC_XHOT_MIN` percent, default 50; `CARC_XHOT_RUNS`, default 1000): `<prefix>.counts` of a `CARC_PROF_CL=<prefix>` build of the same design
  (same clustering). A guarded cluster whose slow sequence (`dc<N>_x`) ran in >= MIN % of its runs is emitted as the slow call only: no guard, no fast branch, no fast copy
  (`hot::xhot_clusters`, `stat.rs` at the `xl`/`xh` guard emission). The slow sequence is the four-state reference semantics, so it is exact for any state.
  Trap: the plan is made twice on BP/Vortex (first plan fails on "a unit of a child instance runs dynamically", 1781 / 1340 clusters, final 1620 / 1224); a cluster-count
  mismatch skips the profile for the discarded plan.
* `CARC_XHOT_DEPTH=<k>`: static selector, a guarded cluster whose nearest guard variable is within k unit hops of an X source (`xf_depth`, the BFS behind v9-xfgate2's
  `xf_taint`, now with the distance) is emitted slow-only. `CARC_XHOT_SEL_LOG=1` prints `XHOTSEL <ncl> <cluster> <depth> <vars> <tests>`.

## 1. Oracle (profile): wins, modestly

| design | variant | slow-only clusters | cycles min / med G | instr G | ic_fill_miss G |
|---|---|---:|---:|---:|---:|
| BP1x1 cmark 2 it | base | 0 | 42.15 / 42.47 | 84.12 | 1.10 |
| | oracle >= 50 % slow | 205 of 1620 | 41.64 / 41.87 (-2.2 % / -2.1 %) | 83.51 | 1.01-1.08 |
| | oracle >= 20 % slow | 210 of 1620 | 41.36 / 41.80 (-1.9 % / -1.6 %) | 83.55 | ~1.04 |
| Vortex saxpy 1 it | base | 0 | 58.21 / 58.38 | 104.93 | 2.18 |
| | oracle >= 50 % | 156 of 1224 | 55.67 / 57.30 (-4.4 % / -1.9 %) | 106.04 | 1.90 |
| | oracle >= 20 % | 157 of 1224 | 55.35 / 55.5 (-4.9 % / -4.9 %) | 106.04 | 1.81 |

The two worst fetch-bound designs lose their beyond-L2 fills by 8-17 % but the cycle win is 2-5 %: far from the 2x of two-state (BP 22.7 G, Vortex 21.5 G cycles).
Hot clusters are a small part of the executed bytes; the rest of the slow path (`shs`, `u_s` of units outside hot clusters, `xflip`, the crun/cra arms) is untouched.

## 2. Static selector: both depths lose

Prediction quality (BP, slow runs per hop distance of the nearest guard variable from an X source; `hot20` = clusters slow in >= 20 % of >= 1000 runs):
depth 0: 350 clusters, 97 hot; depth 1: 110 / 33; depth 2: 175 / 30; depth 3: 189 / 20; 4..: <= 6 each. Vortex: depth 0: 101 / 39; depth 1: 165 / 59. So the depth is a
real signal but precision at depth <= 1 is only 28 % (BP) / 38 % (Vortex).

| selector | BP cycles min / med G (base 42.5 / 42.6) | BP instr | Vortex cycles min / med G (base 58.7 / 58.8) |
|---|---:|---:|---:|
| depth <= 1 | **67.8 / 68.1 (+59 %)** | 94.2 | 60.9 / 61.4 (+3.8 %) |
| depth 0 (base 42.0 / 42.4; Vortex base 58.1 / 59.0) | **67.9 / 68.1 (+62 %)** | 93.0 | 58.9 / 59.5 (+1.4 %) |

A cluster forced slow-only that is mostly X-free pays the whole slow sequence (plane snapshots, compares, call frame) for nothing; on BP that is +62 % cycles for +10 %
instructions (branch mispredicts and the store-forwarding stalls of the compare reloads, not instruction count). The oracle's win depends on picking only clusters that
really are slow in most runs, which no static X-reach metric tried here does; a selector that is right ~30 % of the time is a large net loss.

## 3. Verdict / what is left

Stopped after the brief's three experiments (oracle positive but small, two static selectors strongly negative). Nothing is default-on; the knobs are opt-in measurement.
A selector worth trying next must predict the *run-time* slow rate, not X reach: e.g. clusters whose guard variable is written by a unit that always stores a constant with X bits
(`'x` default of a mux arm) or the read-data of an array never fully written -- sources that stay X for the whole run, not transient ones. The oracle ceiling (BP -2 %,
Vortex -5 %) bounds the gain; v9-bpfoot's fills follow the whole hot sweep, so a selector must also be paired with a smaller slow-path shape to reach the two-state footprint.
