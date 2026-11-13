# v9-dcfast: the four-state cluster function against the two-state one (BlackParrot)

Lane v9-dcfast (2026-11-13), branch `lane/v9-dcfast` from 270ff6bc (= lane/v9-bp4s tip). CPUs 2-3,18-19, scratch `/mnt/ssd/carc-lanes/v9-dcfast`. The host ran at load 15-28 all lane, so
**every figure is a count** (`instructions:u`, `branch-misses:u`, `perf record -c 4000000 -e instructions:u` samples, AMD IBS op samples for shares); no cycle figure is a claim.
Workload: RTLMeter BlackParrot 1x1 `cmark +iterations=1` and `dhry +iterations=200` (`+verilator+quiet +init_mem=prog.mem`), Verilator = RTLMeter's `Vsim` (40.586 G / 17.268 G instructions, v9-bp4s).
Every model below is a free rebuild of one generator output (`CARC_GEN_ONLY=1` harness run, then `cargo build -p n_top` with the harness flags, line tables, `CARC_NO_HUGE_TEXT=1`); stdout of every
four-state variant equals the base's (and the two-state build's) on both tests.

## Result

**The brief's premise was wrong in its cause.** The four-state build of BlackParrot did not run "the same schedule" as the two-state build: it had **55 371 static units (50 371 comb) against 16 867 in the two-state build**,
because the bit-lane pass (`bitlane.rs`: one-bit continuous assignments of a generate loop into word operations, and a wire driven by constant slices folded into its single reader) was restricted to two-state values.
BlackParrot's basejump selectors (`bsg_mux_one_hot`, `bsg_encode_one_hot`, struct field plumbing) are 40 000 such one-bit processes. With the pass admitting four-state values the schedules match (16 952 units).

| BlackParrot 1x1, LRM default | base 270ff6bc | this lane | change | Verilator | ratio base -> lane |
|---|---:|---:|---:|---:|---|
| cmark 1 it., instructions | 98.380 G | **86.768 G** | -11.8 % | 40.586 G | 2.424x -> **2.138x** |
| cmark, branch misses | 819 M | 688 M | -16 % | 19.5 M | |
| dhry 200 it., instructions | 38.983 G | **34.431 G** | -11.7 % | 17.268 G | 2.257x -> **1.994x** |
| dhry, branch misses | 368 M | 315 M | -14 % | 10.2 M | |
| cmark `--x-initial 0` | 76.97 G (v9-bp4s) | 69.630 G | -9.5 % | | 1.90x -> 1.72x |
| cmark `--two-state` | 43.100 G | 43.100 G | 0 (generated sources byte-identical, only the `Cargo.toml` package hash differs) | | 1.062x |
| dhry `--two-state` | 17.344 G | 17.344 G | 0 | | 1.004x |
| VeeR-EL2 / E902 / C906 / EH1 asic (LRM default) | 17 165 / 13 501 / 43 511 / 8 900 static units | identical unit counts, bit-lane counters 0 | 0 | | the rule does not apply (no lane-shaped processes; their two-state builds fold none either) |
| Vortex mini (LRM default) | 17 616 static units | 15 411 (-12.5 %, 282 wires, 12 lane groups, 2 030 lane processes) | not measured at run time | | |

The target (default below Verilator) is **not met** on BlackParrot: 2.14x of Verilator's instructions, 2.0x of the two-state build's. What is left is the persistent-X slow path (section 3), not the fast branch.

## 1. Decomposition (matched schedule)

Same schedule, now: LRM default (1 216 clusters of 12 steps, 14 588 steps) against the two-state build at 12 steps (`CARC_CLUSTER=12`: 1 209 clusters, 14 501 steps), `CARC_PROF_CL` run counts of both:
**210.7 M cluster runs against 203.2 M, 120.0 M against 119.7 M runs that changed an output** (and 2 529 M against 2 438 M step evaluations). Per symbol class (G instructions, `perf record -c 4000000`, cmark 1 it.):

| class | base (55k units) | this lane | two-state 32 steps | two-state 12 steps | x0 (this lane, 32 steps) |
|---|---:|---:|---:|---:|---:|
| `dw` + `dc` cluster functions | 51.8 | 42.6 | 32.4 | 30.8 | 40.5 |
| `dc<N>_x` guarded slow sequences | 15.4 | 17.2 | - | - | 5.7 |
| `u_s` four-state bodies | 6.2 | 7.0 | - | - | 5.5 |
| `crun`/`ccm` | 7.6 | 7.1 | 4.5 | 4.6 | 7.5 |
| rt helpers (BitVec, Qn) | 4.2 | 3.6 | 1.1 | 0.9 | 1.4 |
| `u_f`/`u_other` | 2.6 | 2.4 | 1.2 | 1.1 | 3.1 |
| kernel, static_eval, xflip, other | 10.6 | 6.9 | 4.0 | 4.0 | 5.9 |
| total | 98.4 | 86.8 | 43.1 | 41.4 | 69.6 |

Extra constructs of the four-state cluster function, by instructions per cluster run (AMD IBS op samples of `dw`/`dc` classified by inline frame and by the generated source text at the frame's column,
`tools/bench/perf_symb.py` fixed for relro-partial binaries (text vaddr - file offset = 0x200000, not 0x1000; now read from the program headers) and `tools/bench/perf_dcsplit.py`; shares scaled to the perf-measured `dw`+`dc` totals above;
210.7 M runs; the whole class, so it includes composition effects, see the next table):

| construct (extra executed in the four-state function) | four-state G | two-state 12 G | delta G | delta instr/run |
|---|---:|---:|---:|---:|
| guard `xl(cx[g] != 0)` before the fast branch + `xl(cx[o] != 0)` before the epilogue clears | 2.05 | 0 | +2.05 | +9.7 |
| slow call `dcN_x(s, k)` + unpack of its flag word (`f<g> \|= (fx >> g) & 1 != 0` per group) + `xf` | 1.01 | 0 | +1.01 | +4.8 |
| output compares (`ne_at`/`ne_all`, `track::diff`) | 2.85 | 1.60 | +1.25 | +5.9 |
| output snapshots (`track::snap`, `snap_at`) | 2.23 | 1.20 | +1.04 | +4.9 |
| unknown-plane loads (`xld`) | 0.31 | 0 | +0.31 | +1.5 |
| flags, any-changed test, `dm`/`cm` marks | 9.44 | 4.95 | +4.49 | +21.3 |
| fast body (units, plane ops) | 18.33 | 20.50 | -2.17 | -10.3 |
| other (dispatch, frame, spills) | 5.78 | 2.25 | +3.53 | +16.8 |
| total | 42.0 | 30.5 | +11.5 | +54.7 |

**But the paired clusters show no extra at all in the fast branch.** Clusters paired by the variables they write (majority vote, both ways >= 70 %, `tools/bench/v9/cl_pair.py`; 678 pairs, 306 with >= 50 000 runs = **118.1 M of the 210.7 M runs**): the four-state function
(`dc<N>` with its inlined callees) costs **128 instructions per run against 136 in the two-state function** (IBS samples of every frame named `dc<N>` divided by the run counts); the first ten clusters by runs: 33-221
against 55-450 per run (c470/d465: 33 against 55; c350/d345: 210 against 450). What the four-state build pays on top is the slow sequence behind the guard: for the same 306 clusters `dc<N>_x` is 16.8 G, 142 instructions
per cluster run (c470: 278 instructions per slow run, 12 units, 7 outputs with X-present unknown planes: 7 `ox` zero-inits and 7 `xld`, one word test, 12 `_qn` + 7 `_qx` calls, 7 `xne`, the flag word),
because in the two-state build the same 12 units are 55 instructions of the cluster. So the aggregate +11.5 G of the previous table is composition (the unpaired clusters: copies and forwards that the two-state
schedule removed and the four-state one keeps; slow runs whose function body is the guard, the snapshots and the epilogue only), not a more expensive fast branch.

Consequences for the brief's list (each checked, none built):
* "epilogue compares/marks only on the value plane when the guard proved the inputs X-free": already the case (v8-xtwin fix 2: clean outputs join the guard; the fast branch of c470 has `snap`/`ne_at` on value planes only, plus the single epilogue test `xl(cx[o] != 0)` for the outputs that hold X).
* "no unknown-plane snapshot on the fast branch": there is none (`xld` is in the slow sequence only; fast-branch text of c470 and c2344 read in section 4).
* "guard tests merged into one word test per cluster": the cluster has one entry counter `cx[g]`; the epilogue test is a second counter for the outputs the epilogue clears. Merging them sends a cluster whose outputs alone hold X (persistent partial stores) to the slow sequence for good; measured bound 0.3 G (3 instructions x 100 M runs), not built.
* "frame shrink": the fast-branch frame is not where the instructions are (paired clusters at parity).

## 2. The change

`crates/carc-codegen-native/src/bitlane.rs` (default on, `CARC_NO_BITLANE_X=1` at generation time returns to two-state values only):
* pass A (a wire written by disjoint constant slices and read once is substituted into its reader): the wire type may be four-state when the wire is a variable or a `wire`/`tri`/`uwire` net with one driver (`plain_kind`; `wand`, `wor`, `tri0`,
  `tri1`, `trireg`, supplies change what a reader sees, LRM 6.6, and are left alone), the driver values have the wire's kind of values, the reduction chain (`|{a,b,c} = |a | |b | |c`) is used only when the reduction result and the parts agree in four-stateness.
  LRM: the cloned operations are the same operations; `|`/`&`/`^` reductions over a concatenation are the OR/AND/XOR of the reductions of the parts per the 11.4.9 tables (unknown bits give X exactly as in a chain of binary operators);
* pass B (lanes): the whole expression of a lane is one kind (`Shape.four`), merged words and replications are typed like their lanes (the first version typed the merged word two-state: **the IR verifier caught it**, `tests/bitlane.rs`
  four-state test; BlackParrot's stdout was identical either way because X is not printed: a four-state lane word must carry both planes, and `CARC_BITLANE_UNSAFE=twostate` keeps that bug as the red variant);
  constants with unknown bits are not merged (the merged constant would keep the value plane only; `CARC_BITLANE_UNSAFE=xconst`). Bitwise operators and `c ? a : b` with a one-bit condition are per-bit tables on both planes (11.4.8, 11.4.11: an X condition merges the operands bit by bit, the same for every lane),
  a select of constant position copies the unknown and high-impedance bits with the value (11.5.1).

Tests: `tests/bitlane.rs` (`four_state_designs_fold_their_lanes`, `the_four_state_switch_returns_to_two_state_values_only`: counters and native equals the interpreter), `tests/xspec.rs`
(`four_state_bit_lanes_are_merged_and_keep_x_and_z`: reducer `tests/sv/xspec_bitlane.sv` with X and Z in the data, an X condition, a constant with an unknown bit, a z-driven wire, a `tri0` net; `CARC_XB_CHECK=1`, native equals the interpreter; red with
`CARC_NO_BITLANE_X=1` (the counters), `the_unsound_variants_fail_the_bit_lane_reducer`: red with `CARC_BITLANE_UNSAFE=twostate` and `=xconst`). The `tri0` part is kept although its drivers are not plain assignments today (so the pass never reaches it): it is the check that a future change which does reach it keeps 6.6.

## 3. What is left on BlackParrot (86.8 G against 43.1 G)

| item | G over two-state | what it is |
|---|---:|---|
| slow sequences `dc<N>_x` + `u_s` + rt (89 M slow cluster runs) | +27 | persistent X: genuine (v9-bp4s 1.4: unreset flops, unwritten memories, `bsg_encode_one_hot` `'x`) |
| `dw`+`dc` | +10 | slow runs' function bodies and composition (section 1), not the fast branch |
| crun/ccm | +2.6 | v9-crun's lane |
| kernel, static_eval, other | +4 | |

`CARC_XWAKE` on the 40 clusters with the most slow-sequence time (24.0 M runs): **no run without an input change** (0 spurious wake-ups, `noin=0`), so the slow runs are real events, not wake-up imprecision.
A slow run of a plane-closed cluster costs about 2x its two-state text, which is what plane arithmetic costs.

## 4. Experiments

| variant | cmark 1 it. | verdict |
|---|---:|---|
| base 270ff6bc | 98.380 G | |
| **bit lanes on four-state values (this lane)** | **86.768 G** | lands |
| the same, merged word typed two-state (first version, `CARC_BITLANE_UNSAFE=twostate`) | 85.5 G | wrong (loses the unknown plane; the verifier rejects it); not a result |
| this lane, `CARC_CLUSTER=24` | 91.690 G (+5.7 %) | negative: the 12-step clusters stay the right size with 3x fewer units |
| this lane, `CARC_CLUSTER=32` | 97.345 G (+12.2 %), branch misses 1.08 G | negative |

Text of the paired example (c470 four-state, d465 two-state, instructions per run 33 + 278 slow against 55): the four-state fast branch is
`snap(rb) ... let mut xf = false; if xl(cx[1046] != 0) { let fx = dc470_x(s, k); f0 |= (fx >> 0) & 1 != 0; ... xf |= fx != 0; } else { <the two-state text of the 12 units> ... if xl(cx[1045] != 0) { xbc(s, 6387) ...} } f0 |= ne_at(..) | ne_at(..); let rm = diff(&rb, &snap(..)); ... if rm != 0 || f0 || xf { marks }`,
the two-state function the same without the guard, `xf`, the epilogue test and the second `ne_at` (its cluster writes one slice of `qv28271`, the four-state one two).

## 5. Gates

`cargo fmt --all` clean; `cargo clippy --workspace --exclude carc-passes --exclude carc-ast --exclude carc-emit --exclude carc-sched --all-targets --release -- -D warnings` clean (after the final edit);
`CARC_XB_CHECK=1 cargo test --release --no-fail-fast -p carc-codegen-native -p carcilator-rt`, run once on the final tree: **842 passed, 0 failed, 5 ignored** (89 test binaries; `tests/xspec.rs` 142 passed, 2 ignored, 1 377 s). Builds: 0 harness builds of E902, EL2, C906, EH1 and BlackParrot (every model is a free rebuild of a generator output; generator runs of the five other
designs only to read their bit-lane counters and unit counts).
