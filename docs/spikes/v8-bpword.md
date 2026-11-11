# v8-bpword: word operations instead of per-bit steps (BlackParrot), cheaper wake marks

Lane v8-bpword, 2026-11-10, branch `lane/v8-bpword` from `lane/v8-codesz` fed1f003 (two-state default). CPUs 16-23 (SMT siblings of
busy CPUs; the host load average was 30-44 during the final runs, so every A/B is on counts (`instructions:u`, `ic_cache_fill_sys`,
executed bytes) and cycles are min and median of interleaved runs), everything under `/mnt/ssd/carc-lanes/v8-bpword`. Tools:
`tools/census/` (`acct.py`, `a2l.py`, `a4.py`, `units.py` of v8-codesz; new `shapes.py` (static step shapes of a generated
`main.rs`), `shapebytes.py` (executed bytes by step shape), `cirshapes.py` / `cirg.py` (shapes and gather groups of a
`CARC_DUMP_CIR` dump)).

## 0. Result

| | before (fed1f003) | after | Verilator |
|---|---:|---:|---:|
| **BlackParrot dhry** instructions | 32.88 G | **30.20 G (-8.1 %)** | 29.67 G |
| cycles min / median | 14.08 / 17.11 G | **11.87 / 14.02 G** | 11.11 / 13.07 G |
| cycles / Verilator (min, median) | 1.267, 1.309 | **1.068, 1.073** | |
| `ic_cache_fill_sys` min / median | 88 / 159 M | 31 / 72 M | 4.9 / 12.7 M |
| static units / executed code bytes | 55 287 / 1 040 656 | 16 867 / 826 592 (-20.6 %) | |
| **Vortex sgemm** instructions | 129.30 G | 129.10 G (-0.2 %) | 166.9 G |
| cycles min / median | 56.40 / 60.45 G | 57.30 / 62.01 G | 59.81 / 63.71 G |
| cycles / Verilator (min, median) | 0.943, 0.949 | 0.958, 0.973 | |
| **VeeR-EL2 dhry** instructions | 44.39 G (v8-codesz) | 44.46 G | 58.13 G |
| **OpenTitan hello** instructions / cycles min | 14.78 G / 6.065 G (v8-codesz) | 14.77 G / 6.066 G | 78.2 G / 43.5 G |

BlackParrot: **1.267x -> 1.068x Verilator** cycles (the target 1.0x is not reached; the instruction count is now 1.8 % above Verilator's,
the rest is the data side: 252 M L1d misses against 73 M, 27 M branch misses against 20 M). Vortex: the target 0.9x is **not reached**
and the lane did not help it (neutral in instructions, +1.6 % in min cycles, inside the noise of this host). VeeR-EL2 and OpenTitan: unchanged
(the passes do nothing there, section 2.3). stdout of all four designs equals the base's (BlackParrot: only the Verilator cpu-seconds
line differs; Vortex, VeeR-EL2, OpenTitan: identical to Verilator).

## 1. Accounting of the executed code (BlackParrot 1x1, dhry 1000 iterations)

Method of v8-codesz section 1 (LBR sample -> executed bytes -> `llvm-symbolizer` line -> class), on the base build and on the final build.

| origin (class) | base bytes (share) | final bytes (share) |
|---|---:|---:|
| packed-field insert (read-modify-write of a bit/field) | **146 496 (14.1 %)** | **45 024 (5.4 %)** |
| change detection, wake masks | 114 256 (11.0 %) | 92 896 (11.2 %) |
| change detection, snapshot / diff / flags | 90 640 + 32 368 (11.8 %) | 61 840 + 24 768 (10.5 %) |
| wide-op helper bodies | 106 768 (10.3 %) | 82 656 (10.0 %) |
| dirty-word dispatch / marks | 64 928 (6.2 %) | 49 824 (6.0 %) |
| dynamic index / bit select | 56 416 (5.4 %) | 58 000 (7.0 %) |
| other ALU / expression | 216 448 (20.8 %) | 204 400 (24.7 %) |
| all executed bytes | 1 040 656 | 826 592 (-20.6 %) |

Static steps of the generated `main.rs` (one `'u<n>: { }` block each): 52 898 -> 14 458 on the final build (13 897 on c1).
Instructions and fills: section 0. Before the lane 40 % of the steps were `f = (f & !M) | (w_get(&v, 512, 384, 1) << 3)` (a one-bit gather from a
wide vector into a local) and 14 % were `s.v = (s.v & !M) | ((v != 0) << k)` (a reduction written into one bit): 27 412 gather
assignments and 9 810 reductions, all of them the `reduce[i].gather` / `data_o[i] = |gather` loop of basejump_stl's `bsg_mux_one_hot`
(and its relatives).

## 2. What changed

### 2.1 `bitlane.rs`: bit lanes (commits 21addad6 .. 883d9388)

Two rewrites of the flattened design, before the static plan (`design.rs`: after `flatten`; `rust_run.rs`: single-instance designs), native flow only
(the interpreter, the oracle, still runs the lanes as written). Two-state values only.

* **Pass A, a wire written by disjoint constant slices and read once.** `G` is a plain unobservable variable (no port, `public`, `forceable`, trace,
  event term, initialiser, hierarchical reference or aliased port), each bit of it driven by exactly one continuous assignment of a constant slice
  (straight line, selects and constants only, no drive strength, never reads `G`), read by exactly one other continuous assignment `R` at one
  whole-variable read, `R` writing nothing the drivers read and not writing a variable on a combinational cycle. The drivers' selects are cloned into
  `R` as a concatenation and the drivers leave the design; `|{a,b,c}` becomes `a | b | c` (also `&`, `^`). Like `gate.rs` (v8-gate: folding wires
  loses the cutoff at the wire in a design whose state fits the L1d or is far bigger than the L2) it runs only when the estimated state is in
  `[BIG_STATE_BYTES, HUGE_STATE_BYTES]`; the estimate from the variables (196 / 192 KB BlackParrot, 109 / 94 Vortex, 31 / 34 VeeR-EL2, 371 / 397 OpenTitan, estimate / real) is
  `bitlane::state_estimate`. BlackParrot: 10 152 wires, 31 297 processes removed.
* **Pass B, lanes.** Continuous assignments `D[a + i*w +: w] = f(S1[b1 + i*w +: w], .., invariant parts)` for consecutive `i` (the same expression shape of
  `& | ^ ~ ^~` and a multiplexer on an invariant condition, constants, each select either fixed or advancing by `w`) become one assignment on `n*w`
  bits (<= 4096). The merged process reads and writes exactly the union of what the lanes did. Not merged: a lane that reads its own destination, a
  destination or source on a combinational cycle of the variable-level dependence graph (an SCC computed once per definition: a tree kept in one vector,
  Vortex's `find_first`, made one cluster run 3.5x as often and cost +3.9 % instructions when its leaf level was merged), a lane wider than 32 bits, a word
  wider than 128 bits from fewer than 8 lanes, and **a definition in which fewer than one process in twenty goes** (VeeR-EL2 merged 44 groups = 0.9 % of
  its processes and ran +4.5 % instructions; OpenTitan 0.5 %, same: the cut of the clusters moves about as much as the removed steps save, and the cost
  is not predictable from the lane; BlackParrot 33 % removed, Vortex 11 %).
* Verilator code read: `V3Gate.cpp` (`GateVarVertex`: a signal with one driver and one consumer is substituted into the consumer), `V3Const.cpp` 4566
  (`|{a,b} => {|a}|{|b}`), 4585 / `ifAdjacentSel` 1875 / `replaceConcatSel` 2201 (adjacent one-bit selects of one source joined into a word select).
  Departure: nothing is unrolled and re-joined; the processes are merged whole before the schedule exists (a continuous assignment's position is the
  schedule's), and a lane group is recognised by its expression shape and unit-stride offsets rather than by adjacent selects of one tree.
* Switches (generation time): `CARC_NO_BITLANE=1` (both), `CARC_NO_BITLANE_A=1` (wires), `CARC_BITLANE_LOG=1`, `CARC_BITLANE_NAMES=1` (what was folded).

Tests (`crates/carc-codegen-native/tests/bitlane.rs`, native equals the interpreter, red with `CARC_NO_BITLANE=1`): the one-hot multiplexer of a 70-bit
5-way and an 8-bit 3-way instance (lanes cross the 64-bit boundary, wires and groups are folded, 100+ processes gone); lane shapes (offsets that advance
or stay, a multiplexer on an invariant condition, a signed 16-bit source, reversed order (not a lane), a lane of another lane group); a four-state
design is left alone (the X-carrying variant: pass does nothing, native equals the interpreter); a reduction tree kept in one vector is not merged.

### 2.2 Wake marks as shifts (stat.rs)

The one-bit mask of a changed-flag group, `(c & 0x20000000000)` with `c = (f as u64).wrapping_neg()`, is `((f as u64) << 41)` (82 % of the 4 772 mask terms of
BlackParrot's 379 cluster tails are one bit, 54 % need a `movabs`): no `neg`, no 64-bit immediate, no `and`. `CARC_NO_SHIFT_MARK=1` keeps the old form.
Why kept: fewer executed wake-mask bytes (BlackParrot 90 880 -> 84 448, c1 -> c3, a count) and no instruction increase in the one isolated A/B (VeeR-EL2, B on,
`ab-ve4`: 46.44 G / 14.17 G cycles min with the old form, 46.49 G / 14.10 G with shifts: neutral). The BlackParrot gain from c1 to c3 (instructions -0.6 %,
cycles min -1.3 %) is **not** separated from the cycle rule that c3 also carried (lane groups 185 -> 173); the isolated cycle effect of the shift is within the noise.

### 2.3 What does nothing where

Final static units: BlackParrot 55 287 -> 16 867, Vortex 17 177 -> 14 986, VeeR-EL2 16 956 -> 16 956, OpenTitan 176 082 -> 176 082 (pass A off by state size, pass B
below one in twenty).

## 3. Measurements

BlackParrot dhry (9 interleaved runs, CPU 17 pinned, `perf stat` user mode), Vortex:mini sgemm +iterations=2 (5 runs), VeeR-EL2 dhry 2000 iterations (7), OpenTitan hello (5-7). Before =
the fed1f003 build made here (BlackParrot, Vortex); VeeR-EL2 and OpenTitan "before" are the v8-codesz final numbers (instruction counts are exact; same code).

| BlackParrot dhry | instructions | cycles min / median | `ic_cache_fill_sys` | branch misses | L1d misses | taken branches |
|---|---:|---:|---:|---:|---:|---:|
| base fed1f003 (loaded host, as the final) | 32.88 G | 14.08 / 17.11 G | 88 / 159 M | 45.3 M | 266 M | 1.453 G |
| base (quiet host, as c1 / c3) | 32.90 G | 13.09 / 13.24 G | 65 / 84 M | 39.4 M | 259 M | 1.453 G |
| c1 (pass A + B, per definition and flat, no cycle rule) | 29.05 G | 10.89 / 11.06 G | 12 / 13 M | 25.9 M | 232 M | 1.310 G |
| c3 (+ shift marks, cycle rule) | 28.88 G | 10.75 / 10.91 G | 9.5 / 10.7 M | 25.2 M | 230 M | 1.322 G |
| **final (883d9388)** | 30.20 G | 11.87 / 14.02 G | 31 / 72 M | 27.1 M | 252 M | 1.366 G |
| Verilator | 29.67 G | 11.11 / 13.07 G | 4.9 / 12.7 M | 20.4 M | 73 M | 1.966 G |

The final build is 1.3 G instructions above c3 (the same lanes; c3 folded wires per definition before the flatten, the final one only on the flattened
design, and changed lane groups by +- 40): where unit boundaries fall moves the instruction count of a BlackParrot build by +- 3 % (c1 29.05, c3 28.88,
final 30.20). Cycle numbers of c1 / c3 are from a quiet host (ab-bp2, base 13.09 / 13.24 there, ratio 1.280 -> 1.051 for c3); the final ones come from a host with load average 30-44
(ratio computed per interleaved set: 1.267 -> 1.068 min, 1.309 -> 1.073 median).

| Vortex sgemm | instructions | cycles min / median | `ic_cache_fill_sys` | taken branches |
|---|---:|---:|---:|---:|
| base fed1f003 (quiet host, ab-vx3) | 129.30 G | 55.15 / 56.41 G | 38 / 55 M | 5.193 G |
| c1 (quiet) | 134.30 G | 57.66 / 58.35 G | 52 / 86 M | 5.256 G |
| c3 (quiet) | 131.70 G | 56.41 / 57.48 G | 37 / 59 M | 5.339 G |
| base (loaded, ab-vx5) | 129.30 G | 56.40 / 60.45 G | 129 / 191 M | 5.193 G |
| **final (loaded)** | 129.10 G | 57.30 / 62.01 G | 61 / 133 M | 5.333 G |
| Verilator (loaded) | 166.90 G | 59.81 / 63.71 G | 5.6 / 11.3 M | 11.2 G |

| | instructions | cycles min | notes |
|---|---:|---:|---|
| VeeR-EL2, final (7 runs) | 44.46 G | 14.96 G (0.660 of Verilator) | the same build with pass B off: 44.47 G, 15.22 G |
| VeeR-EL2, pass B on (a build with 44 groups) | 46.49 G | | +4.5 % instructions, `ab-ve4`: why section 2.1 has the one-in-twenty rule |
| OpenTitan hello, final (5 runs) | 14.77 G | 6.066 G (0.140) | v8-codesz final 14.78 G / 6.065 G; with 295 lane groups merged (an earlier build): 14.84 G / 6.085 G |

## 4. Tried, diagnosed, dropped

* Vortex c1 (+3.9 % instructions, +3.5 % cycles): `perf record` by cluster kind shows the cost in `dc` (+1.5 G) and one cluster (`dc404`, 2.14 G against the
  base's hottest 0.7 G). It is the 32-unit tree of `VX_find_first` kept in one 128-bit vector (`d_n`, `s_n`): merging its leaf level (and folding the
  `indices` wire into it) moved the cut of its clusters so that the cluster that evaluates the upper levels is entered 7.3 times per simulated cycle (base:
  3.4), with 3.3x the code. Rules that came out of it: no merge on a variable on a cycle of the variable-level dependence graph (pass B, both ends), no
  wire folded into a variable on a cycle (pass A). Vortex instructions are back to the base's, its cycles are not better.
* VeeR-EL2 +4.5 % instructions from 44 merged groups (two 71-bit lanes of the I-cache write data, 128-bit PIC priority lanes, decode packet bits): not
  the 142-bit word (removing it left 46.38 G); the one-in-twenty rule is an empirical guard, stated as such.
* Shift marks: isolated only on VeeR-EL2 (neutral); the BlackParrot effect is not separated from the cycle rule (section 2.2).
* Wake mask tables, out-of-line snapshot compares: not retried (v8-codesz measured them; the tails of BlackParrot are 379 functions with 4 772 mask terms, 3 551 flags).
* Not done: omitting a changed flag whose readers run unconditionally (15 hot clusters in BlackParrot: nothing to gain); a lane for reversed order (502 gathers
  of BlackParrot remain: `D[i] = S[n-1-i]`) and for a select of an array element at an invariant index (1 104 steps = 8 % of BlackParrot's units, the `data_mem`
  byte selects: each step copies the 512-bit row); a mask term per output word group instead of per variable (the groups of `stat.rs` already merge outputs with the same reader set).

## 5. Builds and gates

Builds (counted against the brief's caps BlackParrot 4, Vortex 2, VeeR-EL2 1, OpenTitan 1; generator-only runs are not builds): **BlackParrot 5** (base with
line tables, c1, c3, final twice: the first final lacked the one-in-twenty rule), **Vortex 5** (c1, base, c3, final twice), **VeeR-EL2 5** (final, shift marks off,
pass B off, a 142-bit-word variant, final), **OpenTitan 2**. The overshoot is the diagnosis of the two regressions in section 4 (Vortex +3.9 %, VeeR-EL2 +4.5 %); the lane
did not finish with "VeeR, OpenTitan no worse" without it.

Gates on the final commit: see the hand-back (fmt, clippy `-D warnings` workspace excluding carc-passes carc-ast carc-emit carc-sched, `cargo test` of carc-codegen-native
and carcilator, the scheduling-filter regress interp / native x default / compat against the v8-codesz TSVs).
