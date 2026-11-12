# v9-bp2s: BlackParrot two-state against Verilator

Lane v9-bp2s, 2026-11-12, branch `lane/v9-bp2s` from integ/v79 73d30c76. CPUs 4-7,20-23 (shared with an integration gate run and with
this lane's own builds, so every cycle number is the minimum and the median of interleaved runs on one pinned CPU, and instruction counts, which
repeat to 0.01 %, carry the argument), scratch `/mnt/ssd/carc-lanes/v9-bp2s`. Recipe: `--two-state --x-initial 0`, RTLMeter's BlackParrot 1x1
dhry, `+verilator+quiet +init_mem=prog.mem +iterations=800` run from a directory that holds `prog.mem` (v9-bphang), Verilator = RTLMeter's
`Vsim`, `perf stat -e cycles:u,instructions:u,...` on CPU 5.

## 0. Result

| BlackParrot 1x1 dhry, +iterations=800 | base 73d30c76 | final | Verilator 5.053 |
|---|---:|---:|---:|
| cycles:u, min of 21 interleaved | 10.173 G | **9.386 G** | 9.295 G |
| cycles:u, median | 10.460 G | **9.549 G** | 9.521 G |
| **cycles / Verilator** (min, median) | 1.095, 1.099 | **1.010, 1.003** | 1 |
| instructions:u | 27.082 G | **25.558 G** | 26.536 G |
| instructions / Verilator | 1.021 | **0.963** | 1 |
| branch misses (min) | 22 M | 19 M | 14 M |
| L1d load misses (min) | 223 M | 203 M | 57 M |
| stdout md5 | 7ff020d6 | 7ff020d6 (same) | |

(base: the free generated crate of 73d30c76 with the flags `carcilator` builds it with; final: a real `carcilator` build, rtpool included, of this
branch.) **The target, below 1.0x Verilator cycles, is not reached:** the final build is 7.7 % faster than the base and at parity with Verilator
(+1.0 % on the minimum, +0.3 % on the median of 21 runs; other interleaved sets of 9-13 runs put it between 0.98 and 1.03: the host moves
Verilator's own minimum by 1 % between sets). Its instruction count is 3.7 % below Verilator's; the cycles are not, because its IPC is lower
(2.72 against 2.85: branch misses 19 M against 14 M, L1d misses 203 M against 57 M, text 5.5 MB against 1.7 MB).

Three findings and two changes:

1. **The 1.155-1.172x of the brief was partly a measurement artefact** (section 1): the free-crate scripts of v8-xlive and v9-bphang (and every
   lane that copied them) build the generated crate without `-C llvm-args=-unroll-threshold=1000`, which `rustflags_for` adds to every
   real build of a single-crate design. With it the base is 27.08 G instructions and 1.09x Verilator's cycles (10.17 G, same set as above).
2. **60 % of BlackParrot's executed instructions are change detection and wake** (section 2), 65 % of its cycles are comb clusters against 40 % for
   Verilator's whole `nba_comb`, and 75 % of the values the comb steps pass to each other cross a cluster boundary (section 3).
3. Cluster fill order, change 1 below, took out a third of that and 5.6 % of the instructions; function alignment, change 2, took 2.2 % of the cycles
   at the same instructions.
4. **Change 1, cluster affinity** (`fuse::activity_order`, `CARC_NO_CL_AFF=1` off): when a cluster is filled, the ready step that reads from most
   steps already in the cluster comes first. BlackParrot instructions 27.09 -> 25.59 G (-5.6 %), cycles min 10.26 -> 9.58 G (-6.7 %, 13 interleaved
   runs); VeeR-EL2 two-state -1.2 % instructions, EL2 at the LRM default -0.8 %, XuanTie-E902 -0.8 %, cycles equal within 1 % (section 4).
5. **Change 2, 128-byte function alignment** of single-crate designs (`-C llvm-args=-align-all-functions=7`, `CARC_NO_ALIGN_FN=1` off): BlackParrot
   cycles min 9.65 -> 9.44 G (-2.2 %) at the same instructions, branch misses 26 -> 20 M; EL2 two-state -0.8 %, E902 -1.1 % (section 5).

Other designs, base against final (instructions; cycles in sections 4 and 5):

| | base | final |
|---|---:|---:|
| BlackParrot dhry 800 it. | 27.082 G | 25.558 G (-5.6 %) |
| VeeR-EL2 `--two-state` dhry 300 it. | 7.774 G | 7.679 G (-1.2 %) |
| VeeR-EL2 LRM default dhry 30 it. | 2.491 G | 2.472 G (-0.8 %) |
| XuanTie-E902 cmark 4 it. | 73.215 G | 72.633 G (-0.8 %) |

## 1. The reference gap: a build without the unroll threshold

`carc_codegen_native::rustflags_for` adds `-C llvm-args=-unroll-threshold=1000` for a design that stays one crate (the manifest marker
`# carc: unroll`; `lib.rs` `UNROLL_THRESHOLD`: Vortex sgemm 105 -> 75 G instructions, wide-value limb loops fully unrolled). The scripts
that make the "free" generated crate of a design (`bgen.sh` of v8-xlive, v9-bphang) export `RUSTFLAGS="-C relro-level=partial -C
llvm-args=-enable-ext-tsp-block-placement=true"` only. Same generated source (`gen/bpbase`), 15 interleaved runs, CPU 5:

| build | instructions | cycles min / median | Verilator min / median |
|---|---:|---:|---:|
| without the unroll flag (the brief's recipe) | 28.41 G | 10.90 / 11.11 G | 9.73 / 10.23 G (1.121 / 1.087) |
| with it (what `carcilator` builds) | 27.09 G | 10.23 / 10.36 G | 9.49 / 10.03 G (1.078 / 1.032) |

The v8-xlive BlackParrot number "10.98 -> 10.55 G" and v9-bphang's 10.70 G are of the first kind. A real build (`carcilator`, no `CARC_GEN_ONLY`)
of the final tree runs the same instruction count as its free crate with all three flags (25.589 G both). Rule for later lanes: build the free crate
with `rustflags_for`'s flags (the `RUSTFLAGS` line of `bgen.sh` now carries the unroll threshold, and from this lane the alignment).

## 2. Where the instructions and cycles go (base, BlackParrot dhry)

Top-down (`perf stat -M PipelineL1,PipelineL2`, one run each, no unroll flag, so only the proportions count):

| share of dispatch slots | ours | Verilator |
|---|---:|---:|
| retiring | 43.0 % | 41.1 % |
| frontend (latency / bandwidth) | 43.6 % (17.6 / 26.0) | 40.3 % (20.1 / 20.2) |
| bad speculation | 3.6 % | 1.3 % |
| backend | 9.6 % | 11.9 % |

By function group (`perf record -e cycles:u`; ours by name, Verilator's by the generated function it runs in):

| ours | share | Verilator | share |
|---|---:|---|---:|
| comb clusters `dc*` | 65.2 % | `nba_comb__TOP__*` (7 functions) | 40.0 % |
| clocked arms `crun*`, `u0_*`, commits `ccm*`, dirty words `dw*` | 12.6 + 5.2 + 2.2 + 3.0 = 23.0 % | `nba_sequent__TOP__*` (6 functions) | 35.2 % |
| kernel, dynamic processes, `static_eval`, assoc-array model | 7.5 % | `VL_*` helpers, coroutines, triggers, `VlAssocArray` | 12.6 % |

Our comb logic costs 7.1 G cycles against Verilator's 3.9 G for all of its comb logic, while skipping a third of the cluster runs (59.9 M runs of
454 clusters in the run, 66 % of them change an output); the clocked side costs 2.2 G against 3.4 G. Verilator's functions are per clock domain,
not per module, so there is no one-to-one map of its hot functions to our clusters: the comparison is by group.

**Instructions by what they do** (`tools/census/line_class.py`: samples -> `llvm-symbolizer` -> the statement of the generated `main.rs`, or the
runtime helper when the instruction is inside one; the generated crate built with line tables; instruction and cycle samples agree to 0.3 points):

| class | share of cycles | of which |
|---|---:|---|
| change detection of cluster outputs | 22.7 % `track.rs` (`diff<32/48/64>` 14.4 %, `ne_bytes` 6.6 %) + 9.1 % snapshot copies + 3.4 % SSE intrinsics + 15.3 % group tests in the generated text | |
| dirty marks (`s.dm[]`, `s.cm[]` read-modify-writes) | 8.0 % | |
| body: ALU 5.2 %, stores 5.6 %, wide helpers 0.9 %, array index 1.2 %, other 20 % | about 35 % | |
| kernel, dynamic-array model | 3.5 % | |

About 60 % is the cost of finding out what changed and whom to wake, 35 % is the logic. The shape of that cost, measured with `CARC_PROF_CL`
and `CARC_PROF_WIDECHG` on the same run: 261 M change-detection sites executed in 60 M cluster runs (4.4 per run); block diffs 69 M (55 % find a
change), per-piece masks of wide variables 70 M (17 %), per-bit pieces 38 M (13 %), per-byte pieces 34 M (36 %); 9.9 change-flag tests and
1.1 output blocks of 36 bytes per cluster on average. Slice pieces of one variable are only 0.7 % of the instructions (a guard test before them
saves 120 M at most), so the cost is spread over about 4 700 variables, not over a few structures: the way to cut it is to have fewer values
cross a cluster boundary.

## 3. Cause: the schedule's order puts a value's writer and readers in different clusters

A cluster is 32 consecutive steps of `activity_order`'s list schedule, which picked the ready step that came first in the schedule's own order.
That order is not local: of the 4 704 state variables that a comb step writes and a later step reads, 3 546 (75 %) have a reader outside the
cluster of their writer (3 392 with ideal 32-step cuts of the same sequence), so each one pays the snapshot, compare, group test and wake mark
of an output. Measured on the generated source (`cut.py` in the scratch: units, reads and writes of the `dc` functions in order):

| ordering | variables crossing a boundary | BlackParrot instructions |
|---|---:|---:|
| schedule's order (base) | 3 546 | 27.09 G |
| cluster affinity | 3 266 | 25.59 G |
| a dynamic-programming cut of the same order, sizes 24-40 | 2 934 (model) | not built |

## 4. Change 1: cluster affinity (`crates/carc-codegen-native/src/fuse.rs`)

`activity_order` is a greedy list scheduling: a cluster is started by the ready step that comes first in the original order, then filled with the
ready steps of its class (clock readers get clusters of their own). The ready steps of a class are now ordered by (the number of steps of the
cluster being filled that the step reads from, descending; the original index): after a step is placed, its consumers that become ready come
before unrelated ready steps, so a chain stays in one cluster and its intermediate values stay locals (no store, snapshot, compare, group test
or wake mark). The affinity counts the cluster being filled only (reset at each cluster start). `CARC_NO_CL_AFF=1` (generation time) keeps the
old order of the ready steps. The order stays a topological order with the same dependence edges, so every step runs after what it reads.
Not Verilator-derived (V3Order's per-domain graph has no such cut); the idea is the live-range pressure rule of a list scheduler for registers.

| design | instructions base -> final (cs 32) | cycles base / affinity (min / median) | stdout |
|---|---:|---:|---|
| BlackParrot dhry | 27.117 -> 25.589 G (-5.6 %) | 10.261 / 10.349 -> 9.575 / 9.667 G (-6.7 %), 13 runs | same |
| VeeR-EL2 `--two-state` | 7.774 -> 7.679 G (-1.2 %) | 2.339 / 2.359 -> 2.332 / 2.345 G, 11 runs | same |
| VeeR-EL2, LRM default | 2.491 -> 2.472 G (-0.8 %) | 4.087 / 4.151 -> 4.100 / 4.134 G, 21 runs | same |
| XuanTie-E902 | 73.215 -> 72.633 G (-0.8 %) | 13.782 / 13.896 -> 13.803 / 13.893 G, 9 runs | same |

Not worse on the three designs the brief names (all inside 0.5 % in cycles). The rule is not tied to BlackParrot: it changes the generated text of
10 of the 400 small `tests/sv` designs at `CARC_CLUSTER=3` and the schedule-order dependence of each is the one the interpreter checks.

Cluster size with affinity, BlackParrot instructions (cs = steps per cluster, `CARC_CLUSTER`):

| cs | 8 | 12 | 16 | 20 | 24 | 32 (default) | 40 | 48 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| instructions (G) | 25.00 | 24.23 | 24.64 | 24.84 | 25.07 | 25.59 | 26.38 | 26.25 |

Smaller clusters now cost fewer instructions, but not fewer cycles on BlackParrot (cs 24: 10.06 G, cs 16: 10.21 G against 9.58 G at 32, 13 runs:
branch misses 29 and 27 M against 25 M) and they cost instructions elsewhere: cs 24 is +16 % on EL2 at the LRM default (2.87 G against 2.47 G) and +11 % on E902
(80.8 G against 72.6 G). The default stays 32. A static size rule per design did not show up (the dirty rates that decide it are the profile).

## 5. Change 2: function alignment (`lib.rs`, `rust_run.rs`)

`-C llvm-args=-align-all-functions=<log2>`, 7 by default, for a design that stays one crate (the unroll marker; `CARC_ALIGN_FN=<n>` sets it,
`CARC_NO_ALIGN_FN=1` or `0` keeps LLVM's 16 bytes). Same crate, BlackParrot, min / median of 11 interleaved runs (cycles G; branch misses M):

| alignment | none | 32 B | 64 B | 128 B | 256 B | block alignment `-align-all-nofallthru-blocks=5` |
|---|---:|---:|---:|---:|---:|---:|
| cycles | 9.577 / 9.690 | 9.503 / 9.581 | 9.500 / 9.534 | **9.390 / 9.469** | 9.466 / 9.595 (9 runs) | 9.833 / 9.891 |
| branch misses | 25 / 27 | 20 / 22 | 22 / 23 | 19 / 21 | 21 / 22 | 33 / 34 |

Instructions are identical (25.57 G). Text 5.42 -> 5.56 MB at 128 B. VeeR-EL2 two-state 2.362 -> 2.343 G, E902 13.918 -> 13.762 G (min, 11 and 9 runs).
It only helps the designs whose hot code is a few thousand big cluster functions; a split design (tens of thousands of small unit functions: OpenTitan
176 000 units) does not take it, because the padding there is megabytes and nothing measured it. Whether the gain is the predictor's index
granularity or a layout effect is not separated: the dependence on the alignment is monotone to 128 B and flat above.

## 6. Tried and refuted (do not repeat)

| experiment | result |
|---|---|
| `opt-level=3` of the generated crate | with the unroll flag 26.99 vs 27.09 G (-0.4 %); the -3.2 % seen without it was the unrolling |
| `codegen-units=4` | -0.8 % instructions, cycles within noise |
| `-unroll-threshold=3000` | identical instructions |
| `CARC_CLUSTER=64` (no affinity) | +10 % instructions |
| `CARC_FWD_WIDE=1` (forward wide copies) | +1 % instructions (the chains of 46-byte copies in `dc339` stay: they are cross-cluster outputs) |
| `CARC_FUSE_ORDER=2` (cone order) | +2.7 % instructions, +7 % cycles |
| movemask of `track::diff`/`diff_t` packed and inverted once | -0.14 % instructions (LLVM already did it) |
| `CARC_DISPATCH_SEQ=1` (bit tests for the clocked dispatch) | +1.7 % instructions, +5.5 % cycles |
| `CARC_WCHG_MAX=4/8` (write-time change detection of more wide outputs) | identical instructions |
| `-align-all-nofallthru-blocks`, `D0` as `align(64)` (L1d misses -4 %) | cycles +2.7 % / +1.5 %: a layout lottery, not adopted |
| `-C target-cpu=x86-64-v3` / `v2` | -1.9 % / -0.1 % instructions: not worth leaving the baseline ISA |
| a greedy "closes a live variable" bonus on top of affinity (simulated on the real step graph) | 2 774 against 2 780 variables crossing: nothing |

## 7. Not done, and what would

* Change detection is still 55 % of the cycles. The affinity takes 8 % of the crossing variables out; a partition that cuts the sequence at its
  minima (dynamic programming, sizes 24-40, 14 % fewer crossings in the model) is the next step, but it needs the segment sizes to pass the cost
  of the clusters elsewhere (EL2/E902 want 32).
* The kernel and the dynamic processes cost 7.5 % of the cycles against about 3 % for Verilator's equivalents (the DRAM model's `mem[addr+i]`
  loops through `dynv::key_step`, `cmp_keys`, `Value` allocation; the event kernel's `settle`, `check_waiter`, `run_sync`, `flush_guards` at 1.6 k
  instructions per half cycle). Not touched.
* L1d misses (203 M against 57 M) and the front end (text 5.5 MB against 1.7 MB) are the remaining IPC gap; v8-l1d and v8-codesz measured that
  the first does not stall the core and neither did a layout of `D0` here.

## 8. Tests and gates

* `fuse::tests::cluster_affinity_keeps_a_chain_in_one_cluster` (two interleaved chains of one class, clusters of three: without the affinity a
  chain is cut between clusters, with it each chain is one cluster; every order keeps the dependences).
* `tests/xspec.rs::cluster_affinity_leaves_fewer_values_at_cluster_boundaries` (`bhtmask.sv` at `CARC_CLUSTER=3`, `CARC_XB_CHECK=1`: native
  equals the interpreter in the four-state default and with two-state values, with and without `CARC_NO_CL_AFF`, and the source has fewer `f<k> |=` change
  flags with the affinity). Red with the rule turned off (`cluster_affinity()` returning false: 54 against 96 flags no longer differ), green with it.
* `lib.rs::unroll_tests::the_flag_follows_the_marker` (the alignment flag follows the single-crate marker, a caller's own flag wins, none without
  the marker).
* Final gates (once, per the 2026-11-12 speed override): `cargo fmt --check` clean; clippy `-D warnings` (workspace excluding carc-passes, carc-ast,
  carc-emit, carc-sched, all targets, release) clean; `cargo test --release -p carc-codegen-native` with `CARC_XB_CHECK=1` (includes xspec) and
  `-p carcilator`: all pass.
* NOT RUN (override): the scheduling-filter regress (interp/native, with and without `CARC_REGRESS_LRM=1`) and its base run; the integrator runs it.
  A native regress of the final binary was started and stopped after the override, no verdict. Not run either: OpenTitan/Vortex with the
  alignment (split designs do not take it; Vortex single-crate status unmeasured).
