# v10-cover: hot clocked-arm twins of tier S, and the `cra<w>_<b>` callee bug (Vortex saxpy twin -5.0 % instructions, -10 % cycles; BlackParrot cmark -1.9 % / -4.8 %), exact

Lane v10-cover (2026-11-18), branch `lane/v10-cover` from 8b556d48. Opt-in with `CARC_TIERS=1 CARC_TIER_HOT=twin`. Code: `crates/carc-codegen-native/src/tiers_arm.rs` (new), hooks in `tiers.rs`, `pub(crate)` on helpers of `tiers_hot.rs` (visibility only),
test `tests/tiers.rs` + `tests/sv/tiers_arm.sv`. Scratch `/mnt/ssd/carc-lanes/v10-cover`.

## 1. Where the time was (twin build of the integrator, perf cycles:u on Vortex saxpy)

`dw*_t` 44 %, `crun*_t` 10.3 %, `u*_s` ~10.8 %, `cra*` 9.4 %, `static_eval` 5.6 %, `dc*_x` 4.1 %, `ccm*` 2.3 %.
The brief attributed the out-of-line `u*_s` bodies to the 194 un-twinned hot clusters. The caller analysis says otherwise: of the `u*_s` time 5.8 % is called from `cra*` (out-of-line clocked arms) and 1.3 % from `crun*`;
the 194 clusters (84 `_qc`, 110 inline slow sequence) are `dc*_x` self time 4.1 % (3.0 % in the `_qc` ones, 1.1 % in the rest) plus about 1.3 % of units. **The untwinned hot clocked arms (~15 %) were the bigger target**, so they came first.

## 2. Bug: no `cra<w>_<b>` arm was ever twinned

`tiers::is_callee` matched `cra<digits>` only; the generator names the out-of-line arms `cra<w>_<b>`. All 382 arms of Vortex ran tier G's text in tier S, cold ones included. `is_cra` fixes it (cold arms now get the constant-folded twin, 280 callee twins on Vortex).

## 3. Hot arm twins (`tiers_arm.rs`)

An arm (a `cra` function or an inline match arm of `crun`) with a unit of a hot input kept the dual per-unit text `if xl(cx[K]) { snapshot; uN_s(s); compare } else { snapshot; inline two-state; compare }`, often under a group guard.
The twin applies the per-unit static decision of the hot cluster twins:
* `classify` (plane: no fast body, reads a hot variable/array, or reads a cold variable some plane unit of the arm stores (`WC`); else fast);
* a plane unit's block becomes `{ snapshot; uN_p<k>(s); compare }`: no guard, the plane body inlined with cold reads folded, the checked store of cold unknown planes (the deopt), `xbp` of hot outputs dropped;
* fast blocks keep their runtime `cx` test (no cold constants in a hot arm: exact by construction);
* a group guard on a counter with a hot bit is true throughout tier S (entry sets the hot bits, `xflip` ignores their clears), so the group is its first branch;
* units with only a four-state body (bare `uN_M(s);`) are plane units too (their writes join `WC`); any other unit-call form, `bail` or direct `xbp` leaves the arm alone.
`CARC_TIER_ARM=0` turns it off (A/B). Vortex: 173 hot arm twins, 411 plane unit blocks, 54 group guards folded, 0 gave up.

## 4. Measurements (trained on `hello` region `/mnt/ssd/carc-ia/an2/xres.vortex.txt`, CPU 15, interleaved, 3 runs, machine load 35-40 so cycles are noisy; instructions are exact)

stdout identical to the base twin build (md5 with the final `$finish` path line removed; 633 X lines; `TEST PASSED` / `[BSG-PASS]`). Tier stats Vortex: G->S 1, deopts 0; BlackParrot: 76/75 (`fwd_mux_oh.data_masked`, as before).

| build | cycles G (min of 3) | instr G | branch-miss G | ic_fill_miss G |
|---|---:|---:|---:|---:|
| Vortex twin (integrator's build, 33e5f0a5) | 36.97-40.4 | 73.50 | 0.221-0.232 | 0.50-0.60 |
| + cra callee fix + hot arm twins | **36.19**-38.6 | **69.86 (-5.0 %)** | 0.209-0.214 | 0.39-0.49 |
| (first try: arm twins only on inline arms, 12 twins) | 36.7 | 73.10 | | |
| BlackParrot cmark, `CARC_TIER_ARM=0` | 19.24-19.39 | 49.20 | 0.040 | 0.18 |
| BlackParrot cmark, arm twins | **18.31**-18.45 | **48.29 (-1.9 %)** | 0.032-0.035 | 0.10-0.14 |

The two Vortex rows of the same session differ by 4 G of cycles between runs of one binary; the paired minima and the instruction counts agree (-5 %).

## 5. Tests

* `tests/tiers.rs::a_plane_unit_stores_x_in_the_middle_of_a_hot_clocked_arm` (`tiers_arm.sv`: blocking-assignment chain in a clocked block, a plane unit stores X into the cold `c1`, later units mask it / propagate it / stay known; NBA registers too): regions `hot:h`, `allcold`, `rand:4`, `hot:h,r`, fuzz seeds 1-3, X and 0 initial values, native == interpreter, `CARC_XB_CHECK=1`, source must hold an arm twin. All 8 tier tests pass.
* `tiers_arm::tests` (guard/block parsing). xspec corpus: see the hand-back message.

## 6. Not done, with reasons

* **The 194 clusters.** 110 are the in-word guard form (`(s.gN.vN[N] >> 58) != 0`, a per-run test of one array element: already the exact dual shape; making them always-plane would lose the cheap fast path, v10-tiers measured slow-only 14 % worse). 84 `_qc` ones need `uN_q/_qn/_qx/_qc` plane forms in `xseq` (their `unit_info` is None) and a seeded `classify` for the wide variable the `_qc` group stores: 3.0 % of cycles, estimated gain < 0.3 G. Not attempted.
* **static_eval / NBA (items 2, 3 NBA part).** The steady-state excess is the per-clock shadow initialisation (`nv = qv` for hundreds of variables, `qpack_into` of wide shadows, `if xl(nb|xb ..) { nx = qx; .. }` per group) and `ccm`. Folding the `s.nb` flags of cold targets to zero is NOT sound as the code stands: a hot arm can set a cold target's shadow flag via `nb_put(&mut s.nb, B, nz)` (runtime library call, no deopt hook), and a folded `ccm` would commit the value only and drop the X. It needs a checked `nb_put` (a generated `nbp` wrapper raising `s.tdeopt` for cold bits, the shared `_s` bodies included) first; then `ccm<w>_t` and cold-shadow skips become exact. Designed, not built.
* **Cold arms in two-state arm shape:** cold arms already fold to the fast branch through the constants (now that `cra` arms are twinned); the remaining NBA part is the item above.

## 7. xspec corpus and a bug found

`CARC_TIERS=1 CARC_TIER_HOT=twin CARC_TIER_REGION=rand:5 CARC_TIER_FUZZ=2 CARC_TIER_EVERY=2 CARC_XB_CHECK=1`, full `xspec` (252 tests): 238 passed, 14 failed. 13 are source-shape tests (they count guards, shared bodies or functions in the generated text; sshare is off and twins add copies under tiers):
`a_small_class_of_four_state_bodies_is_left_unshared_by_the_size_rule`, `cluster_functions_are_inlined_into_the_dirty_walk_when_small`, `part_selects_and_stores_of_a_wide_variable_in_a_shared_body_take_the_window_forms`, `selection_forwarding_reads_the_source_bits_and_keeps_the_x`,
`the_clocked_arms_of_instances_of_one_module_are_one_function`, `the_entry_tick_of_an_array_reader_is_inline_and_made_by_the_wrapper_of_a_shared_body` (its outputs equal the interpreter; the `xb array invariant` death is its deliberate `CARC_XARR_UNSAFE=blind` reducer),
`the_four_state_bodies_of_instances_of_one_module_are_one_function`, `the_queues_of_indexed_writes_are_places_of_the_shared_four_state_bodies`, `the_slow_sequences_of_a_big_design_call_the_four_state_bodies`, `the_units_and_clusters_of_instances_of_one_module_are_shared_functions`,
`the_x_present_epilogue_of_a_part_store_in_a_shared_body_scans_only_when_the_plane_changed`, `without_setting_the_bit_on_a_four_state_store_the_wide_ram_reducer_fails`, `without_the_counters_rising_the_cluster_reducers_fail`.
The 14th, `level_memo_survives_a_pass_of_the_unguarded_fast_branch`, was a REAL output divergence (native != interpreter), present in the v10-tiers2 hot cluster twins independent of this lane (also with `CARC_TIER_ARM=0`, no fuzz, `allcold`): the cluster's fast branch ends with `s.lvi<N> = false;`
(invalidate the level memo of an `always @(m)` term, v9-c910b) and the straight-sequence twin replaced the fast branch without it. Fixed in `tiers_hot::cluster_twin` (`lvi_invalidations`: the twin ends with the same statements; a forced re-run of the four-state path is always safe). The test passes after the fix.
After the fix the `tiers` hand tests (8) and the `tiers_arm`/`tiers_hot` unit tests pass; `cargo fmt`, `clippy -D warnings` (carc-codegen-native, all targets) clean. The full xspec run was not repeated after the one-line fix (only the failing test).
