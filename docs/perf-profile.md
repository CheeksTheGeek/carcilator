# Where the time goes: native Carcilator versus Verilator (lane v8-prof)

Measured on main b422d32, 2026-11-03, on pve (EPYC 9124 / Zen 4, L2 1 MB per core, L1i 32 KB), single thread, pinned to one
core of CPUs 12-15 while other lanes and an integration run shared the machine (SMT sibling busy part of the time).
Everything below comes from `perf stat`, `perf record --call-graph fp`, runtime counters (`CARC_RT_STATS`, counters patched
into the generated crate, Verilator uprobe counts) or a hand-edited generated `main.rs`. Wall times move by +-20 % with host
load (the same E902 binary took 97.8 s and 77.7 s); cycles and instructions are steadier, so ratios use cycles.

No product code changed. The scripts that produced the numbers are in `tools/perf-profile/`; raw data is in
`/mnt/bulk/carc-scratch-ia/prof/` (`runs/` stat + stdout, `rec/` perf data, `nat-*` generated crates).

## 1. Method

* Carcilator: `CARCILATOR_CODEGEN=native-only carcilator --binary` with `RUSTFLAGS="-C force-frame-pointers=yes"` and
  `CARGO_PROFILE_RELEASE_DEBUG=line-tables-only` in the environment. Both are honoured by the existing generated
  `Cargo.toml` (an env profile override wins over the manifest's `debug = false`), so **no generator change is needed**.
  Frame-pointer call graphs then unwind through generated code, the runtime and `core`; `perf script` + `addr2line` give a
  `main.rs` line for every sample (`hot.py`, `cat.py`, `rng.py`). `-C force-frame-pointers` together with `-g` makes
  rustc/LLVM overflow the stack on XuanTie-C906 (47 k units); line tables only plus `RUST_MIN_STACK=2147483648` builds it
  (350 s).
* Verilator: the reference `/mnt/bulk/carc-ref/install/bin/verilator` 5.053. Two builds per design, because **the brief's
  `-O3 --threads 1` build is not always the fastest**: `vlt/` = `--binary -O3 --threads 1`, `vltd/` = `--binary` (what
  RTLMeter builds, g++ -Os). Cycles: E902 cmark 12 iterations: `-O3` 61.0 G, default 88.2 G (`-O3` better); EL2 dhry 1700:
  `-O3` 29.4 G, default 18.3 G; C906 memcpy 7000: `-O3` 401.9 G (28 % branch misses), default 174.3 G. The tables use the
  better of the two per design.
* Workloads: the plusargs of RTLMeter's `execute-0/<test>/_execute/cmd` with `+iterations` reduced so that Carcilator
  finishes in about a minute (E902 cmark 12, EL2 dhry 1700; C906 memcpy ran at the full 7000). Every run printed
  `TEST PASSED`.
* Design cycles: E902 5.59 M (Verilator `nba_sequent` count), EL2 594,866 (`mcycle` printed by the test), C906 2,694,375
  (`_rtlmeter_cycles.txt`).
* Unit/group counts: a copy of the generated crate with `UC[n] += 1` at the top of every `u0_n`, `dcN`, `dwN` and loop
  (`inst.sh`); run counts are exact. Verilator function counts: `perf probe -x Vsim` uprobes on `eval_act`,
  `eval_body__nba`, `nba_sequent__TOP__13`, `nba_comb__TOP__20`.

## 2. Per-design comparison

Best Verilator build per design. "x" is Carcilator / Verilator.

| design (workload) | | wall s | cycles G | instr G | IPC | branch miss | L1D miss | per design cycle: cycles / instr |
|---|---|---|---|---|---|---|---|---|
| E902 cmark x12 | Carcilator | 77.7 | 279.4 | 437.2 | 1.56 | 3.3 % | 1.96 % | 50.0 k / 78.2 k |
| | Verilator (-O3) | 16.7 | 61.0 | 175.7 | 2.88 | 0.5 % | 0.12 % | 10.9 k / 31.4 k |
| | x | 4.7 | 4.6 | 2.5 | 0.54 | 21x misses | 42x misses | |
| EL2 dhry x1700 | Carcilator | 58.5 | 211.0 | 377.2 | 1.79 | 4.6 % | 2.06 % | 355 k / 634 k |
| | Verilator (default) | 5.1 | 18.3 | 50.2 | 2.74 | 0.5 % | 0.06 % | 30.7 k / 84.4 k |
| | x | 11.5 | 11.5 | 7.5 | 0.65 | 100x misses | 190x misses | |
| C906 memcpy x7000 | Carcilator | 312.3 | 1118.5 | 676.7 | 0.61 | 20.3 % | 5.14 % | 415 k / 251 k |
| | Verilator (default) | 48.3 | 174.3 | 283.8 | 1.63 | 4.2 % | 3.36 % | 64.7 k / 105 k |
| | x | 6.5 | 6.4 | 2.4 | 0.37 | 17x misses | 3.9x misses | |
| perf192_32 (as shipped) | Carcilator | 20.0 | 72.5 | 203.4 | 2.81 | 1.1 % | 2.9 % | 72 k / 203 k |
| | Verilator | 0.34 | 1.23 | 3.51 | 2.85 | 0.06 % | 0.04 % | 1.2 k / 3.5 k |
| | x | 59 | 59 | 58 | | | | |
| perf192_32 with `bit clk` and no `initial` write of clk/cycle | Carcilator | 0.89 | 3.2-3.9 | 7.0 | 2.2 | 0.05 % | 0.08 % | 3.2-3.9 k / 7.0 k |
| | x | 2.6-3.2 | 2.6-3.2 | 2.0 | | | | |

Against the `-O3` Verilator build the EL2 ratio is 7.2x and the C906 ratio 2.8x. The brief's "synthetic static-only
designs are 1.6-2.7x faster" does not reproduce: perf192_32 is 59x slower as shipped (everything dynamic, section 3.6) and
2.6-3.2x slower once the schedule is static.

Activity per design cycle (Carcilator counters; Verilator uprobes for E902 only):

| | E902 | EL2 | C906 |
|---|---|---|---|
| units / dynamic units (static plan) | 14,810 / 53 | 18,793 / 45 | 47,714 / 35 |
| static_eval calls per cycle | 2.85 | 3.4 | 4.0 |
| unit (`u0_n`) evaluations per cycle | 2,546 (17 % of units) | 5,574 (30 %) | ~5,300 (11 %) |
| dirty-group (`dcN`) calls per cycle | 161 | 470 | ~607 |
| dirty-word (`dwN`) calls per cycle | 17.6 | 24.9 | 41.7 |
| false-loop calls per cycle / passes per call | 1.0 / 3.6 | 7.5 / 2.4 | none |
| kernel thread activations per cycle | 10.8 | 21.9 | 7.5 |
| Verilator `eval_act` / `eval_body__nba` per cycle | 10.7 / 2.8 | not measured | not measured |

E902: 78.2 k instructions per cycle over 2,546 unit evaluations is 31 instructions per evaluation; Verilator spends
31.4 k instructions per cycle on the whole design.

Memory behaviour (E902, perf stat pass B, same 12-iteration run):

| | Carcilator | Verilator | x |
|---|---|---|---|
| text size | 4.58 MB | 0.51 MB | 9 |
| L2 misses (ic+dc), total | 1,391 M | 8.7 M | 160 |
| L1i misses | 1,146 M | 243 M | 4.7 |
| L1D misses | 3.61 G | 0.085 G | 42 |
| dTLB misses | 6.8 M | 1.0 M | 6.5 |
| top-down frontend bound / retiring / backend (4-iteration run) | 51 % / 25 % / 10 % | 41 % / 33 % / 10 % | |
| max RSS | 9.4 MB | 5.0 MB | |

EL2 text is 6.0 MB against 0.9 MB. The working set fits (state is 1.3 MB bss); the code does not: every cycle runs through
megabytes of text and the core is front-end bound.

## 3. Where Carcilator's cycles go

Partition of all samples by call chain (`part.py`, `perf record -F 499 --call-graph fp` over the whole run; E902 32.8 k
samples, EL2 38.2 k, C906 21.6 k). Percent of cycles; a sample under `run_thread` is "dynamic", under a `*_loopN` is
"false loop", otherwise it is classified by its leaf.

| bucket | E902 | EL2 | C906 |
|---|---|---|---|
| dynamic processes (everything under `Kernel::run_thread`) | 12.2 | 31.7 | 2.4 |
| false combinational loop (loop function itself + the unit bodies it calls) | 20.2 | 17.6 | 0 |
| `dcN` self (dirty comb group: snapshot outputs, compare, mark dirty) | 15.5 | 17.7 | 19.9 |
| `dwN` + `run_dirty` (dirty-word dispatch) | 10.4 | 4.1 | 8.3 |
| `static_eval` self + clocked group bodies it calls (inlined comb units with their `cm` guards, NBA stage) | 19.7 | 13.2 | 45.7 |
| unit bodies `u0_*` outside loops and threads | 15.1 | 10.7 | 22.1 |
| kernel outside threads | 4.0 | 2.6 | 0.9 |
| other | 3.0 | 2.4 | 0.6 |

### 3.1 Per-unit activity bookkeeping (dirty masks, `dc`/`dw`/`cm` guards): 26 % E902, 22 % EL2, 28 % C906, plus the branch mispredicts it causes

Generator: `fast.rs`/`stat.rs` (static plan with `s.dm[]`/`s.cm[]` masks). Each comb unit that is not always active is
guarded by `if s.cm[w] & bit != 0 { s.cm[w] &= !bit; { let b = s.gN.vK; ...; u0_n(s); if s.gN.vK != b { s.dm[..] |= ..; s.cm[..] |= ..; } } }`.
Groups of units are `dcN` functions that snapshot their outputs (`let o0 = s.g0.v241; ...`), run 5-10 units and compare;
`dwN` tests 64 `dm` bits in order; `run_dirty` loops over the 27 words until quiet.

Evidence it is expensive and not just "the work":

* Unit activity sits in the middle, which is the worst case for a predictor. E902: of 14,749 units 11,918 never run, 1,050 run
  0.01-0.1 times per static_eval (8 % of all evaluations), 1,341 run 0.1-0.5 (35 %), 104 run 0.5-1 (9 %), 336 run more than
  once (48 %, the false-loop units). C906: 39,008 units never, 3,374 at 0.01-0.1 (15 %), 4,844 at 0.1-0.5 (67 %), 449 at
  0.5-1 (17 %).
* C906 branch misses are 20.3 % of branches (19.4 G, about 17 cycles each = 28-35 % of its 1118 G cycles). Sampling
  `branch-misses` (140 k samples): 57.5 % in `static_eval` itself (43 % of those on the `if s.cm[..] & bit` guard lines,
  about 0.2 % per line over hundreds of lines), 18.8 % in unit bodies, 13.4 % in `dcN`, 5.4 % in `dwN`. Verilator's default
  build misses 4.2 % on the same design. E902: 1.79 G misses, about 11 % of cycles; EL2: 2.12 G, about 17 %.
* Negative result: replacing the `dwN` 64-way bit test by `trailing_zeros` + `match` dispatch with the identical visiting
  order (hand edit `edits/dwctz.py`, 27 words rewritten, output identical) left the instruction count unchanged (438.1 G
  against 437.2 G) and was not faster (308 G cycles against 279 G, within noise). The `dw` cost is the unpredictable
  branch or jump, not the scan.

Fix (owner v8-speed6: `stat.rs`, `fast.rs`, `carc-schedule`): Verilator evaluates comb logic in levelised straight-line code
and only gates at clock-domain / cluster granularity. Gate at coarse granularity: evaluate clusters whose activity is above
about 25 % unconditionally, keep `dm`/`cm` only between clusters, and drop the per-unit output snapshot (a unit's writes are
known statically, so its consumers' bits can be set without comparing). Also merge the 1,686 `dc` and 14 k `u0` functions:
the 4.6-6 MB of text (section 2) is itself a cost. Recoverable: the 22-28 % above plus a share of the 11-35 % mispredict
cycles, so 1.3-1.7x.

### 3.2 False combinational loops iterated to a fixpoint with a whole-state snapshot: 20 % E902, 18 % EL2

`CARC_SCHED_DEBUG` prints `SCHED-LOOP size 692 glitchy true` and `SCHED-FALSELOOP size 692 nodes 2114 yes` for E902: a 692-node
strongly connected component at net granularity (`bmu_tcipif_dbus_req`, `had_ifu_inst_bkpt_dbq_req`, ... bus nets assigned
bit by bit) that is not a loop at bit granularity. The emitter produces `dc11288_loop0`: `loop { let before = (336 cloned
values); u0_106(s); ...312 units...; if before == (336 cloned values) { break } r += 1 }`.

* E902: 1.0 loop call per cycle, 3.6 passes per call, 312 units per pass: 1,141 of the 2,546 unit evaluations per cycle
  (45 %). The loop function's own samples are 15.0 % of all cycles, half on the `before` construction line and half on the
  `after` compare; its unit bodies are another 4.9 %.
* EL2: 12 loop functions (`dc13499_loop0` 4.2 % and `dc12427_loop0` 1.4 % self are the largest): 7.5 calls per cycle, 2.4
  passes per call; 5.6 % self + 11.7 % in unit bodies.
* Hand edits: one pass per call without the snapshot gives `TEST FAILED` after 0.1 s (`edits/loop1.py`); exactly four
  passes also fails (`edits/loop4.py`). The body order is not a valid topological order and sometimes needs more than four
  passes, so the fixpoint cannot be dropped without ordering the units.

Fix (owner v8-speed6, `carc-schedule` SCC handling): the FALSELOOP detector already proves the SCC acyclic at bit/field
granularity. Emit the units in that bit-level topological order and run one pass with no snapshot; for a genuine loop keep a
per-unit "changed" flag instead of the 336-value tuple. Recoverable: about 19 % of E902 cycles (1.25x) and about 15 % of EL2
(1.2x). C906 has no loop.

### 3.3 Dynamic (event-kernel) processes compiled to a BitVec CFG: 12 % E902, 32 % EL2, 2.4 % C906

Generator: `body.rs` process emitter. Every temp is a `BitVec` field of a per-process frame struct
(`w.f58.v2 = ops::bin(Bop::Add, &w.f58.v0, true, &w.f58.v1, true, 32, false)`), every NBA is
`k.nba(Box::new(move |w, k| ...))`, the frame is built by `F583::new` per activation. Every SmallVec/BitVec sample in the three
profiles is under `run_thread`; none in the static region. The "20 % SmallVec/BitVec" of the earlier EL2 profile is exactly
this (22.4 % leaf in `bitvec`/`smallvec`, 21.9 % of all cycles of it under `run_thread`).

* EL2 `p58` (the `tb_top` `always @(negedge core_clk)` console/interrupt monitor) alone is 9.7 % of all cycles: 595 k
  activations at about 34 k cycles. Leaves inside it: `BitVec::resize` 16 %, `SmallVec::drop` 16 %, `BitVec::clone` 9 %,
  `from_u64` 8 %, `bit1` 5.5 %, `sel` 4.7 %, `F583::new` 3.7 %. Next: `p59` 2.9 %, `p65`/`p78` (DCCM/ICCM `bitflip` loops,
  reasons `NbaInComb, SideEffectsInComb, LatchGlitch`) 1.8 % each, `p18733`/`p18735` (AXI memory models, `FeedsDynamic`)
  2 % each. Widths in the generated EL2 dynamic code: `bv(1)` 135 sites, `bv(64)` 50, `bv(32)` 48, `bv(39)` 32, 128-bit 16; `ops::bin`
  widths 1 (92 sites), 32 (54), 39 (8): all fit u64/u128, so BitVec is not needed for them.
* E902 threads: 12.2 % of cycles over 59.8 M activations is 570 cycles per activation (kernel 4.8, BitVec 3.7, bodies 3.2).
  `p7` retire monitor 2.6 %, `p13921` JTAG TAP `tap2_nxt_st` 2.5 %, `clk`/`jclk` generators 2.2 + 0.9 %; 33 gpio
  tri-state processes (`b_pad_gpio_porta`, reasons `Incomplete`/`FeedsDynamic`) are small each.
* Removing the `#15000` before `$finish` in `tb_top.sv` does not make `p58` static: its reason changes from `Suspends`
  to `Incomplete` and the run time is unchanged (56.8 s against 58.5 s).

Fix (owner: `body.rs` thread emitter, outside v8-speed6 and v8-size4): (1) emit dynamic bodies with native `u64`/`u128`
(`[u64;N]` above 128 bits) for two-state values of known width, BitVec only for 4-state or wide; (2) typed NBA queue entries
instead of `Box<dyn FnOnce>`; (3) split the rare suspending path of a process from its common path so the common path is a
static clocked unit; (4) keep one frame per thread. Recoverable: about three quarters of the share: EL2 about 24 % (1.3x),
E902 about 9 % (1.1x), C906 about 2 %.

### 3.4 Instruction volume and code footprint of the unit work itself

After removing 3.1-3.3 the E902 remainder (`static_eval` inlined bodies + `u0_*` bodies) is 34.8 % of cycles, about 97 G
cycles or 17.4 k cycles per design cycle, against Verilator's whole 10.9 k. Carcilator runs 2,546 unit evaluations per
cycle at 31 instructions each (call, prologue, loads of `s.gN.vK`, compare-and-mark). Text is 9x and L2 misses 160x
Verilator's (section 2): the units are too many small out-of-line functions.

* Compiler flags are a minor lever: the E902 crate rebuilt with `opt-level=3`, `codegen-units=1` and `target-cpu=native`
  together takes 258.6 G cycles against 279.4 G (-7 %) and 23 % fewer instructions; each alone: cgu1 286 G, O3 302 G,
  native 293 G, all within noise of baseline. Not worth a default change.

### 3.5 Kernel overhead per activation

Kernel work outside `run_thread` is 4.0 % (E902), 2.6 % (EL2), 0.9 % (C906). Per activation including the process body:
E902 570 cycles, EL2 5.1 k cycles, C906 1.3 k cycles. It is no longer first order; the earlier "57 % in notify" finding is
gone with the static plan. perf192_32 as shipped is the exception (section 3.6).

### 3.6 Micro benchmark perf192_32

* As shipped it is 59x slower than Verilator because the whole design is dynamic: `initial begin clk = 0; cycle = 0; r0 = ..`
  plus `always #5 clk = ~clk` give `clk` two exempt writers, so the `Conflict(ProceduralShared)` rule marks both dynamic, and
  the retry loop (the log shows 194 `carc-native: schedule has` lines, one more dynamic unit each) makes every `r_i` unit
  dynamic through the same conflict (the exemption needs exactly one exempt writer). 193 threads wait on `@(posedge
  clk)`: 197 activations per clock, `notify_now` 27 % walking 193 waiters per notify (386 M waiter checks), `malloc/free`
  7 %. Owner `carc-schedule/src/build.rs` conflict handling (v8-speed6): do not iterate the demotion of units whose only
  conflict was with a writer that became dynamic for an unrelated variable.
* Declaring `bit clk` and dropping `clk = 0; cycle = 0;` from the `initial` makes the plan static (1 dynamic unit) and the
  run 2.6-3.2x slower than Verilator: 54 % of cycles are `static_eval`'s input-change shadows. Every variable the static
  region reads gets `if s.vN != s.ipN { s.ipN = s.vN; moved = true; }` at the top and `s.ipN = s.vN;` at the bottom of every call,
  including all 192 `r_i` that only static units write. Hand edit removing those lines for every variable but `clk` (193
  compares and 384 refreshes removed; output `sum=76ff3c29` identical): 1.82 G cycles against 3.2-3.9 G, i.e. 1.5x
  slower than Verilator instead of 2.6-3.2x. In E902 this machinery is only 2.5 % of `static_eval`'s own samples. Owner
  `stat.rs`: create an `ip` shadow only for variables that have a writer outside the static region.

## 4. Ranked causes

Cycle shares from section 3. "Speedup" is 1 / (1 - share) if the share were removed entirely; the realistic fix recovers
less (text above).

| rank | cause | E902 | EL2 | C906 | speedup if removed (E902 / EL2 / C906) | owner |
|---|---|---|---|---|---|---|
| 1 | per-unit dirty bookkeeping and guard mispredicts (3.1) | 26 % (mispredicts 11 %, overlapping) | 22 % (17 %) | 28 % (28-35 %) | 1.35 / 1.28 / 1.4-2.0 | v8-speed6 (`stat.rs`, `fast.rs`) |
| 2 | false-loop fixpoint with state snapshot (3.2) | 20 % | 18 % | 0 | 1.25 / 1.2 / 1.0 | v8-speed6 (`carc-schedule`) |
| 3 | dynamic processes as BitVec CFG, boxed NBAs (3.3) | 12 % | 32 % | 2.4 % | 1.14 / 1.46 / 1.02 | `body.rs` thread emitter (unowned) |
| 4 | unit count and code footprint, front-end bound (3.4, section 2) | inside 1 and the unit work | | | | v8-speed6 + v8-size4 |
| 5 | compiler flags (3.4) | 7 % | not measured | not measured | 1.07 | `carc-codegen-native/src/lib.rs` |
| 6 | spurious `ip` input shadows (3.6) | 0.5 % | small | small | micro 2.1 | v8-speed6 (`stat.rs`) |
| 7 | all-dynamic fallback from a `ProceduralShared` retry cascade (3.6) | no | no | no | micro 59 | v8-speed6 (`carc-schedule`) |

What is left after 1-3 is the design's own logic: E902 about 35 % of cycles, EL2 about 24 %, C906 about 68 %.

## 5. What it takes to reach 1x and 10x Verilator, single thread

Carcilator needs 4.6x fewer cycles on E902, 11.5x on EL2 and 6.4x on C906 for parity with the best Verilator build.

* Removing causes 1-3 completely (an upper bound): E902 keeps 42 % of its cycles, a 2.4x speedup that leaves it 1.9x
  slower than Verilator; EL2 keeps 29 %, 3.5x faster, still 3.3x slower; C906 keeps 69 %, 1.44x faster (more if the
  mispredicts go too), still about 4.4x slower. So the three fixes are necessary and not sufficient.
* Parity also needs the unit work itself to get cheaper: E902 spends 31 instructions and about 40 cycles per unit evaluation
  where Verilator's straight-line code spends a handful. That means evaluating clusters as one straight-line function (merge
  `u0_*` and `dc*` into some hundreds of cluster functions, values in locals, one store per net, no per-unit call or
  snapshot) and getting the hot text near 1 MB so it lives in L2. This is a change of the static plan's shape from "many tiny
  guarded functions" to "levelised clusters evaluated unconditionally, activity gating only at module or clock-domain
  level". Realistic result with that and 1-3: 1-1.5x of Verilator on E902/C906-like designs; EL2 stays limited by its
  dynamic share until the thread emitter lands.
* 10x faster than Verilator is not reachable by removing overhead: Verilator already runs at 2-3 IPC with 0.5 MB of text
  and under 1 % mispredicts. It needs fewer instructions than Verilator, which only skipping work gives: E902 runs 17 % of
  its units per cycle and C906 11 %, so a cheap, predictable, coarse activity scheme (module granularity, idle-core
  detection, memory arrays not re-evaluated) can in principle execute fewer instructions than full-eval Verilator. Today the
  per-unit gating costs more than it saves (3.1). Multithreading is out of scope.

## 6. Reproducing

```
tools/perf-profile/gen.sh <e902|el2|c906>          # generate + build with frame pointers and line tables
tools/perf-profile/vbuild.sh, vbuildd.sh           # Verilator -O3 --threads 1 / default builds
tools/perf-profile/runv.sh, runc.sh                # perf stat runs (Verilator / Carcilator)
tools/perf-profile/rec.sh, recbm.sh                # perf record cycles / branch-misses with call graphs
python3 owner.py <data>; cat.py; hot.py; thr.py    # attribution by owner, source line category, thread
tools/perf-profile/inst.sh <name>                  # counters patched into the generated crate
tools/perf-profile/exp.sh <name> <edit>            # hand-edited generated main.rs experiments (edits/*.py)
```
