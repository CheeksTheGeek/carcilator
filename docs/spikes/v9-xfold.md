# v9-xfold: non-pure DPI in static comb units, and why the constant-X fold moves OpenPiton's clusters

Base 8fa4a6b1 (= lane/v9-heldwk). Counts are `instructions:u` / `branch-misses:u`, `perf stat` on one pinned CPU.

## 1. Part 1: non-pure DPI in a static comb unit

### The gap named in v9-heldwk does not exist on this base

`carc_analyze::footprint` has set `flags.side_effects` for every `Op::Dpi` and for every `Op::DpiCall` of an import that is not `pure` (or is `context`) since 7c8f871d, and `build.rs` turns that into
`DynReason::SideEffectsInComb` for a comb-like unit; the call goes through a function summary too (`fp.flags.merge`). So such a unit was never static. Reducer
`crates/carcilator/tests/dpi_comb_counter.rs` (C side `np++` / `np += 100000` in static counters, read back by a DPI getter): a plain import in `always @*`, a `context` import, a `pure` import, a call through an
`automatic` function, a continuous assignment, and an unpacked-array element that only held-value stores (`t[1] <= t[1]`) touch, all next to a two-unit comb cluster that changes every clock (the cluster that used to re-run
its members). Native equals the interpreter (`calls 100004`: one call per value change, never per clock), two- and four-state. `CARC_NO_DPI_SIDEFX=1` (new off switch in the footprint: every import is `pure`) must go red: the old
rule runs the non-pure units with their cluster, `calls 10100404`.

### A real bug the reducer found (fixed)

An SV function that calls a non-`pure` DPI import, called from event-driven code with typed arguments, was emitted into the `pf::` module (functions that name no model state, `fast::pure_function`) with a call of
`dpis<i>`, a wrapper that only exists for static units: `error[E0425]: cannot find function dpis0`, a rustc failure of the whole model. `Fast::emit_dpi` now refuses inside `pure_state` ("DPI call in a function emitted for
typed event-driven calls"), so the call goes through the kernel's own DPI path.

## 2. Part 2: the OpenPiton regression of the constant-X fold

### Reproduced, and what it is not

OpenPiton 1x1 dhry `+iterations=60`, `CARC_PROF_CL` builds (cluster-run counters; the same instrumentation in every row), stdout identical:

| variant | instructions:u | branch-misses |
|---|---:|---:|
| `CARC_NO_XCONST=1` | 6.0581 G | 23.59 M |
| default (1 130 constants) | **6.2054 G (+2.4 %)** | 22.81 M |
| `CARC_XCONST_KEEP_READS=1` (no X literal in a reader) | 6.1947 G | 22.84 M |
| ghost: removed processes stay as empty processes (keeps the step positions) | 6.2778 G | 22.85 M |

* **Not the X literals.** KEEP_READS recovers 11 M of 147 M. The literals do cost something: 34 more clusters lose their guarded fast branch (`unit .. has only a four-state body`: 130 against 96, `fast.rs` `xbirth("constant with
  X or Z bits")` leaves a unit with no fast body), but the same count with KEEP_READS is 96 = the old build.
* **Not the position of the removed steps.** Keeping them as empty processes is worse, not better (the ghosts are steps with no reads: they change the activity classes and add 47 steps).
* **Not a generic boundary shift.** The old build with `CARC_CLUSTER=11` / `13` (every window boundary moves): 5.9715 G / 5.9532 G (12: 5.9731 G), +-0.3 %.
* **Not additive.** Folding only the first 565 constants (ordinal in design order): 5.9712 G (= old); only the last 565: **5.8869 G (-1.4 %)**; all 1 130: 6.1223 G (+2.5 %, unprofiled). The effect is an interaction, not a property of
  any constant.
* **The unit work really moves.** `CARC_XSPEC_STATS=1 CARC_RT_STATS=1 CARC_XSPEC_ALL=1` unit counters of the two builds: old 19.46 M fast + 7.08 M four-state runs, new 22.23 M + 6.39 M (more fast runs, fewer slow ones). With the final plan's
  cluster-to-unit map (labels `'u<id>:` in `dc<N>`, names from `CARC_XSPEC_STATS=2` generation) the clusters that gained the most are in the late part of the order (`dw27`, `dw28`, `dw30` = clusters 1728-1855, 1920-1983, the
  words whose samples grow): e.g. new cluster 1979 holds the `l2.pipe2` units `smc_wr_en_p2`, `l2_load_64B_S2`, `stall_load_S2`, `active_S2`, ... which were in old clusters 1608/1609/1980 (11 174 / 17 601 / 15 416 runs) and now run
  together 40 393 times, because a unit of a hotter group was ordered next to them.

### Mechanism (as far as it could be pinned down)

`fuse::activity_order` is a greedy list scheduler over the topological order ("a cluster is started by the ready step that comes first in the original order and filled with ready steps of its class, the nearest class when none is
ready"). What the fold changes is tiny (63 writes, 131 reads, 47 processes of 26 k units) but it removes dependence edges and steps, which changes the ready front, and the greedy fill then re-draws the *tail* of the order. Whether the new
co-membership is better or worse is a lottery with a spread of about +-2 % on OpenPiton (-1.4 %, 0 %, +2.5 % for the two halves and the whole), larger than the +-0.3 % of moving every window boundary: the damage is
**who shares a cluster with a hot step**, not where the cuts fall. The same lottery explains v9-xconst's E902 +1.0 % / EL2 +2.1 % for K facts and EL2 -1.9 % for the F facts: the X-cone removal itself is a sure gain (probe -29 %), the partition
re-draw adds noise of either sign.

### Not done, and why

No fold-side change makes the re-draw harmless: keeping the old step positions (ghost) is worse, keeping the reads (KEEP_READS) is neutral, and a rule that picks which constants to fold would be curve fitting on the lottery. The fix
that removes the variance is in the clustering, not the fold: make `activity_order` (or the hot/cold choice of `hot.rs`) use wake rates that do not depend on the exact ready front (a profile, `CARC_PGO`, or a static estimate), so that
a hot step is never ordered next to a cold group by accident; that is its own lane (v8-wake2/v9-bp2s tried class heuristics without a profile). K facts therefore stay off (`CARC_XCONST_K=1`): the fix they need is not available.
The fold stays default-on: sure gain on X cones, neutral-in-expectation on the partition, `CARC_NO_XCONST=1` is the switch for a design where the lottery goes the wrong way (OpenPiton 1x1: -2.4 %).
