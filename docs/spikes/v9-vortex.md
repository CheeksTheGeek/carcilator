# v9-vortex: Vortex mini at the LRM default (four-state) against Verilator two-state

Lane v9-vortex (2026-11-13), branch `lane/v9-vortex` from 705b51ff (= integ/v84), CPUs 24-27, scratch `/mnt/ssd/carc-lanes/v9-vortex`, bench trees `/mnt/bulk/carc-bench/v9-vortex`.
Every figure is a count (`instructions:u`, `branch-misses:u`, one run on CPU 26, deterministic to 5 digits; `perf record -c 8000000 -e instructions:u` for classes).
Workload: RTLMeter Vortex mini, `+verilator+quiet +iterations=3`; Verilator = RTLMeter's `Vsim`.

## 1. Fresh attribution at the base

| Vortex mini (LRM default unless noted) | saxpy instr | / Verilator | saxpy branch misses | sgemm instr | / Verilator | sgemm branch misses |
|---|---:|---:|---:|---:|---:|---:|
| Verilator two-state | 228.749 G | 1.00 | 0.194 G | 250.402 G | 1.00 | 0.182 G |
| ours `--two-state` (base) | 157.341 G | 0.69 | 0.304 G | 193.122 G | 0.77 | 0.300 G |
| ours LRM default, v9-widet (3545e8c0-era, `/mnt/bulk/carc-bench/v9-widet/n2`) | 367.602 G | 1.607 | 3.980 G | - | | |
| **ours LRM default, base 705b51ff** | **422.559 G** | **1.847** | 3.525 G | 437.130 G | 1.746 | 3.889 G |

**The base is 15 % worse than v9-widet's number, not better.** Bisect over the first-parent merges (full harness build + run each, saxpy): 6974801f (v9-widet merged) 367.660 G, cb112281 (xconst, xarrf, xfree) 367.653 G,
3767aa76 (xfold, crun) 360.406 G, **6510b500 (v9-dcfast) 422.559 G**. v9-dcfast's switch `CARC_NO_BITLANE_X=1` gives 356.232 G; `CARC_NO_BITLANE_A=1` (only pass A, wire folding of four-state wires, off) 359.669 G;
`CARC_NO_XQ=1` (v9-bp4s) 427.620 G (not the cause). So pass A on four-state wires costs +63 G on Vortex (it removes 282 wires, 12 % of the static units, and wins 11.8 % on BlackParrot).

Symbol classes (G instructions): base vs `CARC_NO_BITLANE_A=1`: `u_s` 73.0 / 75.8, `dc_x` 63.3 / 70.9, `dw` 65.6 / 68.7, crun 35.0 / 34.9, `dc` 15.2 / 17.3, static_eval 12.0 / 12.0, **other 146.8 / 69.6**. The +77 G of `other` is
`BitVec::set_slice` 19.6 G, `BitVec::from_planes` 14.4 G, `BitVec::sel` 6.9 G, `ops::fit/concat/mask` and the allocator behind them: heap `BitVec`s. The call graph (perf `--call-graph dwarf`) puts 289 of the 330 samples with a
BitVec leaf in one unit family, `u0_1972_s`: its generated text builds `ops::concat(&[v6.to_bv(), ... 17 parts])` of a 6 000-bit concatenation and then `ops::extract(&v50, v54.index(..), 608, ...)` with a variable position.
That unit is the reader of a wire folded by pass A: a four-state wire (`dut...fpu_unit...`, a few thousand bits) driven by constant slices of wide variables, read once by a variable-position select. Folded, the reader has to
build the whole wire as a value (a wide four-state value is a heap `BitVec`, the v9-widet section 4 lead); kept as a wire, the parts are plane stores and the reader selects from the planes.
The 282 folded wires are 16+16+12 FPU opgroup `fmt_in_ready`/`fmt_busy`/`fmt_out_valid` (5 parts), 8x each of the FPU slice lane wires (`slice_result`, `lane_tags`, `lane_busy`, ...), 4x the cast-unit wires, and 14 singletons.

X census (`CARC_XCENSUS=1`, `CARC_XCL_STATS=1`, `CARC_XUNIT=1`, saxpy, 11 589 517 evaluations, build `cen`, this lane's tip): **10 472 variables are X at some evaluation, mean population 4 993 at a time**;
**4 810 are persistent** (X in at least 95 % of the evaluations, at most 2 turns), 975 flip more than twice (41.05 M turns in total: the core's operands and decode buses, the cache pipelines), 4 687 are in between.
Persistent by hierarchy: FPU pipelines 2 087, core other 922, D-cache 864, I-cache 337, issue/scoreboard/GPR 307, L2/L3 106, memory bus rsp 83+, rest 100. By cause (names read in the RTL): the FPU pipelines
(`fpnew` registers in `VX_fpu_*`, which saxpy never fills with data of the pipe: unreset flops, LRM 6.8) and the cache tag/data pipelines (`VX_cache_bank` stages read before the first request: unreset flops and
unwritten memories), plus the reset-time X that the `VX_cache_bank.sv:397` assertion reports (kept, stdout identical). All of these are **genuine LRM X** (a `logic` variable is X until written, 6.8 / Table 6-7);
none of the persistent variables is an implementation artefact. Per-cluster fast-vs-slow run counts (`CARC_PROF_CL`) were not collected: the finding of section 2 is worth more than the census detail
(the slow path of the unchanged model is `u_s` 17 %, `dc_x` 15 %, `dw` 15.5 % of the base, `crun` 8 %).

## 2. Change: pass A leaves wide four-state wires alone

`bitlane.rs` pass A: a four-state wire wider than 128 bits (`MAX_FOUR_WIRE`, the width of the native planes) is no longer substituted into its reader. Off switch `CARC_BITLANE_WIDE_X=1` (generation time, restores the v9-dcfast rule).
Exactness: this only chooses *not* to apply an optimisation; the values are those of the unfolded design, which is the design as written (nothing to prove against the LRM beyond what pass A already did for the narrow wires),
so there is no unsafe variant that changes values; the reducer's negative control is the off switch. Test: `xspec.rs::a_wide_four_state_wire_is_not_folded_into_its_reader` (reducer `tests/sv/xspec_bitlane_wide.sv`:
a 256-bit four-state wire of four 64-bit slices read by a variable-position select, X and Z in the data and an X position; native == interpreter with `CARC_XB_CHECK=1`; counter `wires == 0`, and `>= 1` with the switch;
red under `CARC_BITLANE_WIDE_X=1 cargo test`). The narrow-wire reducer `four_state_bit_lanes_are_merged_and_keep_x_and_z` and `the_unsound_variants_fail_the_bit_lane_reducer` still pass.

| Vortex mini | base 705b51ff | this lane | change | Verilator | ratio base -> lane |
|---|---:|---:|---:|---:|---|
| saxpy instructions | 422.559 G | **367.569 G** | -13.0 % | 228.749 G | 1.847x -> **1.607x** |
| saxpy branch misses | 3.525 G | 3.465 G | -1.7 % | 0.194 G | |
| sgemm instructions | 437.130 G | **424.433 G** | -2.9 % | 250.402 G | 1.746x -> **1.695x** |
| sgemm branch misses | 3.889 G | 4.212 G | +8 % | 0.182 G | |
| `--two-state` | unchanged: no four-state wire exists in a two-state build (the rule is conditioned on a four-state wire) | | 0 | | |

Variants of the same generator output (saxpy): pass A off 359.669 G, pass B (lane merging) off as well 356.232 G (B costs Vortex +3.4 G and pays on BlackParrot), pass A kept only up to 128 bits 367.569 G:
the remaining distance to "A off" is 8 G (the FPU ready/busy wires of 5 parts, folded into readers that are then slow units).
After the change the BitVec classes are gone from the profile (`set_slice`, `sel`, `fit`, `concat` below 0.1 %); the profile is `u_s` 22.5 %, `dc_x` 21.4 %, other 19.4 %, `dw` 15.9 %, crun 9.8 %, `dc` 5.0 %.

## 3. What is left (not done)

* The default is still 1.61x (saxpy) / 1.70x (sgemm) of Verilator's instructions; the two-state build is 0.69x. The 210 G left over is the X slow path of genuine X (persistent X in the FPU, cache and core pipes):
  `u_s` 82.7 G, `dc_x` 78.6 G. Both belong to other lanes (v9-xslow: frame/snapshots/compares of `dc_x`); no static rule removes the X itself.
* The 8 G between "pass A limited to 128 bits" and "pass A off": narrow four-state wires folded into readers that stay slow. A rule needs per-wire evidence that the reader would not take the slow path; not found statically.
* Wide four-state values still cost a heap `BitVec` wherever a unit cannot stay in planes (v9-widet section 4): the next big lever on any design with 600-bit four-state concatenations.
