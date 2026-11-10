# v8-bpperf3: branch mispredicts on BlackParrot 1x1 and Vortex:mini sgemm (two-state)

Lane v8-bpperf3, 2026-11-10, branch `lane/v8-bpperf3` from `lane/v8-bpperf2` 357f04e5. CPUs 16-23, everything under
`/mnt/ssd/carc-lanes/v8-bpperf3`. Four builds each of BlackParrot:1x1 and Vortex:mini (base, a no-jump-table experiment, a
branch-only if-conversion experiment, the dispatch build); every other experiment on VeeR-EL2:default (22 s build), OpenTitan:default
hello, or `CARC_GEN_ONLY=1`.

## 0. Result

**Neither target is reached.** BlackParrot dhry is still 1.4x Verilator in cycles (target 0.9x), Vortex sgemm is at 1.0x (target
0.85x); branch misses are 2.4x and 2.1x Verilator's (target 1.2x). What the lane established, with the hardware's own counters:

* **58 % of BlackParrot's and Vortex's branch misses are indirect branches** (`ex_ret_brn_ind_misp`: 40 M of 55 M, 91 M of 142 M),
  all of them in the dirty-bit dispatch (`dw`/`crun`/`ccm`: a jump table or a table call indexed by the lowest set bit) and in the
  jump tables LLVM builds from `case` chains. Verilator has none (0.01 M): its misses are all conditional (15.6 M, 51 M).
* Removing the indirect branch only moves the miss: the selection it makes (which cluster is dirty, which `case` arm) is data.
  With bit tests in place of the table, BlackParrot's indirect misses go from 40.0 M to 1.65 M and its conditional misses from
  14.8 M to 36.4 M; VeeR-EL2's fall from 25.7 M to 9.3 M in all, Vortex's from 142 M to 107 M, and OpenTitan's *rise* from 11 M to
  40-52 M (section 3).
* What landed is the bit-test dispatch for the comb dirty words of designs of up to 2 048 clusters (default), and two opt-in
  pieces: bit tests for the clocked dispatch (`CARC_DISPATCH_SEQ=1`) and an if-conversion pass in `carc-opt` (`CARC_IFCONV=1`).

**What was measured and what ships differ for BlackParrot and Vortex.** The two big-design builds measured bit tests in *both*
the comb dirty words and the clocked dispatch. After OpenTitan (4 436 clusters, 70 words) showed the clocked bit tests costing it
50 % in cycles, the clocked dispatch went back to its tables by default; the shipped configuration (bit tests for `dw` only) is
**not measured on BlackParrot and Vortex** (the four-build cap was spent). Vortex has 6 clocked groups, so its clocked dispatch is
immaterial and the Vortex numbers should hold; BlackParrot has 1 841 clocked groups and could land on either side of the measured
14.43 G. VeeR-EL2, which has both families, measured the shipped configuration (section 3).

## 1. Attribution (base build, `perf record -e branch-misses:u -c 4001`, one run per CPU, never two on one core)

Two runs of a pinned binary on the same core pollute each other's predictor: the first profiles of this lane, made with four runs
concurrently on CPU 18, showed 110 M misses for BlackParrot where the quiet figure is 52-55 M. Every figure below is serial.

Hardware split (`perf stat`, quiet host, min of 3; Vortex 1 iteration):

| | BlackParrot ours | Verilator | Vortex ours | Verilator |
|---|---:|---:|---:|---:|
| retired branches | 2.18 G | 2.90 G | 4.15 G | 8.26 G |
| conditional | 1.44 G | 2.23 G | 2.86 G | 6.29 G |
| mispredicted, all | 54.8 M | 15.6 M | 142.2 M | 51.3 M |
| of which indirect | 40.0 M | 0.01 M | 91.0 M | 0.00 M |
| of which conditional | 14.8 M | 15.6 M | 51.2 M | 51.3 M |

Our *conditional* misses equal Verilator's on both designs; the whole gap is the indirect branches.

By code (sample IP; AMD's skid puts an IP a few to some dozen instructions after the branch, so the function is right and the
offset is approximate):

| | BlackParrot ours | Vortex ours |
|---|---:|---:|
| comb clusters `dc*` | 60.0 % | 49.3 % |
| clocked arms `crun*` | 21.2 % | 41.5 % |
| NBA commits `ccm*` | 8.3 % | 4.8 % |
| unit functions `u0_*` | 4.4 % | 1.1 % |
| comb dirty words `dw*` | 2.5 % | 0.6 % |
| Verilator: `nba_comb` / `nba_sequent` | 49.8 % / 33.2 % | 3.4 % / 70.1 % (+ 18.9 % `dc`) |

Top 20 sites, BlackParrot (15 003 samples; the top 20 hold 8.4 % in all, no site above 1.3 %; the kind is the first branch after the
sampled IP, `?` where none is within 40 instructions):

| share | site | kind |
|---:|---|---|
| 1.26 % | `ccm10+0x85` | jump table over the set bit of the NBA-commit word |
| 0.78 % | `dc1241+0x466` | ? (a comb cluster with three `case` jump tables, 8, 20 and 7 arms) |
| 0.50 % | `u0_` unit with a `case` | jump table |
| 0.48 % | `crun11+0xd3` | jump table over the set bit of the clocked word |
| 0.45 % | `dc1345+0x404` | conditional |
| 0.42 % | `u0_12421+0x2da` | conditional |
| 0.40 % | `ccm10+0x6b` | conditional |
| 0.37 % | `crun9+0xc9` | jump table |
| 0.36 % | `dc1108+0x53c` | ? |
| 0.35 % | `crun1+0xbb` | jump table |
| 0.35 % | `dc1110+0x9f5` | ? |
| 0.34 % | `dc1132+0x52a` | ? |
| 0.33 % | `dc1377+0xa2c` | ? |
| 0.31 % | `dc1051+0x1e6` | ? |
| 0.31 % | `dc1180+0x410` | conditional |
| 0.29 % | `dc1111+0x38f` | return |
| 0.29 % | `dc1377+0x85a` | ? |
| 0.28 % | `dc1325+0xb7b` | ? |
| 0.28 % | `dc1074+0x34d` | conditional |
| 0.27 % | `dw18+0x6e` | conditional |

Vortex (37 547 samples, top 20 = 14.1 %): `crun2+0x990b` 1.38 % (conditional), `crun1+0x6e3` 1.33 % (jump table), `dc470+0x4b6`
1.10 %, `dc352+0x213` 0.91 %, `dc360+0x395` 0.86 %, `crun2+0xce` 0.85 % (jump table), `dc353+0x24a` 0.80 %, `crun0+0x2983` 0.72 %,
`dc396+0x2be`, `crun1+0x6a3`, `dc350+0x3cf`, `dc340+0x202`, `dc359+0x236`, `dc399+0x279`, `dc348+0x335`, `dc400+0x3ab`, `dc354+0x241`,
`dc359+0x1f7`, `crun1+0x6cd` (jump table), `dc349+0x351`, each 0.45-0.62 %.

By construct that emitted the branch (from the generated source and the counters, not from the IP alone):

| construct | evidence | BlackParrot | Vortex |
|---|---|---|---|
| dirty-word / clocked-arm / commit dispatch (`dw`, `crun`, `ccm`: table on the lowest set bit) | indirect misses vanish when it is replaced; VeeR-EL2 25 M -> 0 | most of the 40 M indirect | most of the 91 M |
| `case` chains in comb bodies (an `if v2 == k0 { break 'l1 } else if ..` chain that LLVM turns into a jump table; 309 multi-way, 6 698 two-way tests in BlackParrot's source) | `-C llvm-args=-min-jump-table-entries=1000000`: indirect 44 M -> 24 M, conditional +28 M, total +8 M | ~20 M indirect | not run |
| per-output "did it change" tests (`f \|= x != o`, `if f { mark }`) | branch-free per value already; one test per group | part of the 15 M conditional | part of the 51 M |
| `ne_bytes`/`bcmp` loops, `dirty_scan`, kernel dispatch | libc 0.9 % of Vortex cycles after bpperf2; `dirty_scan` 0.2 % of samples | < 1 % | < 1 % |

## 2. Experiments and what they said

BlackParrot dhry 1000 iterations / Vortex sgemm 1 iteration, `perf stat` pinned, quiet host, minimum of 3 interleaved runs;
instructions in G, cycles in G, branch misses in M (indirect in brackets).

| build | BlackParrot instr / cycles / misses | Vortex instr / cycles / misses |
|---|---|---|
| base (bpperf2 + this lane's tooling) | 33.05 / 14.11 / 54.8 (40.0) | 68.60 / 31.23 / 142.2 (91.0) |
| bit tests in `dw`, `crun` and `ccm` (measured build) | 34.15 / 14.43 / 38.0 (1.65) | 69.92 / 29.26 / 107.2 (1.02) |
| Verilator 5.053 | 29.65 / 10.18 / 15.6 | 83.42 / 29.44 / 51.3 |

BlackParrot only, two non-interleaved runs each, host loaded (cycles move +-8 %): no jump tables (LLVM `min-jump-table-entries`)
33.6 / 17.0-17.8 / 78 (24 indirect) against base 33.1 / 16.9-17.6 / 71 (44): fewer indirect, more conditional, nothing gained.
Branch-only if-conversion (`ifc`, before the switch part existed): 33.0 / 15.2-17.8 / 61-74 against base 33.1 / 17.6-18.5 /
72-78: not separable from the noise.

VeeR-EL2 dhry (`+iterations=2000`, min of 3, the reducer; the shipped configuration):

| build | instr | cycles | misses (indirect) |
|---|---:|---:|---:|
| old dispatch (tables everywhere) | 44.81 | 15.08 | 25.7 (22.7) |
| bit tests in `dw` only (shipped) | 44.97 | 14.00 (-7.2 %) | 9.3 (4.8) |
| bit tests in `dw`, `crun`, `ccm` | 46.4 | 14.4-15.0 | 9.9 (0.015) |
| bit tests in `crun`, `ccm` only | 45.9 | 15.5-15.8 | 24-27 (14-16) |
| if-conversion on, vs off (same dispatch) | +0.7 % instr | no change | within noise |

OpenTitan:default hello (`perf stat`, one core):

| build | instr | cycles | misses |
|---|---:|---:|---:|
| tables everywhere (= shipped: 4 436 clusters > 2 048; generated source identical, md5 over all 23 files) | 15.33 | 6.3-6.4 | 10.5-11.6 |
| bit tests everywhere | 16.91 | 9.6-10.2 | 40-52 |
| bit tests in `dw` only | 15.73 | 6.7-7.0 | 12.6 |
| bit tests in `crun`, `ccm` only | 16.52 | 9.5-9.7 | 37-39 |

The same transformation reduces misses on four designs and multiplies them on a fifth: in OpenTitan the thousands of static
bit-test branches are more than the predictor holds, while the table loop is a handful of branches. The crossover for the comb
words is between 1 655 clusters (BlackParrot, all-bit-test build: misses -31 %, cycles +2 %) and 4 436; `DW_SEQ_MAX` is 2 048
(`CARC_DW_SEQ_MAX`). The clocked dispatch has no measured win on VeeR-EL2 or OpenTitan and stays on tables.

## 3. Changes

| commit | change |
|---|---|
| `b64ff8a1`, `e7838702`, `67a24ae5`, `e2bbbbd7` | `carc-opt` `ifconv`: a diamond or triangle of blocking stores to variables/locals with pure arms (reads, constants, narrow bit ops; at most 16 ops per arm) becomes `x = c ? a : b`; a store on one arm only keeps the last store of the block, or a read of a place the body already reads; a switch with constant two-state labels becomes a select chain, and a `unique`/`priority` switch keeps its no-match report as a switch whose arms are all the join. Two-state conditions only. **Off by default** (`Options::ifconv`, `CARC_IFCONV=1`): about 340 conversions on BlackParrot (6 698 two-way tests, 309 switches in the source; the rest are else-if arms around non-blocking stores, shared early-return blocks and assertion exits), +0.7 % instructions on VeeR-EL2, no cycle change. `CARC_IFCONV_LOG=1/2` prints the census with the reasons for every refusal. |
| `1eac04f4`, `4badf99d`, `af84344b` | `dw` words test each bit in turn (`if s.dm[w] & BIT != 0 { s.dm[w] &= !BIT; dcN(s, k); }`) for designs of up to `DW_SEQ_MAX` = 2 048 clusters; `CARC_DISPATCH_TABLE=1` or `=dw` keeps the table, `CARC_DW_SEQ_MAX=<n>` moves the limit. The clocked `crun`/`ccm` bit tests (arms emitted in bit order, the table picked the lowest set bit) are opt-in, `CARC_DISPATCH_SEQ=1`. |
| `05761eb5`, `79213673`, `c828a4b7` | tests |

Tests (red first): `carc-opt/tests/ifconv.rs` (diamond/triangle/chain become selects, effects and four-state conditions keep their
branch, a constant switch becomes a select chain, a `unique case` keeps its check and loses its dispatch, a one-armed store reads
the local back; each red with the pass off); `static_path::dirty_bit_dispatchers_test_each_bit_in_turn` (four forms: default,
`CARC_DISPATCH_TABLE=1`, `CARC_DW_SEQ_MAX=0`, `CARC_DISPATCH_SEQ=1`; native equals the interpreter in each and the source has the
bit tests exactly where it should), `dirty_word_table_dispatch_keeps_the_result` (bit tests, table and `match`, with and without
domains), `bit_tested_clocked_arms_run_in_bit_order` (`tests/sv/arm_order.sv`, a generated testbench shape in which two monitors
print at the same time; red without the sort of the arms: the arms are not stored in bit order and the table picked the lowest bit).

## 4. Checks (final commit `c828a4b7`)

* `cargo fmt --all --check` clean; `cargo clippy --workspace --exclude carc-passes --exclude carc-ast --exclude carc-emit --exclude
  carc-sched --all-targets --release -- -D warnings` clean; `cargo test --release --no-fail-fast -p carc-codegen-native -p
  carcilator-rt -p carc-opt`: 673 passed, 0 failed.
* Scheduling-filter regress (402 tests, `-j 6`): interpreter 271 pass, interpreter with `CARC_COMB_NBA_BLOCKING=1` 271, native 286,
  native with it 286; every row identical to the previous lane's TSVs (no test changes status).
* VeeR-EL2 dhry (shipped configuration): stdout identical to Verilator, post-hook ok, 33.4 s harness CPU (Verilator's reference run
  of the v66 era: 49.9 s on the quiet host); 7 % fewer cycles than the old dispatch in the pinned measurement above. (The build with
  bit tests everywhere, run beside Verilator on the loaded host, took 46.6 s against 62.1 s.) OpenTitan hello: generated source
  identical to the old dispatch, stdout identical, post-hook ok. BlackParrot dhry `post-hook ok; stdout differs from Verilator`
  (the known comb-NBA divergence), Vortex sgemm identical, both as before, on the bit-test-everywhere builds.

## 5. What would still help

1. **Data-independent execution of the dirty clusters that are almost always dirty** (brief item 2(a)). The remaining conditional
   misses are the "is this cluster dirty" tests; Verilator has none because it runs every comb function every cycle. A counted build
   (`CARC_PROF_CL=1` has the run and changed counters) gives the per-cluster dirty rate; a cluster dirty on 90 % of the rounds should
   run unconditionally. This needs a build per design, which the cap did not allow after the dispatch measurements.
2. **Measure the shipped configuration on BlackParrot and Vortex** (one build each).
3. If-conversion pays only where an arm is data-dependent and cheap; the unconverted shapes are else-if arms around non-blocking
   stores (7 550 refusals) and shared early-return blocks (assertion exits, predictable). Non-blocking stores need the single-writer
   proof of the analysis crates, not the per-body view `carc-opt` has.
4. The branch-miss events of this CPU skid by up to a function on large bodies; `ibs_op` is available and precise but its raw
   record is not decoded by this perf. A precise per-branch profile would replace the construct table of section 1.
