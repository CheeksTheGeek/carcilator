# v10-foot: tier-S code footprint on Vortex saxpy: no large byte lever left in the exact twins; one small exact shrink kept (-0.8 % instructions, -1.3 % cycles, ic_fill_miss -15 %), cluster-size changes refuted

Lane v10-foot (2026-11-18), branch `lane/v10-foot` from 9969d8b0. Twin build (`CARC_TIERS=1 CARC_TIER_HOT=twin`, region `/mnt/ssd/carc-ia/an2/xres.vortex.txt`, trained on `hello`), Vortex mini saxpy `+iterations=1`,
CPU 7 with 23 idle, min of 5 interleaved runs, 633 `%Error` lines md5 `abca853f` identical in every build below. BlackParrot 1x1 cmark region `v10-tiers2/bp.xres`.
Executed bytes: LBR (`perf record -j any,u -e ex_ret_brn_tkn:u -c 10007`, `CARC_NO_HUGE_TEXT=1`, `setarch -R`) through `tools/bench/v9/codeden.py`, instructions with >= 50 visits; builds with `CARC_DEBUG_LINES=1`
for attribution (`llvm-symbolizer --inlining`, `tools/bench/v9/codeden_shapes.py`). Scratch `/mnt/ssd/carc-lanes/v10-foot` (`scr/attr.py`, `cl2.py`, `dup.py`, `pdup.py`, `shape_cls.py`, `icm.sh`).

## 1. Where the 633 KB of hot executed code is (base twin build)

| class (hot bytes, >= 50 visits) | KB | what |
|---|---:|---|
| hot cluster twins `dc<N>_xt` | 241 | 188 clusters: plane unit bodies `u*_p<N>` 155 KB (1427 units, median 98 B), cluster-own compare/mark 76 KB, fast units 10 KB |
| word-guard clusters `dc<N>_t` (fast branch + `_xt`) | 50 | 179 clusters |
| cold cluster twins `dc<N>_t` | 35 | 134 clusters (the "cold twins": two-state-sized already) |
| direct twins | 11 | 6 clusters |
| tier-G code still run in S: `dc<N>_x` 21, `u*_s` 24, `dc<N>` 14 | 59 | the 102 clusters the twin pass gives up on (below) |
| clocked side `cra*_t` 71, `crun*_t` 26, `ccm*_t` 6 | 103 | |
| dirty walk own 51, `static_eval` 12, `p*` 8, rest | 60 | |

Cache lines touched by those bytes: 691 KB (the PGO layout is dense: 9 % slack). L2 `ic_fill_miss` samples by class: `dw*_t` (the twins inlined) 54 %, `cra*_t` 8 %, `crun*_t` 5 %, `dc*_x` 5 %, `u*_s` 4 %,
`static_eval` 4 %, `dc*_t` 2 %, `ccm*_t` 2 %.

Per construct (`codeden_shapes`, 633 KB): `Qn` plane ops 129 KB (20 %), `xbp` 90 KB (14 %), unknown-plane snapshot/compare 80 KB (13 %), change marks 53 KB, plain statements 49 KB, dirty-walk tests 33 KB, `Qn` dynamic index 24 KB.

## 2. The brief's questions

### 2.1 Tier-G functions in tier S (`u*_s`, `dc*_x`)

Not a profile miss: the clusters the twin pass does not twin. 1204 clusters, 1102 twins, **102 not twinned: 84 `_qc` clusters** (wide-variable accumulator groups `u_qc/_qn/_qx`), 12 "cluster form", 6 "unit wrapper form"
(`CARC_NATIVE_LOG`: `not twinned: [qc unit: 84, cluster form: 12, unit wrapper form: 6]`). Their hot bytes: 22 KB `dc`/`dc_x` + 24 KB `u*_s` (the out-of-line plane bodies) = 9 % of the L2 code misses.
Twinning them replaces plane bodies by plane bodies of the same size (the `_p<c>` copy of an `_s` body, minus the `xbp` of hot bits), so the saving is the 25 % of v10-comb section 2.1 on 9 % of the misses: not built
(needs `u_qn/_qx/_qc` forms in `xseq` and a seeded `classify` for the wide variable the `_qc` group stores).

### 2.2 Density of the cold twins: they are not where the bytes are, and the 12-step granularity is not the cause

* Cold twins are 35 KB (134 clusters) of 633 KB, and are a straight fold of tier G's fast text. There is nothing to fix generically there.
* The brief's hypothesis (12-step clusters: more snapshot/compare/mark per cluster) is **refuted by measurement**. The build uses `cluster_steps() = 12` (two-state: 32), 1204 clusters against 622. Three experiments:

| build (all with the exact twins) | clusters | instr G | cycles G | note |
|---|---:|---:|---:|---|
| base | 1204 | 67.62 | 32.05 | |
| e2: every cluster 10..64 steps (`CARC_MC_MIN=10 CARC_MC_MAX=64`) | 613 | **80.59 (+19 %)** | 40.6 (+26 %) | hot clusters run every plane unit when any input changes |
| e3: hot-step clusters unchanged (4..24), cold-step clusters 32..64 (new `CARC_TIER_CLUS=1`, `CARC_TIER_CMIN=32 CARC_TIER_CMAX=64`) | 1026 | **80.22 (+18.6 %)** | (machine loaded) | cold clusters are not cheap either |
| e4: hot 2..8, cold 4..24 | 2117 | 70.49 (+4.2 %) | (machine loaded) | more clusters, more walk/marks |

  The DP cost model (`mincut.rs`) already picks about 12 steps because a larger cluster re-runs steps whose inputs did not change; that holds for the cold steps too (even in tier S their units run two-state but still run).
  (A "hot step" = it reads or writes a variable of the X region, 47 % of Vortex's 14 214 steps.) The typed cut (`mincut::segment_typed`, `tiers::clus_hot`; hot and cold steps never share a cluster, own bounds for cold ones)
  is kept as an opt-in knob only: the activity order with hotness classes could not be separated from the size effect in a third control build (3 negative experiments reached).

### 2.3 Hot twins: bytes per plane unit, sharing

* 1427 executed plane units, 155 KB: 110 B per unit on average (median 98 B), the `Qn` formulas, not wrappers. The 76 KB of cluster-own code is 400 B per hot cluster (snapshots/compares of the hot outputs, marks).
* Sharing by exact shape (the 4 identical dcache banks etc.): normalising only variable ids and bitmap indices, the 188 hot clusters fall into 156 shapes (241 -> 213 KB if every shape were one out-of-line copy, 12 %),
  and the 1427 plane units into 1220 shapes (218 -> 192 KB). Masking widths and constants too gives 428 unit shapes (218 -> 90 KB) but that needs width-generic bodies (the v9 `shs`/`u_s` table-indirected form: about 120 instructions
  for one bit, +23 % instructions); the identical-instance sharing the brief hopes for is 12 %, below the layout noise, and was not built.

### 2.4 What was found and fixed: the wide partial-store tail of hot bits (kept, exact, on by default under the twin model)

Plane units that store a part of a wide variable end in `let unk = qput_pl(..); if unk { xbp(s, B, true); } else if <xb bit> { let nz = plane_nz(..); xbp(s, B, nz); }`. For a HOT bit `B` in tier S the bitmap
bit is always set (a set is a no-op, a clear is ignored), so the whole tail is dead, but `strip_xbp` only knew the `{ let nz = ..; xbp(s, B, nz); }` form: the `else` branch was emptied and the `if unk { xbp(B, true) }` test stayed in
**1051 plane-unit sites** (`strip_unk_forms` in `tiers_hot.rs`; `xbp dropped` 6185 -> 7236). Applied wherever `strip_xbp` is (plane units of hot cluster twins and of hot arm twins).
`CARC_TIER_FOOT=0` turns it off (A/B). Cold bits keep the form (the `xbp(true)` is the deopt check).

| | cycles G (min of 5) | instr G | ic_fill_miss G | branch-miss G | hot bytes (LBR, >= 50 visits) |
|---|---:|---:|---:|---:|---:|
| Vortex saxpy base | 32.05 | 67.622 | 0.420 | 0.194 | 633 KB |
| + strip (`e1b`) | **31.63 (-1.3 %)** | **67.083 (-0.8 %)** | **0.358 (-15 %)** | 0.186 | 629 KB |
| BlackParrot cmark base (`CARC_TIER_FOOT=0`) | 17.66 | 46.653 | 0.091 | 0.028 | |
| BlackParrot cmark new | **17.54 (-0.7 %)** | **46.260 (-0.8 %)** | 0.114 | 0.028 | |

stdout identical (Vortex `abca853f` of the 633 `%Error` lines + `TEST PASSED`; BlackParrot `9d8249c6`, `[BSG-PASS]`). Cycles are within the 1-3 % layout noise of v9-codeden on BlackParrot; on Vortex 5 interleaved pairs all favour the new build.

## 3. Conclusion: why the footprint does not fall below about 600 KB with these tools

The 633 KB is work, not wrappers: 155 KB of plane formulas, 76 KB of per-cluster compare/mark for the hot outputs, 103 KB of clocked-side code, 60 KB of walk/static eval, the rest the cold twins and the word-guard
fast branches. The levers that remain are fewer hot units (a finer region: v10-fine/v10-stuck), fewer wake-ups (v10-rwake), width-generic shared plane bodies (+instructions), and twinning the 84 `_qc` clusters (about 0.5 % of cycles).
The 4-state/2-state gap in executed bytes (633 vs 304 KB) is the plane bodies of units that read X-region variables (3826 of 7050 plane units: "reads hot"; 2333 "array"), which are exact and cannot take the two-state form.

## 4. Tests

* `tiers_hot::tests::the_wide_partial_store_tail_of_a_hot_bit_is_dropped` (both forms: with the `plane_nz` recompute, and the emptied block; a cold bit keeps its tail; the unused `unk` binding stays).
* `mincut::tests::typed_clusters_do_not_mix_hot_and_cold`.
* `cargo test --release -p carc-codegen-native --test tiers`: 13 passed, 1 ignored (the typed cut was on by default during that run, regions `hot:`, `rand:`, `allcold`, fuzz seeds).
* `cargo test --release -p carc-codegen-native --lib`: 185 passed. fmt and `clippy --all-targets -D warnings`: clean.
* xspec under `CARC_XB_CHECK=1 CARC_TIERS=1 CARC_TIER_HOT=twin CARC_TIER_REGION=rand:5 CARC_TIER_FUZZ=2 CARC_TIER_EVERY=2`: the full corpus was too slow on the shared machine (61 of 255 done in 20 min, stopped); the tests that
  exercise wide partial stores (`wide`, `partial`, `part_select`, `field_grain`, `slice`: 44 tests) gave 42 passed, 2 failed. Both failures are source-shape / mutation-detector tests that also fail with `CARC_TIER_FOOT=0`
  (`part_selects_and_stores_of_a_wide_variable_in_a_shared_body_take_the_window_forms`: sshare is off under tiers, v10-tiers2; `without_setting_the_bit_on_a_four_state_store_the_wide_ram_reducer_fails`: the `noset`
  mutation is not observable under the twin model). Earlier in the same run `a_small_class_of_four_state_bodies_is_left_unshared_by_the_size_rule` and `cluster_functions_are_inlined_into_the_dirty_walk_when_small` failed
  (source-shape tests of the listed class). No output divergence.
