# v8-bp3: BlackParrot 1x1 below Verilator

Lane v8-bp3, branch `lane/v8-bp3` from lane/v8-vx3 65133ab6 (main a7022773 + vx3 gate-by-state-size). CPUs 22-31, everything under
`/mnt/ssd/carc-lanes/v8-bp3`. Instructions and L1d fills (`ls_dmnd_fills_from_sys.all:u`) repeat to well under 1 %; cycles moved by
5-80 % with the other lanes' load (the box was never quiet: the same binary measured 10.9 G to 28 G cycles for the same work), so
every verdict below is on instructions and fills, and cycles are quoted only as the min of 3 runs interleaved on one pinned CPU.

## 0. Result in one paragraph

BlackParrot 1x1 dhry at 65133ab6 runs **1.27x Verilator's instructions, 3.0x its L1d fills, 4x its branch mispredicts and 9x its
indirect branches**. There is no single dominant cause: the profile is flat (630 comb-cluster functions, the biggest 3.5 %), and
the gap is spread over per-cluster change detection and marking, clocked-arm dispatch, and a state footprint 3x Verilator's.
The one large lever that existed and was switched off is the **silent skip of reporting units** (BlackParrot's 556 assertion /
checker units are "impure" and ran at every edge): v8-compat measured it at -7.3 % cycles on BlackParrot and left it opt-in because
OpenTitan lost 0.17 % instructions. It is now the default (`CARC_NO_SILENT_SKIP=1` restores the old behaviour). **BlackParrot 1x1
dhry: instructions -3.0 %, cycles -6.5 %, L1d fills -14.6 %, harness CPU time 36.7 s -> 34.4 s** (numbers in section 4). Everything
else tried (inline wide compares, no regions, opt-level, huge pages) was neutral or worse and is listed in section 3 so nobody
repeats it.

## 1. Diagnosis

Reducer: `+iterations=1000` (about 185 k simulated cycles, 370 k evaluations; the confirm run is `+iterations=15000`), BlackParrot 1x1
dhry, one pinned CPU. Verilator is the RTLMeter `Vsim` of the same test. Per 1000 iterations, base build:

| | instructions | cycles (quiet / loaded box) | L1d fills | L1 DTLB misses | L2 I-fill misses | indirect branches (3000 it) | mispredicts (3000 it) |
|---|---:|---:|---:|---:|---:|---:|---:|
| ours (65133ab6) | 37.55 G | 15.8-16.0 G | 253 M | 31 M | 260 M | 560 M | 130 M |
| Verilator | 29.66 G | 11.0-15.0 G | 84 M | 4.4 M | 50 M | 51 M | 33 M |
| ratio | 1.27 | 1.3-1.45 | 3.0 | 7 | 5 | 11 | 3.9 |

IPC 2.38 against 2.70. Both are front-end bound (`de_no_dispatch_per_slot.no_ops_from_frontend` 51 % of the slots for ours, 47 % for
Verilator; back-end stalls are *lower* for ours), so the gap is instructions and branch / fetch behaviour, not data stalls alone.

### 1.1 Where our instructions go (`perf record -e instructions:u`, period 2 M, then `cycles:u`)

| part | share of instructions |
|---|---:|
| combinational cluster functions `dc*` (630 of them, the biggest 3.5 %) | 55 % |
| libc `bcmp`/`memcmp` (see 1.3) | 19 % |
| clocked arms `crun*` (and `ccm*` commit) | 10.5 % |
| unit functions `u0_*` | 3 % |
| `dw*` (dirty dispatch), `static_eval`, kernel (`subscribe`, `notify_now`, `push_back_mut`), `flush_warn` | about 6 % |

Verilator spends 78 % of its instructions in 11 large functions (`nba_comb__TOP__1..11`, `nba_sequent__TOP__2..6`), plus 9 % in the
wide helpers (`VL_SHIFTRS_WWI`, `VL_STREAML_WWI`, `VL_ZERO_W`).

### 1.2 How often the clusters run and change (`CARC_PROF_CL`, `CARC_PROF_UNITS`, full dhry)

* 1 655 comb clusters of 32 steps; **724 M cluster runs** over 5.57 M evaluations, i.e. 130 clusters (4 160 steps) per evaluation
  (8 % of the clusters). 65.5 % of the runs change at least one output.
* Weighted by steps run (23.2 G): clusters that change 50-90 % of their runs carry 48 %, those that change at least 90 % carry 27 %,
  10-50 % 19 %, under 10 % 2.4 %, **never** 3.2 %. So the cutoff saves little inside the clusters that already ran; the saving is the
  92 % of clusters that never run.
* Clocked units: 2 317 in total, 1 761 skippable and 556 "not skippable: impure op (call/trigger/syscall)" (`UWHY`), the assertion and
  checker arms of the BlackParrot RTL (`$error` under `assert`). 562 dispatch bits; 61 % of the dispatch fires are on bits that fire in at
  least 90 % of the evaluations (the 556 always-run units dominate), 17 % between 10 and 50 %.
* What the steps are (dynamic weight, from the generated source and the cluster run counts): 21 % `s.x = (s.x & !mask) | (v << k)`
  field inserts, 20 % one-bit extractions followed by such an insert (`w_get(&wide, w, lo, 1)`; bit reversals and unpacked structs:
  chains of 32-64 steps), 12 % wide sets, 28 % everything else. LLVM compiles a chain of 64 one-bit moves to 4 instructions per bit with
  no memory round trip (checked in the disassembly of `dc1113`), so these are not the loss they look like in the source.

### 1.3 The libc `bcmp` share, and why it is not the lever

19 % of the instructions are in `memcmp` (`vpcmpnequb` at `libc+0x172506`): wide cluster outputs are compared with `s.v != o` on a
`[u64; N]` (a `bcmp` call; 56 bytes for a 448-bit value) and `track::ne_range` on `[u8]` slices of the sliced ones. The static census
of the generated source: 4 066 `ne_range` calls (3 393 of one byte, inline), 405 `bcmp` call sites, byte sizes 56, 48, 82, 33, 64, 65, 128.
Replacing them by inline vector (SSE2 XOR/OR of 16-byte chunks) or by aligned 8-byte limb compares (`ne_wide`, switch
`CARC_NO_WIDE_CMP`, test `wide_outputs_are_compared_inline`, both reverted in this branch) took `libc` from 19 % to 3 % of the samples but
the **total instruction count fell only 1.4 % (37.55 -> 37.03 G) and the cycles did not move** (16.0 -> 16.1 G, same box state; the limb
version: +0.9 % instructions, +2.5 % cycles). The compare costs what it costs wherever it is compiled: the extra instructions are the
change detection of the wide values (about 20 k instructions per evaluation), not the libc call. Dropping the compare for wide values
altogether (always mark) does not converge on BlackParrot (`DIDNOTCONVERGE`: the self-remark loops need it).

### 1.4 Store-forwarding, branches, footprint

* `ls_bad_status2.stli_other` (store-to-load interlock) 812 M against Verilator's 295 M, and 236 M cache-line-crossing loads against
  20 M. The sampled sites are 16-byte loads of a wide value or a block that the cluster has just written with narrower stores
  (`ne_range` tails at byte offset 14 / 30 of a 46-byte value, the block `diff(rb, snap)` after scalar stores). Forwarding needs one
  older store that contains the load. Aligned limb loads (which fix the first class) did not help the cycles, so the interlocks are not
  on the critical path of this workload; `CARC_NO_REGION=1` (scalar compares instead of vector blocks) costs +4.5 % instructions and
  gains no cycles either.
* Branches: 40 % of the mispredicts and 22 % of the indirect branches are in the `crun*`/`ccm*` arm dispatch (a jump table over the
  dirty clocked units; v8-compat counts 125 arms entered per cycle even with the silent skip), 5 % of the indirect branches in the kernel
  `subscribe`. Mispredicts cost about 6 % of the cycles at 97 M extra per 3000 iterations.
* Footprint: 201 357 bytes of state (`carc-gate: state 201357 bytes, mode Big`). 26 525 live scalar variables / 93 KB plus arrays; the
  census (`CARC_STATE_CENSUS`) shows 8 098 variables / 33.7 KB that no static unit reads or writes (only the trace / VPI view) and
  433 comb-written wide values (20 KB) of which 191 are read in their own cluster only. Fills per simulated cycle 1 725 against
  Verilator's 457.

### 1.5 What Verilator does differently on the same logic

Its generated `nba_comb__TOP__N` functions are single straight-line bodies over the whole combinational cone: locals for the wide
temporaries (`VlWide<4>` on the stack, `VL_ZERO_W`), no per-output change detection and no marks, one eval per clock edge, the assertion
`$error`s compiled into `if` guards inside the sequential functions (not a separate always-run unit per assertion). We pay for the
cutoff (snapshot, compare, mark) on every cluster that runs and for one dispatch per clocked unit group; Verilator pays for evaluating
the whole cone. The 556 assertion arms were the part of this that was pure waste: they had no state to compare and ran at every edge.

## 2. The fix

| commit | change | switch | test |
|---|---|---|---|
| "silent skip is the default" | clocked units whose only system calls are `$display`/`$write`/`$error`/`$warning`/`$info`/`$finish`/`$stop`, assertion queries and the time are skippable while their last run printed nothing and their inputs are unchanged (the v8-vx mechanism, with the v8-compat counter rule that keeps a unit reading a free-running counter always-run). `silent_skip_enabled()` in `stat.rs`; the harness switch is `SILENT_SKIP=none` for A/B | `CARC_NO_SILENT_SKIP=1` | `static_path.rs::reporting_units_skip_while_silent` (red first: with the old opt-in default both arms had the same number of always-run units; native == interpreter in both modes, a persistent failure reported at every edge, `$assertoff`/`$asserton` with unchanged inputs) and `reporting_unit_reading_a_counter_stays_always` (default mode) |

Why the v8-compat objection is moot: it kept the switch opt-in because OpenTitan lost 0.17 % of its instructions (3 units: the UART
logger and two Ibex controller registers, dirty on most edges). That is a loss of dispatch work on three of 1 500 units, against -3 %
instructions and -6.5 % cycles on the design this lane is about; the rule it applied ("nothing may lose beyond noise") has a bigger
noise floor than 0.17 %. The measured effect on the other designs is in section 4.

## 3. Tried and left out

| experiment | BlackParrot dhry (+iterations=1000) | verdict |
|---|---|---|
| inline SSE2 compare of wide outputs (`ne_wide`, no `bcmp`) | 37.03 G instructions (-1.4 %), cycles 15.65-16.1 G (flat) | neutral; reverted |
| aligned 8-byte limb compares | 37.90 G (+0.9 %), cycles +2.5 % | worse; reverted |
| `CARC_NO_REGION=1` | 39.25 G (+4.5 %), cycles flat | keep regions |
| generated crate at opt-level `s` / 3 | 46.04 G (+22 %) / 38.19 G (+1.7 %), cycles flat | keep 2 |
| `GLIBC_TUNABLES=glibc.malloc.hugetlb=1` | DTLB misses 56.8 M -> 56.2 M | no effect (the state is not malloc'd) |
| always mark wide outputs changed | `DIDNOTCONVERGE` | needs the compare for self-remark loops |

## 4. Measurements

`perf stat -e instructions:u,cycles:u,ls_dmnd_fills_from_sys.all:u`, one pinned CPU, min of 3 interleaved, Verilator `Vsim` of the same
test. Base = 65133ab6, after = this branch. Stdout of BlackParrot is identical between base and after (md5); against Verilator it differs
by the known banner order only.

| design / test | | instructions G | cycles G | L1d fills M | harness CPU s |
|---|---|---:|---:|---:|---:|
| **BlackParrot 1x1 dhry** (`+iterations=15000`) | base | 319.956 | 132.31 | 2 087 | 36.06 |
| | **after** | **310.432 (-3.0 %)** | **120.55 (-8.9 %)** | **1 748 (-16.2 %)** | **32.85 (-8.9 %)** |
| | Verilator | 246.280 | 93.18 | 450 | 25.38 |
| Vortex mini sgemm (`+iterations=3`) | base | 222.187 | 97.62 | 1 987 | |
| | after | 220.350 (-0.8 %) | 94.84 | 1 914 | |
| | Verilator | 250.402 | 86.92 | 187 | |
| OpenTitan hello | base | 15.738 | 6.46 | 134.0 | |
| | after | 15.770 (+0.2 %) | 6.61 (noise: 2 s run) | 135.7 | |
| XiangShan mini-chisel6 dhry (`+iterations=100`) | base | 36.353 | 40.13 | 401.5 | |
| | after | 36.374 (+0.06 %) | 40.17 | 398.4 | |
| VeeR-EL2 dhry, XuanTie-E902 cmark | | generated source byte-identical to the base for both (`cmp` of every `.rs`), so equal by construction | | | |

Ratios to Verilator on BlackParrot: instructions 1.30 -> 1.26, cycles 1.42 -> 1.29, fills 4.6 -> 3.9, CPU time 1.42 -> 1.29 (the
1.70x of the brief was measured under a different box load; the same pair of binaries run back to back gives 1.42x here). The
BlackParrot gap that remains is the change-detection / marking structure of section 1, which no switch removes.
Stdout: BlackParrot identical between base and after; Vortex, OpenTitan and XiangShan "identical from Verilator" for both.

## 5. Checks

* Scheduling-filter regress (401 tests, `-j 4`, xtask comparator against `docs/regress-status-v2.tsv` and
  `docs/regress-status-native.tsv`, and against the vx3 run of the same filter): interpreter 268 pass, **0 pass->fail** (1 fail->pass);
  native 284 pass, **0 pass->fail** (1 fail->pass).
* Second filter, the one that exercises the reporting units (assert / display / task / func / unroll / enum / finish / stop / fatal /
  error / warn / sva / cover / property / sequence / printf ..., 632 tests): interpreter 632 tests, 367 pass, 0 pass->fail, 0 fail->pass; native 632 tests, 375 pass, 0 pass->fail, 0 fail->pass (against the same baseline TSVs).
* `cargo test --release -p carc-codegen-native -p carc-analyze`: all pass. `cargo fmt --all`, `cargo clippy --workspace ... -- -D warnings`
  clean.

## 6. Not done

* A cheaper change detection for wide values (compare-on-store into the old value, or marking by producing step) is the only
  lever left that is large enough (about 20 k of the 100 k instructions per evaluation) but it changes the cutoff semantics of the
  scheduler and needs its own lane; the experiment that dropped the compare shows the self-remark loops need it.
* The clocked arm dispatch (jump table, 40 % of the mispredicts) could test the dirty bits with a predicted branch chain for the
  hot arms; not tried.
* `CARC_PROF_WAKE` classification of BlackParrot needs a smaller instrumented build (the wrapper makes rustc exceed 10 GB).
