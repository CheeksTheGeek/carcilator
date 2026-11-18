# v10-nba: exact value-only NBA of cold targets in tier S (checked `nb_put`, folded commit / shadow initialisation): exact, but worth only -0.2 % instructions (Vortex 69.85 -> 69.72 G, BlackParrot 48.28 -> 48.14 G); cold arms in two-state shape NOT done

Lane v10-nba (2026-11-18), branch `lane/v10-nba` from 8e306fb7 (v10-cover merged). Under `CARC_TIERS=1` (the tier switch of v10-tiers), `CARC_TIER_NBA=0` turns the lane off (A/B).
Code: `crates/carc-codegen-native/src/tiers.rs` (`nbp` runtime wrapper, `check_nb_put`, `nb_fold`, `mask_fold`, `drop_false_and`, `nba_init_twin`, the `ccm<w>_t` twins). Tests `tests/tiers.rs` + `tests/sv/tiers_nba2.sv`, unit tests in `tiers::tests`.
Scratch `/mnt/ssd/carc-lanes/v10-nba`.

## 1. What was built

The invariant of tier S (every cold variable is X-free) gets a second half: **every `nb` bit (the shadow-unknown flag) of a cold variable is clear while S runs.** `tier_try` already required it on entry (`xb | nb` & cold mask == 0).

* **Checked `nb_put` (item 1).** Every `nb_put(&mut s.nb, B, nz)` of a cold bit B, in any text (hot arms, the shared `_s` bodies, the arm twins' `_p` bodies, tier G text reached from S), becomes `nbp(&mut s.nb, &mut s.tdeopt, s.tier_s, B, nz)`: `nz && tier_s` raises the deopt flag, the walkers finish the storing arm and the pass goes on in tier G (the existing mechanism). 484 sites on Vortex. Hot bits keep the plain `nb_put`.
  (`CARC_TIER_STATS=1` prints the first 40 `nbp` deopts as `carc-nbp: deopt on bit B`.)
* **Folding (item 2, the NBA part).** `subst_nb` makes `s.nb[W]` / `xbw(&s.nb, K)` of cold bytes/words the constant 0; `mask_fold` also folds `(s.nb[W] | s.xb[W]) & M`, `s.xb[W] & M`, `xbw(..) & M` when M holds cold bits only (mixed bytes: a hot variable in the same byte no longer blocks the fold); `drop_false_and` removes the unknown-plane compare `| (xl(<false>) && xld(qx) != xld(nx))` of a commit. Applied where it is exact:
  * cold twins (cluster, callee, `crun` arm) that cannot make X after the existing fold, **unless the text still names `nb_put`** (a store of the bit in the middle of the function would make the constant wrong for the rest of it);
  * the new commit twins `ccm<w>_t` (7 on Vortex), dispatched as `if tier_on(s) { ccm<w>_t(s) } else { ccm<w>(s) }`: a cold narrow target commits its value plane only (`qv = nv`, no `qx = nx; xbp`);
  * the shadow-initialisation section of `static_eval` (`if g<k> { nv = qv; if xl(flags) { nx = qx; nb_put } ... }` per clock group) is duplicated under `if tier_on(s) { folded } else { original }`: 381 value copies stay, the flag blocks of cold targets are gone (21 `if xl` remain of the guards of groups with hot targets).
  `tier_on(s)` at each of these points handles a pending deopt, so the folded text only runs while the invariant holds. Wide shadows (`qpack`/`ne_pl`/`qunpack`) are NOT folded: a wide NBA has no `nb` flag, an unknown value written into its packed shadow by hot code is only seen at the commit (`xbp` of `plane_nz(qx)`), so a value-only commit would need the unknown half of the shadow proved zero (entry zeroing plus a checked write in every hot writer); the compare reads the same limbs as `ne_pl` does, so nothing would be saved without it.
* **A latent bug found.** `Plan::named()` used the `NAMED` set that `rewrite` builds from the generator's lists, which misses variables of some crates (Vortex: hot bits 10838, 10583, ...). `bit_cold()` (`!named`) then took hot bits for cold: the first version of the checked `nb_put` raised 102 845 deopts on Vortex saxpy (G->S 102 846, output still exact). `named()` now also accepts the plan's own `bit_names` (`CARC_TIER_NBA=0` keeps the old set). The same hole could have folded `s.xb[W]` of a byte whose only hot bits were missing from `NAMED` in the cold twins since v10-tiers; no wrong output was ever seen.

## 2. Measurements (trained on `hello`; Vortex region `/mnt/ssd/carc-ia/an2/xres.vortex.txt`, BlackParrot `/mnt/ssd/carc-lanes/v10-tiers2/bp.xres`, `CARC_TIERS=1 CARC_TIER_HOT=twin`; CPU 15, interleaved, 4 runs each, machine load 20-40 so cycles are noisy, instructions are exact)

Both builds from the same binary, `off` = `CARC_TIER_NBA=0` (= main 8e306fb7 behaviour). stdout identical (md5 without the `$finish` line; 633 `%Error` X-assertion lines on saxpy; `[BSG-PASS]`). Tier stats: Vortex G->S 1, deopts 0 (as before); BlackParrot G->S 76, deopts 75, S 1 377 323 of 1 383 867 evaluations (as before).

| build | cycles G (min of 4, all 4) | instr G | branch-miss G | ic_fill_miss G |
|---|---:|---:|---:|---:|
| Vortex saxpy twin, `off` | 33.14 (33.14-33.78) | 69.85 | 0.205 | 0.41-0.51 |
| Vortex saxpy twin, NBA on | 33.40 (33.40-33.70) | **69.72 (-0.2 %)** | 0.203 | 0.40-0.55 |
| BlackParrot cmark, `off` | 18.56 (18.56-19.01) | 48.28 | 0.037 | 0.16-0.20 |
| BlackParrot cmark, NBA on | **18.23** (18.23-18.62) | **48.13 (-0.3 %)** | 0.032 | 0.11-0.16 |

Vortex: no cycle change (inside the noise of 0.3 G); BlackParrot: -1.8 % cycles at the minimum, every NBA-on run at or below every `off` run but one. Verilator is 26.6 G on Vortex, so the gap to it is untouched.

## 3. Why it is that small

* The NBA flags are not where Vortex's NBA time goes: of `ccm0` (the largest commit) only 4 of its ~60 statements test a flag; the others are wide commits (`ne_pl`, `qunpack`, `plane_nz`, `xbp`) that stay as they are. `settle` (= `static_eval` inlined) is 5.9 G of 69.7 G instructions (8.4 %), spread flat over the function (no hot spot): the 381 `nv = qv` copies and 43 `qpack_into` of the shadow initialisation, executed for every clock edge, which the two-state build has too for the shadows it keeps. Folding the flag blocks removed the tests and the flag-guarded `nx = qx` copies, 0.13 G of instructions in total.
* v10-arm already measured the same on the ceiling build (1 % cycles for removing 4321 `nb_put` and 4808 `nb` reads).

## 4. Not done, with reasons

* **Cold arms in the two-state arm shape (item 2, first half).** A cold arm twin already folds to the fast branch: per unit `{ snapshot; 'ux<d>_<u>: { fast body } compare }`. What differs from the `--two-state` arm is not the guards (the 5.8 G instruction excess of v10-arm remains after every X test is folded) but the body emission of the unit: the two-state arm calls the unit's own function (a separate register allocation per unit, no range-checked index forms), the four-state fast body is inlined into one monolithic arm function with labelled CFG blocks. The `_f` functions that exist for every unit are the checked fast bodies of the dual path, not the xarm bodies, so replacing the inline blocks by calls is not a text rewrite that is exact by construction; it needs the generator to emit the cold arm through the two-state unit emitter over the value planes (`xarm_fast` in `stat.rs`) and a commit that checks the unknown plane. Not attempted in this lane (the NBA experiment was the one negative result; the rest needs generator work).
* Wide shadows (value-only commit, `qpack_into` of the value half only): see section 1, nothing to save without a checked writer.
* Hot bytes: in S the hot bits of `xb` are always set, so a guard whose mask holds a hot bit is constantly true; the folded section could drop those tests too (a few hundred instructions per clock edge).

## 5. Tests

* `tests/tiers.rs::a_hot_arm_sets_the_shadow_x_bit_of_a_cold_target` (`tiers_nba2.sv`: a hot arm assigns the hot `h` into the cold registers `a` (narrow) and `w` (wide, partial NBA), cold arms shift wide registers and commit narrow ones; regions `hot:h`, `allcold`, `rand:4`, `hot:h,a`; fuzz seeds 1-3, X and 0 initial values; native == interpreter, `CARC_XB_CHECK=1`). The small designs keep their narrow shadows in the unit bodies (`_s`/`_p`) and have no `ccm` flag tests; the folded commit and initialisation are exercised by Vortex and BlackParrot.
* `tiers::tests::the_nba_commit_of_a_cold_target_is_value_only` (commit, initialisation, mixed bytes, a text that sets an `nb` bit keeps its tests) and `nb_put_of_a_cold_bit_is_checked`.
* Existing `tiers` tests (9) pass; xspec corpus under `CARC_TIERS=1 CARC_TIER_HOT=twin CARC_TIER_REGION=rand:5 CARC_TIER_FUZZ=2 CARC_TIER_EVERY=2 CARC_XB_CHECK=1`: see the hand-back message. `CARC_XB_CHECK=1` Vortex saxpy build: see the hand-back message.
