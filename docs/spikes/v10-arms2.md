# v10-arms2: the clocked side of tier S: the out-of-line call of the cold arms is NOT the excess (inlining them: -0.5 % instructions, no cycles); EH2's 2.5x is the arm BODY (85 vs 55 instructions per 4-flop arm)

Lane v10-arms2 (2026-11-18), branch `lane/v10-arms2` from ab3d5c60. Code: `crates/carc-codegen-native/src/tiers.rs` (opt-in `CARC_TIER_ARMINL`, `CARC_TIER_ARMINL_CRUN`; inexact experiment `CARC_TIER_NOSELF`), test `tests/tiers.rs::cold_arm_twins_inlined_into_the_clocked_run_stay_exact`.
Scratch `/mnt/ssd/carc-lanes/v10-arms2` (scripts `bld.sh`, `cmp.sh`, `cls.py`; models under `b/`). Twin = `CARC_TIERS=1 CARC_TIER_HOT=twin`, self-profile trained on `hello`; regions: EH2 `v10-eh2t/eh2.xres` (hello) and `eh2d.xres` (the dhry recording: "twind", tier S 99 % of the evaluations, the clean case),
Vortex `/mnt/ssd/carc-ia/an2/xres.vortex.txt`, BlackParrot `v10-tiers2/bp.xres`. Timing: CPU 7 with 23 idle (builds on 6,22), `perf stat`, interleaved, min of 3 (4 for BlackParrot). A session with my own build on CPU 23 or other lanes loaded gave
nonsense (Verilator dhry_mt 58 G instead of 31 G, and a fake "-11 %" for the inlined build): every cycle number below is from a session where Verilator measured 31.2-32.1 G.

## 1. Step 1: the split of the clocked excess on EH2 (dhry_mt, 600 iterations, `perf record -F 4000`, classes by symbol)

twind region (tier S only), cycles:u samples, total 14 894 (twind) vs 11 162 (two-state):

| class | twind | two-state |
|---|---:|---:|
| `cra*_t` (936 out-of-line cold arms + 21 hot) | 1 191 (8.0 %) | - (arms inline) |
| `crun*_t` / `crun` | 963 (6.5 %) | 864 (7.7 %) |
| `ccm`, `static_eval` (NBA shadows) | 74 (0.5 %) | 36 (0.3 %) |
| clocked total | **2 205 (14.8 %)** | **872 (7.8 %)** |

* The clocked side is 1 333 of the 3 732 excess samples (**36 % of the EH2 gap**, 2.5x two-state), the largest single class after the comb walk (`dw_t` 48 % vs two-state `dc` 74 %, one-for-one code that the comb lanes own).
* **Hot arms are not it**: on the hello-region build (0.6 % of the cycles, 67 of 11 888 samples, 21 hot `cra*_t` of 936), NBA shadow work is 0.5 % (EH2's flops are not NBA targets of tier-S-hot variables; `drop_cold_nx` of v10-carm already folded it). The excess is **cold arms** (915 of 936; Vortex's 96 hot arms were the Vortex story).
* Instructions (perf record instructions:u, 600 it.): twin clocked classes = 11.4 % of 85.3 G vs two-state `crun` 5.9 % of 70.2 G = **9.7 G vs 4.1 G per 1500 iterations (2.4x)**; branch misses of the clocked classes are only 2.7 M of the 21.9 M excess misses (the comb walk owns those).
  So the excess is INSTRUCTIONS (5.6 G of the 10.5 G instruction gap), not mispredicts.
* Per arm (disassembly of `cra12_0_t`, four enable flops `q <= rst ? 0 : (en ? d : q)` with async reset, the typical EH2 arm: 256 flop units in `crun12`):
  **`cra12_0_t` is 0x20d bytes, ~85 instructions** (six pushes/pops, branchy reset diamond, `ch & mask` marks compiled to 6 conditional branches with `mov $imm`, an unconditional re-store of each q, snapshot/compare) +
  call/return/dispatch (~15-20); **the two-state arm is ~55 instructions for the same four flops** (`cmove` for the reset, `setne/shl/or` marks, no prologue): `crun12` is 0x31e6 bytes for 64 such arms, the twin's `crun12_t` + 64 `cra12_*_t` ~34 KB.
  Same source shape (`bq = qv; unit; ch = (qv != bq) as u64 neg; dm |= ch & mask`), different codegen: the four-state arm text is the CFG-label form (`'l1: { .. break 'l2 }`) of the fast body and LLVM+PGO keeps its branches.
* A second visible difference: the four-state arm of a flop marks **its own `cm` bit** (`s.cm[12] |= ch & 0x1u64`: 245 `cm` marks for 256 units in `crun12`, the unit reads its own q in the hold branch); the two-state arms of the same flops have none (0 of 256).

## 2. Step 2/3: the levers, all measured

### 2.1 Inline the cold arm twins into `crun<w>_t` (`CARC_TIER_ARMINL=<bytes>`, opt-in)

A cold `cra<w>_<b>_t` of at most the budget (8192 admits every outlined cold arm of EH2: the generator outlines above 4096 bytes of unfolded text and the largest folded twin is 4.6 KB) becomes `#[inline(always)]` into its arm of `crun<w>_t`, as the two-state build has its arms inline;
a per-`crun` cap (`CARC_TIER_ARMINL_CRUN`, 600 000 source bytes: 64 arms x 8192 is 524 288, a function of 1 MB goes to opt-level 0) keeps huge designs outlined; hot arms stay calls. Exact by construction (an attribute); stdout byte-identical in every build below.

| EH2 dhry_mt +iterations=1500 | cycles G | instr G | ic_fill_miss G |
|---|---:|---:|---:|
| Verilator | 31.61 | 77.10 | 1.31 |
| twin (hello region) | 34.80 | 84.08 | 2.27 |
| twin + inline | 34.77 | 83.65 (-0.5 %) | 2.11 |
| twind (dhry region), same session as Verilator 32.09 / two-state 23.87 | 31.38 | 80.73 | 1.67 |
| twind + inline | 31.17 (-0.7 %) | 79.98 (-0.9 %) | 1.41 |

| EH2 dhry (hello region) | cycles G | instr G |
|---|---:|---:|
| Verilator | 26.83 | 65.63 |
| twin | 24.83 | 59.24 |
| twin + inline | 25.45 (+2.5 %) | 59.03 (-0.4 %) |

| Vortex saxpy | cycles G | instr G | ic_fill_miss G |
|---|---:|---:|---:|
| two-state / twin (this session) | 18.54 / 32.17 | 38.82 / 67.08 | 0.012 / 0.446 |
| twin + inline (budget 4096: only a few arms qualified, instructions equal) | 32.75 | 67.08 | 0.460 |
| twin / twin + inline (budget 8192, 44 arms qualify; stdout md5 8066e12a equal) | 32.10 / 31.96 (-0.4 %) | 67.083 / 67.095 | 0.473 / 0.365 |

| BlackParrot 1x1 cmark | cycles G (min of 4) | instr G | md5 stdout |
|---|---:|---:|---|
| twin | 17.59 | 46.261 | 9d8249c6 |
| twin + inline (61 arms qualify) | 17.54 (-0.3 %) | 46.221 | 9d8249c6 |

**Negative.** Inlining removes the call, the six pushes/pops and the spill slots but only 0.5-0.9 % of the instructions (0.7 of the 5.6 G excess) and no measurable cycles; ic_fill_miss moves with the layout noise (-7 %..-16 % on EH2, +3 % Vortex).
Build cost: EH2 self-profile build 361 + 304 s on 2 CPUs against ~180 + 184 s on 3 for the base (the 64-arm `crun` functions are slower to optimise). Default off.

### 2.2 Upper bound of the self-wake (`CARC_TIER_NOSELF=1`, INEXACT, experiment only)

Drop `s.cm[w] |= ch & (1 << b);` from `cra<w>_<b>_t` (a unit marking its own arm). Exact only for units idempotent in their own output (a hold-only flop; a counter `q <= q + 1` stalls), so not shippable without that proof.
EH2 twind build, dhry_mt 600 it.: **33.956 -> 33.420 G instructions (-1.6 %), cycles equal (22.61 vs 22.62 G)**, stdout md5 equal on 100 iterations. Not worth the idempotence analysis.

### 2.3 Hot arms, NBA shadows (item 1 classes)

0.6 % and 0.5 % of EH2's cycles (above): nothing to gain; Vortex's NBA shadow work is already `drop_cold_nx` (v10-carm), its hot arms are v10-cover.

## 3. Conclusion and what would pay

Three experiments (inline on EH2, inline on Vortex and BlackParrot, the self-wake bound), all negative: **the clocked excess on EH2 is the body of the cold arm (about 30 instructions more per four-flop arm than the `--two-state` emitter's), not the call.**
The remaining lever is to emit cold arms through the two-state unit emitter's shape on the value planes (branchless `cmove` reset, `setne/shl/or` marks, hold without the re-store), checked for X at the commit only (the design of v10-arm section 6, which needs the generator, not a text pass:
v10-carm's text move of the unit blocks into `#[inline]` functions was also neutral). Expected gain if the arms reached two-state cost: 2.7 G of EH2 dhry_mt's 7.5 G gap (0.92x of the twind build, i.e. 1.047x -> ~0.96x of Verilator).
The other 64 % of the EH2 gap is the comb walk (`dw_t` 7 147 samples + `dc_t` 3 658 vs two-state's `dc` 8 201): a lane on the dense comb shape, not on arms.

## 4. Tests and checks

* `tests/tiers.rs::cold_arm_twins_inlined_into_the_clocked_run_stay_exact` (every arm outlined with `CARC_CRUN_OUTLINE_BYTES=1`, `CARC_TIER_ARMINL=1000000`; `tiers_carm` / `tiers_arm`, regions `hot:h`, `allcold`, `rand:4`, fuzz seeds 1-3, X and 0 initial values, `CARC_XB_CHECK=1`, native == interpreter; the source must hold an `#[inline(always)]` cold arm twin).
  `cargo test --release -p carc-codegen-native --test tiers`: 15 passed, 1 ignored. `tiers::tests::the_cold_arm_calls_of_a_clocked_run_are_found_and_inlined_by_attribute`.
* xspec corpus, `CARC_TIERS=1 CARC_TIER_HOT=twin CARC_TIER_REGION=rand:5 CARC_TIER_FUZZ=2 CARC_TIER_EVERY=2 CARC_XB_CHECK=1` PLUS the inline mode forced on every arm (`CARC_CRUN_OUTLINE_BYTES=1 CARC_TIER_ARMINL=1000000`; run in two parts, the first killed after 69 tests to free CPUs):
  **240 passed, 13 failed, 2 ignored**; the 13 are exactly the source-shape tests of v10-cover/v10-carm section 3 (they count guards, shared bodies or functions in the generated text); no native != interpreter divergence.
* `cargo fmt --all`, `cargo clippy --release -p carc-codegen-native --all-targets -- -D warnings`: clean.
