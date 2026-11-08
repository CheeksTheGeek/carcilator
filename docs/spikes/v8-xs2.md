# v8-xs2: XiangShan clocked units (decoded register-file writes, in-place stores, profile builds)

Lane v8-xs2, 2026-11-07, branch `lane/v8-xs2` from `lane/v8-xs` (0e12929). Harness `tools/bench/rtlmeter_carc.py`
`NATIVE_ONLY=1`, test `dhry`, CPUs 12-21 shared with the other lanes. **Instructions are the stable column**
(`perf stat -e instructions:u` agrees to 1e-6 between identical runs; cycles moved by 30-40 % between identical runs here
because the SMT siblings of these CPUs run other lanes' builds), so every decision below is read off the instructions of the
same binary with generation-time switches. Cycles are reported as min/median of alternating-order rounds only as a check
that nothing got slower.

## 0. Result in one paragraph

The decoded write `if (en & idx == k) r_k <= d` (k = 0..N-1) is now one test of `en` and one `switch` on `idx`
(`carc-opt/src/declsw.rs`, CIR level, exact for two-state; `CARC_NO_DECSW=1` off), emitted as a Rust `match`
(`CARC_NO_SWMATCH=1` keeps the if-chain); and a non-blocking target that a branching clocked unit never reads is stored into
its field at the statement instead of through an `nbs_` copy-in / copy-out local (`CARC_NO_INPLACE_NBA=1` off): 71.6 % of the
61 889 `nbs_` locals of XiangShan mini-chisel6 are gone. On a 1 024-entry register file (the SSIT shape) that is 12.7 k -> 1.46 k
instructions per clock (8.7x) and 1.60 G -> 0.092 G cycles for 200 k clocks. **On XiangShan mini-chisel6 dhry the decoded writes
are small**: 29 chains in the whole design (the SSIT is one), -1.8 % instructions; the in-place stores add -2 %, together -3.7 %
(89.42 G -> 86.11 G at 100 iterations). The v8-xs premise that decoded writes explain the clocked-unit share does not hold:
clocked units are 35.5 % of the instructions but spread over 1 908 units with no unit above 2.2 %. The profile builds
(`CARC_PROF_CL`, `CARC_PROF_WAKE`) keep the crate split now (32 crates, 584 s, 16 GB), so the wasted-run census exists for
XiangShan: 39 % of cluster runs change nothing (section 4).

## 1. Shape (mini-chisel6; default-chisel6 is the same shape, 2.5x more of it)

One clocked unit, `u0_5408` (the SSIT-like table: a 1 024-entry file with a 16-bit index):

```
v0 = s.g47.v7970;  v1 = s.g45.v561;  v2 = 0x0u16;  v3 = (v1 == v2) as u8;  v4 = v0 & v3;
if v4 != 0 { break 'l1 } else { break 'l2 };   }     // one diamond per entry, 7 values each
v5 = s.g45.v562;  nbs_6946 = v5;  break 'l2;   }
v7 = s.g47.v7970; v8 = s.g45.v561; v9 = 0x1u16; ...                       // the enable and the index are read again per entry
```

(the `nbs_N` copy-in `let mut nbs_N: u8 = s.vN;` of all 1 024 registers precedes, the copy-out `s.vN = nbs_N;` follows, and
about 7 000 more `let mut vN: T = 0;` declarations). Counts, mini-chisel6 (`CARC_GEN_ONLY`, then `CARC_DECSW_LOG=2`):

| | |
|---|---:|
| clocked units (functions with `nbs_` locals) | 1 908 |
| `nbs_` shadow locals (copy-in + copy-out each) | 61 889 |
| units with at least 64 shadows | 216 (47 432 shadows, 17 638 branches, 843 k source lines) |
| bodies with at least 64 branches / their branches | 1 344 / 275 316 |
| branches that are decoded-write heads (`P & idx == K`, two-state) | 31 124 |
| ... of which in a rewritten chain (same `P` and `idx`, 8 or more, distinct constants) | 3 167 heads in 29 chains: 11 (2x), 13 (2x), 15 (3x), 20 (9x), 30 (3x), 31 (4x), 62, 63, 510, 511 (2x), 1023; index widths 4, 5, 6, 9, 10, 12, every one with one enable conjunct |
| ... of which a *ladder* (else edge leads to a head with another key: a multi-port write, every entry with its own enable and address variables) | 17 259 |

The ladder shape is what the rest of the decoded writes of XiangShan look like: `if (en_a_k && addr_a_k == k) r_k <= d_a else if
(en_b_k && addr_b_k == k) r_k <= d_b`, where the enable and the address are *per entry* variables
(`g105.v47508/v47509`, then `v47511/v47512`, ...). There is no common index to switch on; the cost of such a unit is the per-entry
compare-and-branch itself. Not done (section 5).

Share of the instructions (`perf record -e instructions:u -c 2000000`, mini-chisel6 dhry, 150 iterations, build without the
in-place stores): clocked units 35.5 %, comb units merged into `u0_` 6.3 %, `crun` (comb dispatch) 35.9 %, `dc` clusters 14.4 %,
rest 7.9 %. The clocked share is flat: the largest unit (`u0_113510`, the perf-counter bank) is 2.17 %, then 1.78, 1.59, 0.88, 0.79 %;
units with 32..255 shadows hold 17.1 %, units with 256+ hold 16.7 %. The SSIT unit is not among the top 25 after the rewrite.

## 2. Fix 1: decoded writes as one switch (`carc-opt/src/declsw.rs`, `fast.rs`)

A *head* is a block ending in `br c, T, N` with `c` an AND of conjuncts, exactly one of them `I == K` (`K` a constant, `I` a read of a
whole variable) and the others made of reads, constants and pure ops. A *chain* is heads linked by the else edge with the same
structural key of `I` and of the other conjuncts `P`, pairwise different `K`, at least 8 (`CARC_DECSW_MIN`), each store block
having only that head as predecessor and containing only reads, constants, pure ops and plain non-blocking writes, either all
jumping to the next head (independent `if`s) or all to one block (`else if`). Rewrite: `A_1: br P, S, E; S: switch I { K_j => T_j,
default => E }`, the store blocks jump to `E`, `A_2..` become unreachable. Constants that value numbering shared with a later head
are hoisted into `A_1`; any other value of a later head used elsewhere refuses the chain. Exactness: all of `I` and `P` must be
two-state (an X index or enable takes the `x_is` side of the branch and merges in the `and`, a switch on it would not); with distinct
constants at most one head fires, and the store blocks cannot change `I` or `P`.

`fast.rs`: a `Switch` over unsigned constants (`case` mode, no `unique`/`priority` check, at least 8 arms, two-state, at most 128
bits) is a `match` (a jump table) instead of an `if`-chain, and the constants that only label such a switch get no local and no
statement. `CARC_NO_SWMATCH=1` keeps the chain.

Tests (`static_path.rs`): `decoded_register_writes_are_one_indexed_store` (64-entry file; native == interpreter in 4 switch
combinations; source assertions: no write `match` without the pass, one with it, no `nbs_` locals for the 64 registers with the in-place
stores), `decoded_write_shapes_equal_the_interpreter` (no enable, two enable conjuncts, `else if` with a repeated constant,
independent ifs with a repeated constant, a store that writes the compared variable with `=`, a 40-bit index, a part-select store;
switches on and off), `decoded_writes_over_unknown_index_equal_the_interpreter` (X/Z enable and index: the pass refuses, native ==
interpreter).

## 3. Fix 2: in-place stores for the registers a unit never reads (`fast.rs`)

The `direct` non-blocking targets of a branching unit are kept in an `nbs_N` local (`let mut nbs_N = s.vN;` at the start, `s.vN =
nbs_N;` before every return) because the unit may read the old value after the write. When the unit has no read of the variable at
all (and no call, aggregate operation or event that could read it by a route the scan does not see), the store goes to the field at
its statement: identical semantics (a later write wins, a conditional write leaves the old value), and 2 loads, 2 stores and a stack slot
per register disappear. mini-chisel6: `let mut nbs_` 61 889 -> 17 554, source 147.1 MB -> 144.4 MB. Found by the full test run: the
wide (> 128 bit) store in `fast/wide.rs` named the local too (`edges_200_Var_Clocked`), fixed. Test above; `CARC_NO_INPLACE_NBA=1`
restores the locals.

## 4. Profile build that survives crate splitting, and the wasted-run census

`CARC_PROF_CL` / `CARC_PROF_WAKE` emitted their exit hooks as top-level `extern "C" fn ccdump/wkdump` (pinned to the binary crate by
`crates::split`), so every library function that calls `cc_reg()` / `wk_reg()` made the split refuse and the design became one 212 MB
crate (v8-xs: rustc SIGKILLed at 16 GB). The hooks (and the `atexit` declaration) are now items inside `cc_reg` / `wk_reg`.
Test `profile_builds_keep_the_crate_split` (red before: 1 crate; green: >= 3 crates, native == interpreter, both profile files
written). mini-chisel6 with `CARC_PROF_WAKE`: 32 crates, build 584 s wall at the 16 GB cap (peak under it), run
`+iterations=20` 5 min 38 s (the full 975 iterations exceed the harness's 10x timeout: the classification compares snapshots at
every cluster run).

Census (`tools/census.py`, 3 189 clusters, 45 438 clock cycles of the 20-iteration run: 15 k start-up + dhry; the cycle count is
the run count of the always-running clock cluster):

| | |
|---|---:|
| cluster runs per cycle / steps per cycle | 371.6 / 11 876 |
| runs in which an output changed (marked-out-changed) | 42.1 % of runs, 5 002 steps/cycle |
| runs that changed only unmarked variables (trigger-source writes) | 18.9 %, 2 251 steps/cycle |
| **runs that changed nothing at all** | **39.0 %, 4 622 steps/cycle = 38.9 % of the steps run** |
| ... woken by the clock fanout alone | 1.4 % of the wasted runs |
| ... woken by one wide (>= 128 bit) variable | 0.8 % |
| ... woken by one other variable | 38.9 % of the wasted runs = 15.2 % of the steps run |
| ... woken by several variables | 58.9 % = 22.9 % of the steps run |

Top single wakers of wasted runs (`solo_tw`): `ftq._redirect_latency_T_2` 115 k, the clock 91 k,
`scheduler_io_writeback_{0,1}_valid_REG` 89 k and 85 k, `ssit.resetCounter` 70 k, `busPMU.timer` 45 k, the `bypass_wdata_lfsr`
registers of the FTQ SRAMs 34-38 k each. By weighted real wakes (`real_tw`) the writeback-valid/rfWen/pdest registers of the
scheduler dominate. These are small registers that change every cycle and feed wide cones in which the value read mostly does not
reach an output: the structure v8-wake/v8-wake2 attacked in VeeR (guard of an AND by its enable); no instance of that shape was
attempted here.

## 5. Same-binary A/B

Same binary (`bin/carc-v5` = commit c84d956 code), generation-time switches `CARC_NO_DECSW=1 CARC_NO_SWMATCH=1 CARC_NO_INPLACE_NBA=1`
(off) against defaults (on); `perf stat -e cycles:u,instructions:u`, pinned CPU 21, alternating order, stdout md5 identical in every
cell. Instructions in G, min of the rounds.

| design (test, plusargs, rounds) | off instr | on instr | change | min cycles off -> on | source change |
|---|---:|---:|---:|---|---|
| XiangShan mini-chisel6 (dhry, 100 it, 4) | 89.420 | 86.106 | **-3.7 %** | 108.4 -> 114.7 (median 131.2 -> 118.9: noise) | 29 chains, `nbs_` 61 889 -> 17 554 |
| XiangShan mini-chisel3 (dhry, 150 it, 3) | 92.570 | 87.871 | **-5.1 %** | 151.4 -> 168.9 (median 198.7 -> 183.2: noise) | |
| VeeR-EH1 hiperf (dhry 300, 5) | 6.892 | 6.892 | 0 | 2.244 -> 2.236 | none that matters |
| VeeR-EL2 asic (dhry 300, 5) | 19.891 | 19.884 | -0.04 % | 6.606 -> 6.613 | |
| XuanTie-E902 (cmark 120, 5) | 1320.858 | 1312.943 | -0.6 % | 455.9 -> 456.6 | |
| Vortex mini (hello, 5) | 2.862 | 2.846 | -0.6 % | 1.084 -> 1.077 | |
| OpenTitan hello (5) | 17.618 | 17.759 | **+0.8 %** | 7.91 -> 7.96 (7.55 -> 7.50 in a later round) | 15 386 -> 1 035 `nbs_`, no chain |

Decomposition on mini-chisel6 (100 it, 3 rounds): off 89.420; decoded writes only (`CARC_NO_SWMATCH=1 CARC_NO_INPLACE_NBA=1`)
87.732 (-1.9 %); all 86.106 (-3.7 %); in-place + chains without `match` 86.125 (the `match` is neutral). On the 1 024-entry
register file (200 k clocks): off 2.543 G instr / 1.601 G cycles; in-place only 1.477 / 0.488; chain only 1.124 / 0.414; chain +
`match` 1.116 / 0.414; chain + in-place 0.300 / 0.090; all 0.293 / 0.092.

**OpenTitan +0.8 % is inside the packing noise floor, not a mechanism.** Cluster runs are identical with and without it
(`CARC_PROF_CL`: 26 380 936 runs, 17 253 749 changed, per cluster equal), every non-unit function of the generated source is
textually identical, the unit functions get cheaper (`u` samples -11), and the extra instructions sit in `dw*`/`dc*`
functions whose text did not change (LLVM inlining of the smaller units). The same OpenTitan design with *every switch off* and only the
crate budget raised by 3 % (`CARCILATOR_CRATE_BYTES=8650000`, a different packing) runs 17.804 G instructions, +1.06 % against 17.618 G.
Restricting the in-place stores to targets that no path writes in every branch (a stricter rule tried and not kept) gave the same
17.760 G; only converting single-write-site targets gave 17.612 G but converted 177 of 15 386. So the sign of this effect is the build's
luck; I leave in-place ON.

XiangShan default-chisel6 (dhry, one build, 16 GB-class split, 40 GB cap, 1 060 s build wall, harness run, 0 forced-dynamic issues, stdout
identical to Verilator): ours 783.3 s CPU against Verilator 314.5 s = **2.49x** (v8-xs: 3.01x at 792.6 / 263.7 s; both under heavy
load, so read it as 2.5-3.0x). No off build (one default build allowed), so no instruction pair.

## 6. Not done

* The ladder shape (17 259 heads): per-entry enables and addresses, nothing to switch on.
* Registers a unit reads (17 554 `nbs_` locals remain): an in-place store is correct only if every read precedes every write on all
  paths; needs a dominance / ordering check of reads and writes per variable.
* Wasted runs: the census above; the guard-by-enable rewrite of v8-mask is for continuous assigns of a body; the writeback registers
  are register-fed cones.
* The `let mut vN: T = 0;` declarations of every value of a unit (thousands per call) remain; LLVM removes them at -O1 but rustc
  pays for them.

## 7. Regress

Scheduling filter (401 tests, `-j 4`, binary of this branch): native **284 pass, 0 pass->fail** against `lanes-v8/sched_n.tsv` (278
pass there) and against v8-xs (284); interpreter 268 pass, 0 pass->fail against v8-xs; `t_scheduling_2` fails in both the
interpreter run of v8-xs and this one (as in v8-wake / v8-wake2) and passes in `sched_i.tsv`. `cargo test --release -p
carc-codegen-native -p carc-opt` all green (one failure found and fixed on the way, section 3); clippy over the workspace
(`--exclude carc-passes carc-ast carc-emit carc-sched`) clean; `cargo fmt --all` applied.

## 8. Files

`crates/carc-opt/src/declsw.rs` (new), `crates/carc-opt/src/lib.rs`, `crates/carc-codegen-native/src/fast.rs`,
`src/fast/wide.rs`, `src/stat.rs` (profile hooks), `tests/static_path.rs`, `tests/common/mod.rs` (`last_crates`),
`tests/sv/{rfdecode,rfdecode_x,rfdecode_shapes}.sv`.
