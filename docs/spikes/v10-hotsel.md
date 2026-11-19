# v10-hotsel: no statistic of the `hello` training run predicts which hot form (twin or dual) wins; the chooser is built but picks the dual form everywhere, and `CARC_TIERS=auto` (dual form) is not tie-or-win on every design

Lane v10-hotsel (2026-11-19), branch `lane/v10-hotsel` from d2651738. Code: `carcilator-rt/src/native/xres.rs` (cluster counters), `carc-codegen-native/src/{xres,tiers,stat}.rs` (record, chooser),
`carcilator/src/selfpgo.rs` (tier-S-unused fallback), tests `carcilator/tests/xres.rs`, `carc-codegen-native/tests/tiers.rs`, `tiers::tests`, `selfpgo::tests`.
Scratch (not committed) `/mnt/ssd/carc-lanes/v10-hotsel`. Main (20 commits: v10-bpt `_qc` twins, ...) was NOT merged: the sweep would not have been comparable; `git merge-tree` shows one
conflict, in the tail of `tests/tiers.rs` (both sides append tests).

## 1. What was built

* **Recorder** (`--cfg carc_xres` build only): `dc<N>` of the recorder build is wrapped in `xres::cl_enter/cl_leave`; every unit wrapper that takes its four-state body calls
  `xres::slow_mark`, every X-free unit run `unit_fast` (a guarded cluster's X-free branch counts all its dual units). The recording gets `C <cluster> <fast> <slow>` (whole run),
  `W` (previous + current epoch) and `E` (per epoch totals) records; `XRegion::clusters` holds the `C` records.
* **Chooser** (`tiers::choose_hot_form`, `decide_hot_form` in `prepare`): over the clusters with a slow run, slow share = slow / (slow + fast); twin when it is >= `HOTSEL_PCT` (80) %,
  else dual. `CARC_TIER_HOT=twin|dual` still wins; `CARC_TIER_HOTSEL=<pct>` sets the threshold (and makes `CARC_TIERS=1` choose). `CARC_NATIVE_LOG` prints the decision.
* **Off-switch** (generation time, `selfpgo`): the tiered training run writes `tier <G->S> <S->G> <evals in G> <evals in S>` (`CARC_TIER_STATS_OUT`); if tier S ran in < 50 %
  (`CARC_TIER_MIN_S`) of the evaluations the flow regenerates the plain source and trains it (pass 2), `CARC_TIER_KEEP=1` disables it. A run-time switch was not built: what a tiered
  model pays in tier G (unshared bodies, twin dispatch, a profile of two sources) is compile-time shape, a run-time flag recovers none of it.
* Harness: OpenPiton builds name `--no-lrm-strict` (main rejects `{'0, '0, 1'b0}` in `csr_regfile.sv`), `CARC_XRES_STOP=1` census knob.

## 2. The premise fails: the hello statistic does not separate the winners (3 experiments)

Twin / dual speed from v10-m4 (cycles vs base): twin wins Vortex, Servant, C906, E906; dual wins OpenPiton, EL2, EH2, HB. Statistic from `hello` per design (hot = clusters with >= 1 slow run):

| design | cluster-level slow share (v5, whole run) | unit-level slow share (v6) | m4 verdict |
|---|---:|---:|---|
| Vortex | 99.7 % | 22.3 % | twin |
| Servant | 80.0 % | 16.4 % (benchmark dhry: 14.9 %) | twin |
| C906 | 62.7 % | 5.8 % | twin |
| E906 | 8.2 % | 2.5 % (benchmark memcpy: 2.7 %) | twin |
| OpenPiton | 86.2 % | 11.5 % | dual (twin +40 %) |
| EL2 | 45.5 % | 13.5 % | dual |
| EH2 | 13.4 % | 7.4 % | dual |
| HammerBlade | 58.5 % | 31.5 % | dual |
| BlackParrot | 75.2 % | 9.5 % | tie |
| E203 / E902 / EH1 | 7.2 / - / 100 % | 1.9 / 1.9 / 8.2 % | |

1. Cluster-level slow share: OpenPiton 86 % (dual) above Servant 80 % (twin). No threshold separates.
2. Unit-level share (the plane cost actually paid): twin winners at 2.5 %, 5.8 %, 16 %, 22 %; dual winners at 7 %, 11 %, 13 %, 31 %. No threshold separates.
3. Hello vs benchmark drift: recorder runs of Servant dhry and E906 memcpy give 14.9 % / 2.7 %, equal to hello's 16.4 % / 2.5 %. The X share is representative; it is simply not what decides.
   (OpenPiton fib under the recorder did not finish in 1500 s.) The sign of twin-vs-dual is code shape (footprint, hot arm twins, plane-unit count), not X residency.

Hence `HOTSEL_PCT` = 80 is never reached (max unit-level share 31.5 %): `CARC_TIERS=auto` chooses the dual form for every design. Per-cluster mixing is not sound for speed either:
a twin cluster needs the hot bits of `xb` always set in tier S (`tiers_hot` module doc), so a dual cluster that reads a hot variable written by a twin cluster would see its guard always
fire. The coordinator's suggestion (mostly-clean clusters dual/`CARC_FINE`, mostly-X twin) therefore needs a cluster-level run-time test of the hot inputs' planes, not a static choice.

## 3. Sweep (CPU 5, 21 idle, min of 3, cycles G; machine load 13-16 from other lanes, +-2 % noise). All builds trained on `hello`, v6 binary for `auto`, v5 for `base/twin/dual`

`auto` = `CARC_TIERS=auto` with the chooser (= dual form for every design; the tier-S-unused fallback never fired: S ran in 52-99 % of the training evaluations, OpenPiton 52 %).
Rows measured as `dual` (`CARC_TIER_HOT=dual CARC_TIER_KEEP=1`, same source as `auto`) are marked d. stdout md5 equals the base build's in every row; "= V" = equals Verilator's.

| design test | base | auto | auto/base | Verilator | stdout |
|---|---:|---:|---:|---:|---|
| Vortex saxpy | 112.6 | 110.4 d (twin 108.9) | 0.98 | 79.2 | = base (documented X lines differ from V) |
| Vortex sgemm | 143.4 | 137.0 d (twin 153.9) | 0.955 | 87.2 | = base |
| BlackParrot cmark | 105.9 | 104.8 d (**twin 604.3**) | 0.99 | 79.9 | = V |
| HammerBlade amoadd | 145.1 | 144.7 d | 1.00 | 150.1 | = base (documented diff) |
| E203 cmark / dhry | 140.9 / 168.4 | 140.4 / 168.5 d | 1.00 / 1.00 | 175.2 / 176.2 | = V |
| Servant cmark / dhry / phil | 158.2 / 162.1 / 165.9 | 166.4 / 170.0 / 174.1 d | **1.05 / 1.05 / 1.05** | 153.2 / 154.6 / 172.0 | = V |
| EH2 cmark / iccm / iccm_mt / mt | 80.7 / 88.9 / 113.0 / 144.4 | 77.0 / 83.7 / 108.0 / 140.1 d | 0.95 / 0.94 / 0.96 / 0.97 | 135 / 133 / 130 / 157 | = V |
| EH2 dhry / dhry_mt | 120.4 / 140.9 | 113.6 / 134.1 d | 0.94 / 0.95 | 136.9 / 130.3 | = V |
| EH1 cmark / iccm / dhry | 162.0 / 242.8 / 271.2 | 164.0 / 243.0 / 274.8 d | 1.01 / 1.00 / 1.01 | 219 / 223 / 225 | = V |
| E906 cmark / memcpy | 327.3 / 346.1 | 308.7 / 313.3 d | 0.94 / 0.91 | 366.9 / 378.4 | = V |
| C906 cmark / memcpy | 92.8 / 129.0 | 90.9 / 121.5 | 0.98 / 0.94 | 128.2 / 135.0 | = V (**cmark CRC right under the chooser**) |
| EL2 cmark / iccm / dhry | 91.2 / 105.8 / 124.3 | 91.9 / 106.1 / 126.1 | 1.01 / 1.00 / 1.01 | 170.6 / 185.7 / 182.0 | = V |
| E902 cmark / memcpy | 410.6 / 445.2 | 419.4 / 458.0 | 1.02 / 1.03 | 605.8 / 641.2 | = V |
| OpenPiton dhry | 102.2 | 95.7 (dual 95.3; twin not re-measured, v10-m4 +40 %) | 0.94 | 132.0 | = V |
| OpenPiton fib / token, BlackParrot dhry | not measured (budget) | | | | |

Not tie-or-win: **Servant +5 %**, E902 +2-3 %, EL2 +1 %, EH1 +1 %. Wins: EH2 -3 to -6 %, E906 -6 to -9 %, C906 -2 to -6 %, Vortex -2 to -4.5 %.
The twin form (`CARC_TIER_HOT=twin`, v5 build) is worse than dual on Vortex sgemm (+7 % vs base) and **catastrophic on BlackParrot cmark (5.7x, 1718 G instructions)**: a regression
of main since v10-m4 (v10-c906's memo-wrapper call or the `_qc` / arm twins), not investigated. Where v10-m4 saw losses of +10 % (E203, EH1 iccm) the current main shows none.

## 4. Not done / hand-back

* The chooser built from `hello` cannot be made predictive (section 2); the tier-S-unused fallback never fires on `hello` (S is entered in every design); what remains is the in-benchmark loss
  (Servant +5 %, E902 +2-3 %), which `hello` cannot see. A real fix is a form that is exact and cheap in both regimes (run-time test of a hot cluster's input planes with the fast
  branch kept, v10-tiers2 section 3), not a static choice.
* Build cost of `auto` was not re-measured here (v10-m4: 1.0-2.4x CPU).
* Main (v10-bpt) was not merged before the sweep.
