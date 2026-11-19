# v10-div: the EH2 "tier S never entered" observation is not a native != interpreter divergence; it is a stale bitmap bit of a fused local (fixed under `CARC_TIERS`)

Lane v10-div (2026-11-18), branch `lane/v10-div` from ab3d5c60. Question (v10-eh2t section 3, item 4): VeeR-EH2 built with `CARC_CLUSTER=24/32`, a dhry-recorded region and the self-profile never leaves tier G
(`G->S 0` over 86 k evaluations), blocked by `rvtop.veer.pic_ctrl_inst.genblock.MIDDLE_FLOPS[*].level2_intpend_reg.{din,en}` being X; does any build compute a value different from the interpreter / the LRM?
Fixture: `tools/bench/rtlmeter_carc.py VeeR-EH2:default`, `ONLY_TESTS=dhry`, `NATIVE_ONLY=1 RTLMETER_COMPAT=0`, `tb_top.sv` -> `tools/bench/v9/EH2_tb_top.sv` (probe copies of it under the scratch dir), region `eh2d.xres` (recorded
by v10-eh2t on a `dhry` run of the default build). Scratch `/mnt/ssd/carc-lanes/v10-div`.

## 1. Answer

* **No value divergence anywhere.** Every observable value (the Dhrystone output, `$display` of `din`, `en`, `dout` of all 17 `MIDDLE_FLOPS` instances at up to 9 cycles from 10 to 250 000, `$isunknown` at both clock edges) is known and identical in the default build, the
  32-step build without tiers, the 32-step tiers build, and the interpreter (c=40, 300; and `dout` of all 17 instances at c=1500 equals the stuck 32-step tiers build's, `000008010018...078000`). stdout of the fixed 32-step tiers build equals the default build's (md5 of the lines without the harness lines, `TEST_PASSED`).
* **The X is not an LRM X.** It sits in the *state* of variables that nothing observes: `din = {level_intpend_w_prior_en[3][i], level_intpend_id[3][i]}` has `qv = 0x58, qx = 0xf07` while the two slices it is assembled from hold `v = 0x0 / 0x58, u = 0x0` (known)
  (dump of the slices at the entry attempts, `CARC_TIER_DUMP_SEL`); `en = |(din ^ dout)` has `qx = 0x1` with `dout` known. The LRM value of both is known; the state holds the unknown plane that the start-up (reset) settle stored.
* **Cause (generator, `stat.rs`, guarded fast branch of a cluster): a fused local keeps a stale bitmap bit.** A two-plane variable whose writers and readers all sit in one cluster is a *fused local* (`fv<N>` in the fast branch,
  `fuse_locals`, `FastCl::locals`): the fast branch holds it in a register and never stores its value or unknown plane, and its bit is not in the epilogue (`epi = dset - locals`). The slow sequence (inputs X: the first evaluations,
  before the reset) stores the planes and sets the bit with `xbp(.., true)`; from then on every run is the fast branch and nothing clears it. The bit is dead state: no reader outside the slow sequence (which rewrites it first) reads it. But the bitmap
  is what the tier entry test, the `cx` counters and `xb_census` look at, so tier S is blocked for ever.
* **Why `CARC_CLUSTER=32` and not 12.** With 12 steps the readers of `din`/`en` (the `dffs.din = en ? din : dout` mux, the next register) fall into the next cluster, so the variables are stored and in the epilogue. With 32 steps the whole chain of
  the PIC (compare tree -> `din` -> `en` -> mux) of instances 11-16 (and others) is one cluster (`dc324`), `din`/`en` are locals. The set that is stale moves with every change of the cluster plan: every probe that reads one of the variables in the testbench makes
  it an observed variable (not fusable) and cleans it, which is why each of my probe builds blocked on a different subset (`[0],[4],[5]`, `[9..11]`, `[11..13]`, ...) and why a testbench that reads `din`, `en` and `dout` of all instances enters tier S.
* **Why the `hello` region differs from the `dhry` one: it does not, for these variables.** `eh2.xres` and `eh2d.xres` both have all `level2_intpend_reg.{din,en}` cold (flags 0); their 19-variable difference is the DCCM load chain (v10-eh2t section 2).
  The difference v10-eh2t saw between the builds is the cluster plan, not the region. The merged cold-cluster build (`CARC_TIER_CLUSTER=32`, planner steps stay 12) enters tier S normally with BOTH regions, with and without the self-profile, even with the old text (section 2),
  so the v10-eh2t observation "the merged build with the dhry region never enters" did NOT reproduce at this base; what reproduces is `CARC_CLUSTER=32` (the stale-local mechanism needs planner clusters large enough to hold a variable's writer and all its readers; I did not run `CARC_CLUSTER=24`).

## 2. Evidence (all EH2 `dhry`, 527 842 static evaluations, CPU 12)

Reproduction, smallest configuration: `CARC_CLUSTER=32 CARC_TIERS=1 CARC_TIER_HOT=twin CARC_XRES_IN=eh2d.xres SELF_PROFILE_TRAIN=none` (no self-profile needed): `G->S 0`, 0 evaluations in S; the same with the `hello`-trained self-profile build (`mB`).

| build | G->S / deopts | evals in S |
|---|---|---:|
| `CARC_CLUSTER=32`, tiers, dhry region (old text) | 0 / 0 | 0 |
| same, self-profile (hello) | 0 / 0 | 0 |
| default clusters (12), tiers, dhry region | 22 / 21 | 522 514 |
| `CARC_CLUSTER=32` + testbench that reads `din`,`en`,`dout` of all instances | 22 / 21 | 522 514 |
| merged cold clusters (`CARC_TIER_CLUSTER=32`), hello region, old text | 6 065 / 6 064 | 329 138 |
| merged, dhry region, old text | 22 / 21 | 522 514 |
| merged, dhry region, self-profile (hello), old text | 22 / 21 | 522 514 |
| `CARC_CLUSTER=32`, tiers, dhry region, **fixed** | 22 / 21 | 522 514 |
| same, self-profile (hello), **fixed** (the v10-eh2t configuration) | 22 / 21 | 522 514 |
| merged, dhry region, **fixed**, with and without the self-profile | 22 / 21 | 522 514 |

(The 21 deopts are the 19 DCCM variables and the icache bypass flops of v10-eh2t, unchanged.)

How the stale bit was pinned down (opt-in diagnostics, generation-time `CARC_TIER_DUMP=1`, run-time `CARC_TIER_STATS=1|2`, `CARC_XTRACE=<bit,..>`):
* `entry blocked` lines now carry the attempt number, `xb`/`nb` (so xb, not the shadow `nb`) and the planes of the variable (`CARC_TIER_DUMP`): `din`: `xb 1`, `qv 0x58`, `qx 0xf07`; `en`: `qx 0x1`.
* `CARC_XB_CHECK=1` build: no failure while the bits are stale (bitmap and planes agree: both stale), so the check cannot see it.
* `CARC_XTRACE`: `xbp`/`xbc` on the bit of `din[11]` / `en[11]`: called only at evaluations 0 and 1 (slow sequence, X sources), never in the other 527 840; cluster `dc324` (the cluster of the PIC chain) ran at evaluations 5 and 19 (fast branch);
  the epilogue of `dc324` lists the `l1clk`/`dout` bits of instances 9-16 and `din`/`en` of 9 and 10, not those of 11-16 (`fv44511`... locals).
* `CARC_TIER_DUMP_SEL=37083:2096:1616:4,...`: the source slices of `din[11]` are known at the entry attempts while `din[11]` is not.
* `CARC_TIER_STATS=3` (mark every cluster dirty to see whether a missed wake) was a dead end (DIDNOTCONVERGE on the combinational loops of the design) and was removed.

## 3. Fix (default build untouched)

`stat.rs`, where the guarded fast branch builds its epilogue / guard: under `CARC_TIERS=1` (generation time, `tiers::active()`; `CARC_NO_TIER_LOCAL_CLEAN=1` keeps the old text) the two-plane fused locals with a bitmap bit join the variables the epilogue clears (or, when the guard merges the epilogue,
the guard's set): the first fast run after the inputs became known clears the stale bit and the plane (`if xbc(b) { s.qx<N> = 0; }`, no flag: a local has no reader outside the cluster). Cost: one counter test per fast run that already exists for the epilogue, and the cleared
bits stay clear. Without `CARC_TIERS` nothing changes (the condition is false), so default builds are byte-identical; the stale bit was harmless there (nothing reads the bitmap of a dead local).
Tier S exactness is unchanged: its invariant (cold bits X-free while S runs) now also holds literally for the locals.

## 4. Reducer and tests

* `tests/sv/tiers_fuse_local.sv`: a small copy of the PIC (compare/select tree over slices of wide packed arrays, registers with `en = |(din ^ dout)` behind `rvdffie -> rvdffs -> rvdff`, sources reset by `rst_l`, an `x` literal so that the output holds X); `CARC_CLUSTER=32`, X initial values.
  Old text: `FLOPS[k].r.din` (`qx 0xf03`) and `.en` block every attempt, `G->S 0`; fixed: `G->S 1`.
* `tests/tiers.rs::a_fused_local_does_not_keep_the_unknown_bit_of_the_start_up` (native == interpreter, `CARC_XB_CHECK=1`, tier S entered, regions `hot:lw,lid,xx` / `allcold` / `rand:4`, fuzz seeds 1-3 with X and 0 initial values) and
  `without_the_local_clean_the_fused_local_reducer_fails` (`CARC_NO_TIER_LOCAL_CLEAN=1`: tier S is never entered, "the reducer sees the defect"). The tests run with `CARC_TIER_EVERY=16` (the harness default 1 enters tier S before the first settle, where the bitmap is still empty).
* `cargo test --release -p carc-codegen-native --test tiers`: 16 passed, 1 ignored (the 2 new + the 14 of v10-eh2t); `--lib`: 186 passed, 2 ignored. xspec corpus under `CARC_XB_CHECK=1 CARC_TIERS=1 CARC_TIER_HOT=twin CARC_TIER_REGION=rand:5 CARC_TIER_FUZZ=2 CARC_TIER_EVERY=2`
  (the knobs of v10-eh2t/v10-carm, 2 383 s): **240 passed, 13 failed, 2 ignored**; the 13 are exactly the source-shape / mutation tests v10-carm section 3 lists (they count guards, shared bodies and functions in the generated text, or sabotage a path the tiers make unreachable);
  no output divergence (native != interpreter) in any test. `cargo fmt`, `cargo clippy --release -p carc-codegen-native --all-targets -- -D warnings`: clean.

## 5. Not done / open

* The v10-eh2t merged-build observation is unexplained (section 1): at this base the merged build, old text, with the dhry region and the self-profile enters tier S. `CARC_CLUSTER=24` was not run.
* A fused local whose bit is stale is also counted in the `cx` counter sets of its group in default builds (xb census, `CARC_XCL_STATS`); harmless there, left alone.
* The 19-variable DCCM region miss of v10-eh2t is a separate (region) issue; this lane changes nothing there.
