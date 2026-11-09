# v8-vx3: Vortex mini state footprint (L1d fills)

Lane v8-vx3, branch `lane/v8-vx3` from integ/v61 a7022773. CPUs 22-31, everything under `/mnt/ssd/carc-lanes/v8-vx3`.
Instructions and L1d fills (`ls_dmnd_fills_from_sys.all:u`) are deterministic to well under 1 %; cycles move by 3-8 %
with the other lanes' load (the box was never quiet), so every verdict below is on instructions and fills, with
cycles shown beside them.

## 0. Result in one paragraph

Vortex keeps 5-6x more scalar variables in memory than Verilator (8 980 live ones against Verilator's roughly 1 550),
most of them the copies a hierarchy makes at every port. `carc_opt::gate` (wire substitution, off by default since
v8-gate) removes 3 300 of them. On a design whose state is between 64 KB and 256 KB it is now on by default: **Vortex mini
sgemm L1d fills -29 %, cycles -7 %, instructions -0.6 %** (harness CPU time 28.06 s -> 26.80 s, Verilator 23.67 s,
1.19x -> 1.13x), hello fills -30 %, BlackParrot 1x1 instructions -3.1 % and fills -11 %. Designs outside the window
generate the same code as before (EL2, E902, OpenTitan, XiangShan: instruction counts equal to the digit). The
other levers the brief names (wide fusion locals, hot/cold field order, cluster size) were measured and are neutral or
worse; the field order that is already in the tree is worth 23 % of the fills.

## 1. Diagnosis

Reducer: `+iterations=1` (1.4 M simulated cycles), Vortex mini sgemm, `perf record -e ibs_op/cnt_ctl=1/ -d` at
period 200 000 under `setarch -R`, data addresses mapped to the fields of the state struct with an offset table
(generated for the experiment by a script that inserts `offset_of!` entries into a copy of the generated crate; the
crate was rebuilt with the same flags). `World` is 1.2 MB (the state `D0` is 113.5 KB of it, the rest `WI0`, 1 MB of
instance memories, which are cold). Scripts: `tools/{mapinsert,ana,ana2,cen,structsz}.py` under the lane dir (not kept in the repo).

### 1.1 Where the fills are (base build, same split as v8-vx2)

| region | share of memory ops | share of L1d-miss samples |
|---|---:|---:|
| group `g3` (1 500 fields, 50.5 KB: 757 wide scalars + arrays 43 KB, 649 narrow 6 KB) | 20.7 % | **49.9 %** |
| stack / other (the 9 KB under `World`: frames of `crun`, `dc*`) | 46.2 % | 23.0 % |
| `g2`, `g1`, `g0`, `g4`, `g5`, `g6`, `g7`, scalars `D` | 4-8 % each | 0.6-6 % each |

By code: comb clusters `dc*` 46.5 % of ops / 39.2 % of misses, clocked dispatch `crun0/1` 21.3 % / 25.4 %,
`static_eval` 4.9 % / 14.2 % (clock and trigger variables: a few dozen cold single lines scattered over the groups,
`rn`, `pm`, `tp1..4`).

**Who touches `g3`'s hot values.** The top fields (30-70 miss samples each) are 64-128 byte wide values written by a
`dc` cluster and read by the same cluster and by `crun0`/`crun1` (the clocked arms that sample them), 3-4 readers each; the
profile is flat over about 670 touched wide fields, none owns more than 1.3 % of the misses. No hot-spot to fix.

### 1.2 What the state is made of (generator census, `CARC_STATE_CENSUS=<file>`, new)

A line per top variable: width, clusters that write and read it, clocked writers/readers, whether it is a fusion
local. Before any change (9 709 written variables):

| | variables | bytes |
|---|---:|---:|
| non-array, non-local, live | 5 325 | 36 KB |
| of which comb-written, read by comb (`W:comb R:comb`) | 2 606 | 20 KB |
| comb-written, read by clocked units | 660 | 5 KB |
| clocked-written (registers) | 1 315 | 9 KB |
| written by one cluster, read in that same cluster only, > 128 bit (so not a fusion local) | 310 | 15 KB |

(That table is after dead-field removal; the census before the gate pass counts 8 980 live non-array variables, 59 KB.)

Wide intermediates leaving their cluster: of the wide (> 64 bit) comb-written variables 310 are read in the writer's
cluster only (15 KB), 109 by clocked units only, about 150 by a later cluster (next cluster: 76, within 2: 32, within
16: 25, farther: 40), 173 are written in pieces by several clusters (slice writers of pipeline registers).

### 1.3 Verilator's equivalent state

`sizeof(Vsim___024root)` = 71 232 B, the 97 interface instances 64-128 B each, the 4 `fpnew` 1 152 B each (compiled
a probe against `obj_dir`). Members of the root header by kind: 45.7 KB unpacked arrays (RAMs, register files), **10.6 KB
of scalars and wides**: 1 151 CData, 56 IData, 70 SData, 63 QData (2 KB) and 214 `VlWide` (8.5 KB). Ours: 91.6 KB in the
tracked struct before the change (69 KB after): 8 733 byte-size-or-wider `v` fields (15.9 KB narrow), 1 196 wide ones
(69 KB incl. arrays), `re` padding 3.5 KB, `n` shadows 1.8 KB, `sn` 0.8 KB.
Verilator lays the root out as a flat struct sorted by size class (`V3VariableOrder.cpp:190-250`, already read by
v8-layout); it does not separate hot from cold either. Its advantage is the number of variables: names present in
Verilator's headers are 880 of ours; **7 189 narrow + 909 wide (38 KB) variables of ours exist in no Verilator
header**. The wide ones are `data_in`/`data_out`/`req_data`/`rsp_data` buses between modules: V3Inline + V3Gate fold them.

### 1.4 The cliff

Zen 4 L1d is 32 KB. Fills per simulated cycle: ours 725, Verilator 56-100 (v8-vx2: 913 M against 79 M). A state swept
every cycle that exceeds the cache fills every line every cycle under LRU; Verilator's scalar working set is about
10 KB plus the touched parts of its arrays. The target is therefore the number of stored variables, not their order.

## 2. What was tried (Vortex mini sgemm `+iterations=1`, min of 2-3, same generator binary unless noted)

| change | instructions | cycles | fills | verdict |
|---|---:|---:|---:|---|
| base (integ/v61) | 74.48 G | 39.5 G | 1 017 M | |
| fusion locals up to 4 096 bit (`CARC_FUSE_MAX_BITS=65536`, knob added, default 128) | 73.69 G | 42.2 G | 1 042 M | no gain: the cluster function's stack array replaces the state array. Repeated on top of the final gate: 74.02 G, 665 M vs 672 M (neutral) |
| `CARC_LAYOUT=old` (declaration order, on the final build) | 74.27 G | 32.4 G | 824 M vs 672 M | the existing use-ordered layout is worth **-23 % fills**; keep |
| cluster size 16 / 48 / 64 steps (`CARC_CLUSTER`, final gate build) | 68.9 / 80.8 / 94.2 G | 33.6 / 34.5 / 35.8 G (32: 31.9 G) | 709 / 669 / 672 M | fills do not depend on the cluster boundary; 32 stays |
| gate, full (`CARC_GATE=1`, DUP 2) | 77.39 G | 37.6 G | 777 M | +3.9 % instructions |
| gate, copies + one-site expressions (**kept**, "big" mode) | 74.07 G | 31.9-32.1 G | 669 M | **-0.5 % instr, -29 % fills** |
| gate, whole-variable copies and constants only (`CARC_GATE=copy`) | 74.85 G | 33.9 G | 838 M | two thirds of the gain |

The gate result in other designs, which fixed the rule of when to enable it:

| design | gate big mode vs off | |
|---|---|---|
| VeeR-EL2 dhry (state 33.9 KB) | instructions **+28.6 %**, cycles +17 %, fills -53 % | loses; copy mode alone +3.1 % instr, fills +13 % |
| BlackParrot 1x1 dhry (192 KB) | instructions -3.1 %, fills -11 % | wins |
| Vortex mini (96 KB) | see above | wins |
| OpenTitan hello (397 KB, split) | instructions **+9.7 %**, cycles +9 %, fills -3 % | loses; copy mode -0.4 % instr (neutral) |
| XiangShan mini-chisel6 dhry (811 KB) | instructions +2.5 %, cycles -1.6 %, fills -24 % | mixed (build 3x slower: 746 s against 253 s) |

The folded one-site expressions lose the value-change cutoff at the wire (v8-gate saw +22 % on E902). A design whose
state already lives in the L1d (EL2, 34 KB) only pays for it; one far beyond the L2 (OpenTitan) does not get its L1d
back either. So the pass is on only when the state is between **64 KB and 256 KB** (`gate::BIG_STATE_BYTES`,
`HUGE_STATE_BYTES`), thresholds placed between EL2/Vortex and BlackParrot/OpenTitan: two points on each side, not a
fitted curve. `CARC_GATE=big|copy|1` forces a mode, `CARC_NO_GATE=1` switches it off, `CARC_GATE_CENSUS=1` prints the
state size and mode chosen.

## 3. Changes

| commit | change | switch | test |
|---|---|---|---|
| "gate: modes by state size ..." and the two follow-ups | the gate pass is on by default for a design with a 64 KB..256 KB state (`gate::decide`, `state_bytes` of the first emission); modes Off / Copy / Big / Full; `carc_opt::gate` learns `whole_only` (copy mode: selects count as arithmetic, a single read site no longer lets arithmetic through); `CARC_FUSE_MAX_BITS` (default 128, unchanged); `CARC_STATE_CENSUS` | `CARC_NO_GATE=1`, `CARC_GATE=copy\|big\|1` | `tests/gate.rs::the_modes_fold_nested_amounts_and_the_default_is_off_for_a_small_state` (native == interpreter in every mode, copy < off, big < copy, default == off on a small state; first form of the test, with copy mode as the default, was seen red with the default forced off: `units 13 -> 13`), `gate::tests::the_state_size_counts_scalars_and_arrays`, `carc-opt` gate test input updated |

Code-identical elsewhere: with the window, VeeR-EL2, XuanTie-E902, OpenTitan and XiangShan mini generate the same
code as the base (equal instruction counts below).

## 4. Measurements (base = integ/v61 a7022773 build; after = this branch; both rebuilt; stdout equal to Verilator's in every run except BlackParrot's known banner order)

`perf stat -e instructions:u,cycles:u,ls_dmnd_fills_from_sys.all:u`, one pinned CPU, min of 3, interleaved with the
Verilator `Vsim`; cycles are noisy (other lanes), instructions and fills are not. Verilator column: same counters.

| design / test | | instructions G | cycles G | L1d fills M |
|---|---|---:|---:|---:|
| **Vortex mini sgemm** (`+iterations=3`) | base | 223.421 | 103.31 | 2 844 |
| | after | **222.187** | **96.25** | **2 012** |
| | Verilator | 250.402 | 87.80 | 207 |
| Vortex mini hello | base | 1.322 | 0.607 | 18.9 |
| | after | 1.314 | 0.581 | 13.2 |
| | Verilator | 2.413 | 0.836 | 2.6 |
| BlackParrot 1x1 dhry | base | 330.048 | 141.24 | 2 380 |
| | after | 319.956 | 141.02 | 2 123 |
| | Verilator | 246.280 | 84.74 | 375 |
| VeeR-EL2 dhry | base | 389.133 | 130.69 | 598 |
| | after | 389.133 | 130.53 | 607 |
| | Verilator | 498.058 | 182.27 | 92 |
| XuanTie-E902 cmark | base | 1201.903 | 414.46 | 224 |
| | after | 1201.903 | 410.09 | 205 |
| | Verilator | 1713.260 | 621.72 | 402 |
| OpenTitan hello | base | 15.738 | 6.55 | 134.8 |
| | after | 15.738 | 6.45 | 135.9 |
| | Verilator | 78.234 | 42.24 | 285 |
| XiangShan mini-chisel6 dhry | base | 217.303 | 291.55 | 2 551 |
| | after | 217.303 | 257.13 | 2 272 |
| | Verilator | 263.580 | 431.50 | 6 746 |

(XiangShan and EL2/E902/OpenTitan: the instruction counts are equal to the digit, the cycle differences are load noise.)

Harness CPU time (`tools/bench/rtlmeter_carc.py`, Verilator's `Vsim` back to back): Vortex mini sgemm 28.06 s -> **26.80 s**
(Verilator 23.67 s: 1.19x -> 1.13x), BlackParrot 52.88 s -> 41.65 s (Verilator 30.44 s -> 22.78 s, same box state; 1.74x -> 1.83x
is load noise on the Verilator side, instructions and fills above are the fair comparison). Build time and memory,
Vortex: 33.5 s / 2 700 MB -> 36.0 s / 2 460 MB; BlackParrot 116 s / 7 058 MB -> 104 s / 6 829 MB.

Vortex is still at 2.0 G fills against Verilator's 0.2 G: IPC 2.31 against 2.85. The remaining gap is the live wide
values (27.5 KB of non-array wide scalars) that Verilator keeps as expression temporaries.

## 5. Checks

* Scheduling-filter regress (401 tests, `-j 4`): interpreter 268 pass, **0 pass->fail** against `docs/regress-status-v2.tsv`
  (1 fail->pass); native 284 pass, **0 pass->fail** against `docs/regress-status-native.tsv` (1 fail->pass). (Those
  tests are tiny: the new default does not engage on them.)
* `cargo test --release -p carc-codegen-native -p carc-analyze --no-fail-fast`: 561 passed, 0 failed; `carc-opt` gate
  tests pass; `cargo fmt --all --check` and clippy (`-D warnings`, the workspace set of the brief): clean.

## 6. Not done, leads

* **Wide intermediates as true temporaries.** What Verilator does and the stack-array local does not (measured above):
  an expression that is consumed by one reader as a value, kept in registers. 127 + 103 wide variables (8.5 KB) are read
  in their writer's cluster only; the fusion local is a stack array that LLVM does not turn into registers, which is why
  allowing wide locals is neutral. Emitting such values as chains of `[u64; N]` function results (or SROA-friendly
  scalar limbs for N <= 8) is the next lever.
* The 173 wide variables written in pieces by several clusters (5.6 KB) and the 87 comb-written wide values only clocked
  units read (3.7 KB) have no cheap fix.
* The gate window is two data points on each side. A design between 34 KB and 64 KB or between 192 KB and 400 KB is a guess;
  the pass costs generation time (+37 % on OpenTitan gen-only, 3x rustc time on XiangShan mini).
* Not tried: stack-frame reduction of `crun0/1` (the 9 KB stack region is 23 % of the miss samples).
