# v8-xs: why XiangShan chisel6 is our largest per-cycle gap

Lane v8-xs, 2026-11-07, branch `lane/v8-xs` from integ/v53 (e029d77). Harness `tools/bench/rtlmeter_carc.py`
`NATIVE_ONLY=1`, test `dhry` (341 981 cycles), CPUs 12-21 shared with six other lanes (cycle counts below move
by +-30 % between identical runs; **instructions are the stable column**, see section 4).

## 0. Result in one paragraph

Chisel6 emits a different shape from chisel3 for the same core, and the shape is **wide concatenations of 1..8-bit
pieces**: `assign x = {w_767, w_766, ..., w_0}` of 256..18 432 bits (16 384-bit: 6 660 pieces; 18 432-bit: 1 024; 2 048-bit:
1 680; 768-bit: 1 456). The native generator lowered every piece to `w_ins(&mut r, tot, sh, x, &w_from::<N>(v as u128))`,
a loop with a generic `Ord::min` that is *not inlined at opt-level 1* (the split-design level): 22 835 such sites in
mini-chisel6 against 2 416 in mini-chisel3, and `Ord::min` alone was 4.35 % of the cycles. Pieces of at most 128 bits
now go in by constant limb shifts (`CARC_NO_CATLIMB=1` restores the loop), `w_ins` itself has no `min`, and two
units that were forced onto the event kernel (a shift by a 256-bit amount `{248'h0, idx}`) are static
(`CARC_NO_WSHAMT=1`). mini-chisel6 dhry: instructions 594.9 G -> 521.0 G (-12.4 %), wall CPU 252-290 s -> 161 s on
the quietest run; stdout identical. The designs that have no wide concatenation of narrow pieces generate identical
source (E902) or change in 6..72 cold sites with unchanged instructions (EH1 hiperf, EL2). What remains (section 5) is
the shape of the clocked units, not a leak.

## 1. Census (mini-chisel6 dhry vs mini-chisel3 dhry, same harness)

| | mini-chisel6 | mini-chisel3 |
|---|---:|---:|
| static units | 128 951 (comb 125 752, clocked groups 36) | 560 577 (comb 526 162, clocked groups 2 544) |
| dynamic / forced dynamic units | 10 / 4 | 6 / 0 |
| SimTop.v | 40 MB, 866 k lines, 17.8 k `assign` | 66 MB (two files), 87.6 k `assign` |
| `w_ins` sites in the generated source | **22 835** | 2 416 |
| `w_get` sites | 9 676 | 6 627 |
| `nbs_` NBA shadow locals | 61 886 | 67 587 |
| ours: wall CPU / Verilator CPU (harness, quiet) | 252 s / 117 s = 2.15x | 153 s / 106 s = 1.45x |
| ours: instructions (perf stat, whole run) | 594.9 G = 1.74 M per cycle | 418.2 G = 1.22 M per cycle |
| Verilator: instructions | 263.6 G = 0.77 M per cycle | 225.9 G = 0.66 M per cycle |
| instructions ours / Verilator | **2.26** | 1.85 |
| Verilator IPC | 0.56 | 0.54 |

Chisel6 costs Verilator 17 % more instructions than chisel3 and costs us 42 % more: the extra is ours.

perf (`perf record -F 499`, first 100 s, one pinned CPU), share of samples by kind of symbol:

| | mini-chisel6 (before) | mini-chisel6 (after) | mini-chisel3 |
|---|---:|---:|---:|
| clocked units (`u0_N` with `nbs_` shadows) | 36.3 % | 50.1 % (all `u0_`) | 22.1 % |
| `crun` (comb-unit dispatch with per-unit change marks) | 22.4 % | 25.3 % | 34.3 % |
| clusters `dc` | 16.7 % | 11.3 % | 21.7 % |
| comb units | 8.5 % | (in `u0_`) | 0.2 % |
| `core::cmp::Ord::min` (out of line, from `w_ins`) | **4.35 %** | 0 | 0 |
| runtime / kernel / dynamic units | 2.7 % | | 1.9 % |
| other | 7.9 % | 12.2 % | 13.2 % |

Callers of `Ord::min` (perf dwarf call graph): the clusters `dc*` that contain the concatenations
(`dc1864`: 768-bit `{228'h0, 6-bit x 90}` built from 128 `w_ins` calls, then compared whole).

Dynamic units (`CARC_NATIVE_LOG`): 4 forced dynamic in chisel6 and 0 in chisel3. Two are shifts by a 256-bit amount
(`ittage ... validArray <= {256{v}} & 256'h1 << {248'h0, idx, g}` and `sb2tl _io_dataOut_T_2 = data >> {248'h0, a, 3'h0}`:
"shift of unsupported operands", `wb > 128`), two are values of 18 432 / 32 768 bits (`logger_1._GEN_3`,
`busPMU_1._GEN_30`: above the 20 480-bit native limit). They show as `BitVec::set_slice`, `Option::branch`,
`Range::next`, `Range<i64>::contains` in the profile (about 2 %).

**CARC_PROF_CL / CARC_PROF_WAKE (wasted runs by cause) could not be taken on XiangShan at the 16 GB cap.** With either
switch the generator does not split the design (the profile statics pin library items to the binary,
`crates::split` returns None) and emits one 212 MB (mini-chisel6) / 507 MB (mini-chisel3) `main.rs`; rustc was
SIGKILLed at 16 GB at opt-level 2 and again at opt-level 1 (`CARGO_PROFILE_RELEASE_OPT_LEVEL=1`). The wake census of the
earlier lanes (v8-wake, v8-wake2) is therefore not repeated here; the unit-level census above (perf by symbol class,
generated-source shape, instructions per cycle) replaces it. A split-aware profile build is the missing tool.

Why the kind-of-unit shares differ: chisel6 puts all registers of a module in one `always @(posedge clock or
posedge reset)` block (36 clocked groups, units of 9 000..170 000 lines with 1 026 NBA shadows each; the SSIT table is
`if (reset) 1024 regs <= 0; else if (wen && idx == k) reg_k <= d` for k = 0..1023), chisel3 splits them (2 544 groups).
The reset arm assigns every shadow three times in the generated CFG (`nbs_X = v1`, `= v1033`, then the live arm); only
the live arm runs, but the function carries about 8 000 stack locals.

## 2. Fix 1: `CARC_NO_CATLIMB=1` (default on): concatenation pieces by limb shifts

`fast/wide.rs` `Op::Concat`: a piece of at most 128 bits (a scalar in the generated code) is OR-ed into the zeroed
result by constant limb index and shift (`r[q] |= (v as u64) << b; r[q+1] |= (v as u64) >> (64-b)` for at most 64 bits,
a `u128` window for 65..128 bits, at most three limb updates), the same canonical-value invariant the narrow
concatenation (`body.rs`) already relies on. Larger pieces keep `w_ins`, whose `min` calls are plain comparisons now
(not behind the switch: a generic std call that stays out of line at the split opt-level is never wanted).
Test: `static_path::wide_concat_of_narrow_pieces_uses_limb_shifts` (`sv/catlimb.sv`: pieces of 1, 3, 6, 7, 10, 13, 33, 64, 65,
100 and 128 bits crossing limb boundaries in two 1 024-bit concatenations; native == interpreter in both modes; the
switch leaves `w_ins(&mut r` in the source, the default has none).

## 3. Fix 2: `CARC_NO_WSHAMT=1` (default on): shift by an amount wider than 128 bits

`emit_bin_w` refused `wb > 128`. A new prelude function `w_shamt(&[u64]) -> u128` returns the low 128 bits, or all ones when a
higher limb is set (any amount past the width shifts everything out, which `w_shl/w_shr` already handle). mini-chisel6:
forced dynamic units 4 -> 2 (generator log). Test: `static_path::shift_by_a_wider_than_128_bit_amount_runs_static`
(`sv/wshamt.sv`; red with the switch: the generator refuses the unit).

## 4. Same-binary A/B

One binary (`CARC_NO_CATLIMB=1` is a generation-time switch), `perf stat -e cycles:u,instructions:u`, pinned CPU,
stdout md5 of the non-`- ` lines identical in every cell. Cycles on this box move 30 % between identical runs while
other lanes build (mini-chisel6 `on`: 244 G .. 421 G over rounds), so the decision column is instructions.

| design (test) | change in the generated source | instructions G: switch off -> on | min cycles G: off -> on | note |
|---|---|---|---|---|
| XiangShan mini-chisel6 (dhry, +iterations=150, 5 rounds) | `w_ins` 22 835 -> 776 (pieces over 128 bit); measured without `w_shamt` (built before it) | 119.97 -> 119.51 (-0.4 %); the pre-lane binary (no fix at all) 136.27 | 331.9 -> **244.1 (-26 %)**; pre-lane binary 365.8 | stdout md5 equal in all 15 runs |
| XiangShan mini-chisel6 (dhry, full 975 iterations, one run each) | | pre-lane 594.9; switch off 522.9; on 521.0 | 1 644 (contended) / 1 045 / 621 | harness wall CPU 252 s (pre-lane) / 290 s (off) / **161 s** (on); Verilator 114-117 s |
| XiangShan mini-chisel3 (dhry, 5 rounds) | `w_ins` 2 416 -> 426 | 92.60 (pre-lane binary) -> 92.57 (-0.03 %) | 131.2 -> 123.3 | the first 3-round A/B read +20 % cycles at equal instructions under load 39: noise |
| VeeR-EH1 hiperf (dhry 300, 5 + 8 rounds, order swapped) | `w_ins` 72 -> 0 | 6.8921 -> 6.8920 | 2.347 -> 2.444, then 2.229 -> 2.245 | layout noise (instructions equal) |
| VeeR-EL2 asic (dhry 300, 5 rounds) | 28 -> 6 | 19.8913 -> 19.8911 | 6.551 -> 6.544 | |
| XuanTie-E902 (cmark) | none | identical source (`md5` of all crates) | | not run |
| OpenTitan hello (5 rounds) | 2 148 -> 375 | 17.625 -> 17.618 (-0.04 %) | 7.686 -> 7.720 | |
| XiangShan default-chisel6 (dhry, harness, one run, 40 GB build 1 150 s class, 20 forced dynamic units) | | | ours 792.6 s CPU vs Verilator 263.7 s = **3.01x** (docs/bench 3.50x: 883.3 s / 252.6 s) | no off build (one default build allowed); measured under load 39, so read it as 3.0 +- 0.3 |

Where the instruction drop of the pre-lane binary comes from: the same binary with `CARC_NO_CATLIMB=1` (which still has the
`min`-free `w_ins`) is already 12 % below the pre-lane binary; the limb shifts then remove 0.4 % more instructions and 26 % of the
cycles (the per-piece loops are short, data-independent and cost IPC: 0.50 -> 0.84 on the full run). Opt-level of the split crates is not the
lever: the same mini-chisel6 build at `CARCILATOR_SPLIT_OPT=2` is -3.2 % instructions (115.66 G) and -19 % min cycles (167.9 G against 207.7 G, the
same 3-round A/B), at +0 % build wall (357 s) but 4.9 GB generator RSS and rustc at O2 on the default configs is not affordable; left as is.

## 5. Not done

* Clocked units of chisel6 (36-50 % of the cycles, 1.74 M -> 1.52 M instructions per cycle against Verilator's 0.77 M):
  decoded write ports (`if (wen && idx == k) reg_k <= d`, k = 0..1023) are 1 024 compare-and-branch groups at about 40
  instructions each in the labeled-block CFG, with thousands of zero-initialised locals per call. The structural fix is
  to recognise the decoded write of an N-entry register file and emit one indexed store; not started.
* The two values above 20 480 bits (18 432, 32 768) stay on the event kernel.
* The wasted-run census of section 1 needs a profile build that survives crate splitting.

## 6. Regress

Scheduling filter (401 tests, `-j 4`, binary of this branch): native **284 pass, 0 pass->fail** against
`lanes-v8/sched_n.tsv` (278 pass there; the 3 `t_pull_bitsel*` tests of that file are outside the 401-test filter of this
checkout); interpreter 268 pass, 0 pass->fail apart from `t_scheduling_2` (fails in both, as in v8-wake / v8-wake2). Crate tests:
`cargo test --release -p carc-codegen-native` (69 test binaries, 0 failed); `cargo clippy --release -p carc-codegen-native --all-targets -- -D warnings`
clean; `cargo fmt --all` applied.

## 7. Files

`crates/carc-codegen-native/src/fast/wide.rs`, `tests/static_path.rs`, `tests/sv/{catlimb,wshamt}.sv`.
