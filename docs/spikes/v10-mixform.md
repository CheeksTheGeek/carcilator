# v10-mixform: the mixed per-cluster hot form is built and exact (`CARC_TIER_HOT=mix`), but a hello-trained statistic cannot choose twin vs dual (Servant cmark: hello says 86 % slow, cmark runs 50 %), and the full 12-design sweep was blocked; NOT made the `auto` form

Lane v10-mixform (2026-11-19), branch `lane/v10-mixform` from 359e7074. Scratch `/mnt/ssd/carc-lanes/v10-mixform`. Hand-back after 3 negative experiments (section 4).

## 1. What was built (exact, tested)

`CARC_TIERS=auto CARC_TIER_HOT=mix` (also `CARC_TIERS=1 CARC_TIER_HOT=mix` with a recording):

* **Per-cluster choice** (`tiers_hot::mix_twin`): the units of a hot cluster (`dc<N>` + `dc<N>_x` text) are summed over the recording's per-unit run counts (`U` records, correct since v10-xcnt, new accessor `xres::unit_counts`). Cluster numbers cannot be used: the tiered build cuts clusters differently from the recorder (`clus_hot` classes), unit keys `u<def>_<unit>` are stable. A cluster is a straight twin when its slow share is >= `CARC_TIER_MIX_PCT` (default 50), else it keeps tier G's dual path (cheap fast branch). No record = twin (`CARC_TIER_MIX_NOREC=dual` for the opposite; the FPU-style units hello never runs hold X structurally).
* **Pinned vs exact hot bits** (the reason the hotsel lane called a static per-cluster mix unsound): the twin form keeps every hot bit of `xb` set in tier S and does not run `xbp` of it, so a dual cluster that reads such a bit would take its slow branch on every run. In the mixed form the hot bits read by the units of dual clusters (`tiers_hot::exact_of`) are **exact**: their writers (twin text, arm twins, checked stores: the three `strip_xbp` call sites now ask `bit_pinned`) keep their `xbp`; every other hot bit stays pinned. `xflip` ignores a clear only for pinned bits (`TPIN` mask, patched after the rewrite like `THB`, the list of bits entry sets). Exactness does not depend on the analysis being complete: a pinned bit is only ever a superset ("maybe X"), a missed dual reader costs speed, never correctness.
* Test knob `CARC_TIER_MIX_DUAL=odd|even|all|none|rand:<seed>|<n,n,..>` forces the split; `CARC_TIER_MIXARM=0` turns the hot arm twins off in the mixed form.
* Test: `tests/tiers.rs::the_mixed_form_is_exact_for_every_split_of_the_clusters` (passes, 599 s): native == interpreter under `CARC_XB_CHECK=1`, forced switches (fuzz seeds 1-3, X and 0 initial values), splits odd/even/all/rand:1-3 over `tiers_mid_cluster`, `tiers_hot_store`, `tiers_reenter`, `tiers_arm`, `tiers_nba2`, `tiers_carm`, and with `CARC_FINE=1` over `tiers_fine`; the source must contain `TPIN`.
* On E203 (hello recording, 10 680 unit records) mix50 chose 927 twin / 364 dual clusters with 211 hot bits exact, mix20 941 / 350 with 207.

## 2. Item 1: does a hello statistic predict? No (re-checked with the fixed counts)

Servant qerv, same design, recordings of two programs (unit records, X-free runs / slow runs): hello 46.6 M / 293.0 M (86 % slow); **cmark 141.6 M / 144.4 M (50 % slow)**. The biggest units are 100 % slow in hello and 30-60 % clean in cmark (e.g. unit 192: hello 0 / 6.66 M, cmark 0.78 M / 2.74 M). The earlier "dhry drift is small" (v10-hotsel: 14.9 % vs 16.4 %) does not hold for cmark. So any threshold on hello's slow share picks twin for all Servant clusters (mix50 = twin, below), whatever the benchmark does. No per-design or per-cluster rule from hello can see this; the information is not in the training run.

## 3. Item 2: Servant cmark +55 % = a region miss, not a form problem

Servant cmark, `+iterations=7`, CPU 3, instructions G / cycles G (stdout md5 equal in every row; default build = `base`):

| build | instr G | cycles G | notes |
|---|---:|---:|---|
| base (default) | 609.8 | 157.2 | |
| twin (hello-trained) | 1073.4 | 277.8 | `CARC_TIER_STATS`: G->S 1, 64.8 M taint events, 4 tainted cold bits |
| dual (hello-trained) | 634.9 | 166.9 | +4 % |
| mix50 (hello-trained) | 1105.5 | 282.9 | all clusters twin (see 2) |
| mix50 + `CARC_TIER_FLOW=full` | 880.5 | 213.6 | |
| twin + `CARC_TIER_FLOW=seqcomb` / `seq` / `full` | 900.9 / 1024.5 / 854.5 | 229 / 267 / 212 | taint events 3.1 M / 20.3 M / 0 |
| **twin trained on cmark** | **567.9 (-6.9 %)** | **139.3 (-11 %)** | |

Cause: `alu.add_cy_r`, `alu.result_slt`, `alu.cmp_r`, `csr_in`, `wdata1`, ... are X in cmark but not in hello, so they are cold in the region; since v10-eh1t tier S is entered with tainted cold bits (before, tier S was never entered: +3 %), and every X<->known flip of those bits costs `tt_set` and demotes twins (64.8 M events in 215 M evaluations). That entry rule is what turned +3 % into +55 %. The hot-closure flow (`CARC_TIER_FLOW=full`, v10-eh2t) removes the taint events (-20 % instructions) but the twin remains +40 %, because the closure makes the cold variables hot and cmark's real clean share is high (section 2). Trained on cmark the region is right and the twin wins. Not fixed: a fix that does not use the benchmark needs a run-time reaction (leave tier S when taint events per evaluation stay high, with back-off, the existing `tier_stuck_note` machinery), or a region that already contains the variables a hello run only leaves X by luck. Not built (negative-experiment budget).

## 4. Why the sweep and item 3 did not happen

* Negative 1: mix50 on Servant cmark = twin (section 3).
* Negative 2: the hello statistic cannot separate (section 2).
* Negative 3 / blocker: in this lane's harness (binary of 359e7074, `bld.sh` copy of the formsel flow) **every tiered E203 and E902 build ended with "the recording run and the tiered run of the training simulation printed different output; building the plain model"** (twin, dual, mix, also with the unmodified lane binary), and the resulting model is not the base model: E203 hello aborts at 17410 ns with `%Fatal sirv_gnrl_xchecker.v:44 ... pc_dfflr ... CHE` (X in the program counter) where the base model prints `TEST_PASSED`. v10-formsel measured E203/E902 under its binary `carc.v7` (before the v10-xcnt merge) without this; Servant builds are fine. Not diagnosed; it needs its own lane (first thing to check: whether the recorder/tiered/profile builds of 359e7074 on E203 hello differ in output with `CARC_TIER_KEEP=1`, and whether the fallback "plain" model is really plain). It makes the E203 cluster-level run-time test (item 3) and the 12-design table unmeasurable here, so neither was done; `CARC_TIERS=auto` stays on the dual form.

## 5. Next steps

1. Find the E203/E902 training disagreement at 359e7074 (above); it may also be what the formsel "C906 twin fails its own training check" finding was.
2. Run-time taint-rate exit from tier S (Servant cmark), plus promotion of tainted cold bits.
3. Only then re-measure mix vs default/twin/dual on the 12 designs (`bld.sh`, `ins.sh`, `meas.py` in the scratch dir) and tune `CARC_TIER_MIX_PCT`.
