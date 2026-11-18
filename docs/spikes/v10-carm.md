# v10-carm: cold clocked arms are already at two-state cost; the real excess is the shadow initialisation of `static_eval` (exact fix: Vortex saxpy -2.6 % instructions)

Lane v10-carm (2026-11-18), branch `lane/v10-carm` from 39b31ec7 (v10-nba merged). Code: `crates/carc-codegen-native/src/tiers.rs` (`drop_cold_nx`, default on under `CARC_TIERS=1`,
`CARC_TIER_NBX=0` turns it off), `tiers_carm.rs` (opt-in `CARC_TIER_OUTLINE=1`). Tests: `tests/tiers.rs` + `tests/sv/tiers_carm.sv`, unit tests in `tiers::tests` / `tiers_carm::tests`.
Scratch `/mnt/ssd/carc-lanes/v10-carm`. All builds: Vortex mini / BlackParrot 1x1, trained on `hello`, `CARC_TIERS=1 CARC_TIER_HOT=twin` with the recorded regions; CPU 15, 31 idle, interleaved,
machine load 14-35 (cycles noisy, instructions exact).

## 1. Step 1: which arms are cold and what they cost (measured, `perf record cycles:u -F 2000`, twin build vs `--two-state`, Vortex saxpy `+iterations=1`)

| | twin (33.3 G cycles, 69.8 G instr) | `--two-state` (18.6 G, 38.8 G) |
|---|---:|---:|
| `crun0_t` / `crun0` | 3.22 % = 1.07 G | 13.42 % = 2.50 G |
| `crun1_t` / `crun1` | 4.05 % = 1.35 G | 6.75 % = 1.26 G |
| `crun2_t` / `crun2` | 3.57 % = 1.19 G | 6.25 % = 1.16 G |
| `cra*_t` (out of line; 96 functions name `_p`/`_s` plane bodies = hot arms, 3.3 G; 14 pure cold, 1.2 G) | 13.3 % = 4.4 G | - (arms inline) |
| `ccm*_t` | 2.3 % = 0.77 G | 1.9 % = 0.35 G |
| `static_eval` (`settle`) | 7.4 % = 2.5 G | 3.7 % = 0.69 G |

* `crun1_t` has 0 hot arms of 64 (static count of `_p`/`_s` calls per match arm) and costs 1.35 G against two-state's 1.26 G; `crun2_t` (5 hot arms of 64, small) 1.19 G against 1.16 G. **The cold arms of tier S already cost
  what the two-state arms cost.** The clocked excess (8.9 G against 5.4 G for `crun`+`cra`+`ccm`) is the hot arms (`cra*_t` with plane units: 3.3 G, plus the hot arms of `crun0`), which are inherent four-state
  work (v10-cover's twins), not cold-arm body emission.
* Experiment 1 (negative): the cold arm twins' `'uxD_U: { .. }` unit blocks moved into `#[inline] fn uxD_U_c(s)` (what `--two-state` emits: one function per unit between the same snapshot and compare), exact by
  construction (text move; 783 blocks on Vortex, the rest of the arms name the arm's own locals or the kernel and stay inline): **cycles 33.22-34.26 vs 33.77-34.07 (no change), instructions +0.3 %**, stdout identical.
  Kept as opt-in `CARC_TIER_OUTLINE=1` (`=never` for `#[inline(never)]`), default off. This closes item 1: the premise (cold arms in the body shape of the two-state emitter would save the 5.8 G
  instructions of v10-arm) does not hold in the exact model; v10-arm's excess was the hot arms and the shadow initialisation below.

## 2. Step 2: `static_eval` shadow initialisation (the part that does cost)

Line-table build (`CARGO_PROFILE_RELEASE_DEBUG=line-tables-only`, `tools/bench/perf_symb.py`, instructions:u): `settle` = 8.3 % of 69.7 G = 5.8 G instructions, of which **70 % (4.05 G) is the tier-S
shadow-initialisation section** (generated lines `if tier_on(s) { if g0 { .. } .. }`), i.e. ~2 160 instructions per clock edge (1.9 M edges):
* 381 `nv = qv` value copies (2 instructions each, 760): the same 361-381 copies the `--two-state` build makes, so they are needed (the value copy of a partial NBA target); no fold exists for them.
* 43 `qpack_into` (416): wide shadows, the unknown half is part of the packed shadow (v10-nba: needs a checked writer to fold).
* **158 cold + 57 hot `nx<N> = qx<N>; { let nz = nx<N> != 0; nb_put/nbp(B, nz); }` pairs inside 21 flag blocks.** v10-nba folded the guard of a block whose targets are ALL cold, but a block that also holds one
  hot target keeps a live guard and runs the pair for every target in it, cold ones included (~10 instructions each at every edge: the largest part of the 1 748 samples on the flag-block lines).

`drop_cold_nx`: in the tier-S copy of the section, the pair of a COLD target is dropped. Exact under the invariants: `qx<N>` is zero (tier invariant: the variable is X-free), and `nx<N>` is zero whenever its
`nb` bit is clear (every store of `nx` is followed by `nb_put(.., nz)`; `tier_try` requires the cold `nb` bits clear on entry), so the pair stores 0 over 0 and clears a clear bit. Anything that breaks it is a
checked `nbp` (deopt) and the section only runs behind `tier_on`.

| Vortex saxpy twin (CPU 15, interleaved, 5 runs) | cycles G (min, all) | instr G | branch-miss G | md5 stdout |
|---|---:|---:|---:|---|
| before (base build, = `CARC_TIER_NBX=0`) | 33.11 (33.11-34.83) | 69.76-69.79 | 0.200-0.207 | 8066e12a (633 `%Error` lines) |
| `drop_cold_nx` | **32.28 (32.28-32.54, -2.5 %)** | **67.95-67.99 (-2.6 %, -1.8 G)** | 0.200-0.201 | identical (633 lines) |

Every `drop_cold_nx` run is below every base run. Tier stats unchanged: Vortex G->S 1 / deopts 0, S 3.84 M of 3.86 M static evaluations; BlackParrot G->S 76 / deopts 75 (`fwd_mux_oh.data_masked` 66). BlackParrot cmark
(`+init_mem=prog.mem +iterations=1`, 5 interleaved runs, `[BSG-PASS]`, identical stdout): cycles off 18.58 (18.58-19.02) -> on **18.15 (18.15-18.35, -2.3 %)**, instructions equal within noise
(48.11-48.16 vs 48.13-48.19 G: few flag blocks with a mixed hot/cold content there; the cycle gain is fewer stores/stalls).

What is left in the section: the 381 value copies, the 43 wide `qpack_into`, 57 hot pairs. The next step would be skipping the `nv = qv` copy-in (`n == v` is invariant after the previous commit
for a variable written only by clocked NBA units), which needs a whole-design writer analysis (initial blocks, force, `$deposit`, DPI/VPI, testbench writes) and applies to tier G and `--two-state` alike:
not attempted (outside tier S, exactness proof needed, speed override forbids base regressions).

## 3. Tests and checks

* `tests/tiers.rs::a_cold_arm_next_to_a_hot_arm_writing_the_same_wide_variable` (`tiers_carm.sv`: a wide register written in two bit ranges by a cold and a hot `always @(posedge)`, a narrow register assigned by a hot arm in one branch
  and by a cold arm in the other, cold registers around them; regions `hot:h`, `allcold`, `hot:h,x`, `rand:4`; X then 0 initial values, fuzz seeds 1-3 incl. forced mid-edge deopts; native == interpreter, `CARC_XB_CHECK=1`): ok.
* `the_arm_unit_blocks_as_functions_stay_exact` (the same under `CARC_TIER_OUTLINE=1`): ok. `tiers::tests::the_unknown_copies_of_cold_targets_leave_a_mixed_flag_block`, `tiers_carm::tests`: ok.
* **Pre-existing failure at 39b31ec7, unrelated to this lane:** `a_hot_arm_sets_the_shadow_x_bit_of_a_cold_target` fails at its first region (`tiers_nba2` with `hot:h`: "entered tier S 1 time(s), the re-entry never happened"; G->S 1,
  deopt 1, 48 evaluations in G, 14 in S). Reproduced on a clean worktree of 39b31ec7 and with `CARC_TIER_NBX=0`; the output equals the interpreter's, only the re-entry count assertion fails (in `tiers_nba2.sv` the wide `w` feeds
  back into itself through the `+ 3` chain, so the X that `h` puts into it does not leave within the 30 edges). The 8 other `tiers` tests pass.
* Vortex saxpy built with `CARC_XB_CHECK=1` (run-time check of the bitmaps after every step, tiers + twin): `TEST PASSED`, 633 `%Error` lines, stdout equal to the base build's apart from the checker's own `xb census` lines.
* xspec corpus under `CARC_TIERS=1 CARC_TIER_HOT=twin CARC_TIER_REGION=rand:5 CARC_TIER_FUZZ=2 CARC_TIER_EVERY=2 CARC_XB_CHECK=1` (252 tests + 2 ignored, run in 5 shards): **239 passed, 13 failed, 2 ignored**.
  The 13 are exactly the source-shape tests v10-cover listed (they count guards/shared bodies/functions in the generated text, which the twins change): `a_small_class_of_four_state_bodies_is_left_unshared_by_the_size_rule`,
  `cluster_functions_are_inlined_into_the_dirty_walk_when_small`, `part_selects_and_stores_of_a_wide_variable_in_a_shared_body_take_the_window_forms`, `selection_forwarding_reads_the_source_bits_and_keeps_the_x`,
  `the_clocked_arms_of_instances_of_one_module_are_one_function`, `the_entry_tick_of_an_array_reader_is_inline_and_made_by_the_wrapper_of_a_shared_body`, `the_four_state_bodies_of_instances_of_one_module_are_one_function`,
  `the_queues_of_indexed_writes_are_places_of_the_shared_four_state_bodies`, `the_slow_sequences_of_a_big_design_call_the_four_state_bodies`, `the_units_and_clusters_of_instances_of_one_module_are_shared_functions`,
  `the_x_present_epilogue_of_a_part_store_in_a_shared_body_scans_only_when_the_plane_changed`, `without_setting_the_bit_on_a_four_state_store_the_wide_ram_reducer_fails`, `without_the_counters_rising_the_cluster_reducers_fail`.
  No output divergence (native != interpreter) in any test. `cargo fmt`, `clippy -D warnings` (carc-codegen-native, all targets) clean.
