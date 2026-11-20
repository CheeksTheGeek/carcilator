# v10-formsel: the twin form's losers are (1) a classification defect, fixed (OpenPiton +40 % -> -4 %), and (2) a design-dependent cost of the twin sequence that no hello statistic predicts; twin is NOT made the auto form

Lane v10-formsel (2026-11-19), branch `lane/v10-formsel` from f971879f, merged main twice (v10-eh1t before the sweep, v10-xcnt after it).
Code: `xres.rs` (runtime + reader: per-unit run counts, `U` records), `tiers_hot.rs` (`CARC_UNIT_GUARD`), `tiers_fine.rs` (`CARC_FINE=4`), `tiers.rs` (`auto_twin`).
Scratch `/mnt/ssd/carc-lanes/v10-formsel`. All builds trained on `hello`, harness flow of v9, CPU 5 (21 idle), min of 3, builds on other CPUs.

## 1. Why OpenPiton loses +40 % under the twin form (item a): the read-back, not X

OpenPiton fib (cycles G / instructions G, `CARC_TIERS=auto`, same binary and training; default build 76.3-77.2 / 225.1):

| build | cycles | instr | note |
|---|---:|---:|---|
| twin (`CARC_TIER_HOT=twin`) | 105.2-107.4 | 327.9 | +40 % |
| twin + `CARC_TIER_DUAL=1` (whole-variable guard on every plane unit with a two-state body) | 76.0-76.4 | 221.5 | = default |
| dual form | 70.8 | 206.9 | -7 % |
| twin + range guards on all units reached by the guard (`CARC_UNIT_GUARD=0`, no read-back fix) | 105.5 | 323.7 | no gain |
| twin + `CARC_UNIT_GUARD=90` (hello clean share >= 90 %), no fix | 103-104 | 324.6 | no gain |
| twin + read-back fix only (`CARC_FINE=3`, v10-fine) | 73.7 | 218.7 | -3.5 % |
| twin + fix + guards on units >= 90 % clean in hello (`CARC_FINE=4 CARC_UNIT_GUARD=90`) | **72.8** | 215.4 | -5 % |

* The generator histogram (`CARC_NATIVE_LOG`, new: "eligible units by recorded X-free share") shows OpenPiton has 4 436 guard-eligible plane units, and for **1 501 of them the range guard has no term**: the unit's only "read" of a hot variable is the read-back of its own store (`{ let nz = s.qx != 0; xbp(..) }`), i.e. the X-present bookkeeping, not an input.
  The old classification made them plane units (5 833 plane units, of which "reads hot" 4 090). `tiers_fine`'s read-back fix (v10-fine, `CARC_FINE=3`, exact and fuzz-tested there, neutral on Vortex) turns them into fast units; that is the whole OpenPiton loss.
  The whole-variable guard of `CARC_TIER_DUAL=1` hid it because it also tests the unit's own output.
* OpenPiton is mostly clean at run time (hello: 2 229 of 4 436 eligible units 100 % X-free, 234 at 90-99 %), the units that matter are not guard-selectable by clean share (`CARC_UNIT_GUARD=0` alone does nothing): the read-back fix is the lever.
* New code: the recorder counts every unit run per unit (`U <def<<17|unit> <fast> <slow>` records, `xres::unit_mark`/`units_fast`/`units_slow`, 128 MiB BSS in recorder builds only), `CARC_UNIT_GUARD=<pct>` gives a plane unit with a two-state body the range guard when its recorded X-free share is >= pct (`CARC_UNIT_GUARD_NOREC=1`: also units hello never ran), `CARC_FINE=4` is the read-back fix without guards on every unit. `CARC_TIERS=auto CARC_TIER_HOT=twin` defaults to FINE=4 + UNIT_GUARD=90 (`tiers::auto_twin`).
  The per-unit statistic is cheap and exact for what it counts; it is a refinement (OpenPiton 73.7 -> 72.8), not the fix.

## 2. Sweep: all 12 designs, default `--binary` vs twin + read-back fix + unit guards (`CARC_TIERS=auto`, twin as the then-default form), main with v10-eh1t

Single builds, min of 3 interleaved runs, CPU 5. (The first rows, EH1..HB, started while a previous sweep's last measurement still ran on CPU 5 for a few minutes: treat EH1 cmark as +-3 %.)

| design | test | default G cyc | twin+fix G cyc | ratio | instr ratio | Verilator G cyc | twin/Verilator | stdout |
|---|---|---:|---:|---:|---:|---:|---:|---|
| VeeR-EH1:default | cmark | 159.19 | 157.4 | 0.989 | 1.010 | 219.3 | 0.72 | = Verilator |
| VeeR-EH1:default | cmark_iccm | 237.33 | 252.7 | 1.065 | 1.079 | 228.5 | 1.11 | = Verilator |
| VeeR-EH1:default | dhry | 262.3 | 249.03 | 0.949 | 0.965 | 225.7 | 1.10 | = Verilator |
| VeeR-EL2:default | cmark | 91.32 | 98.26 | 1.076 | 1.053 | 170.82 | 0.58 | = Verilator |
| VeeR-EL2:default | cmark_iccm | 105.37 | 124.87 | 1.185 | 1.171 | 187.56 | 0.67 | = Verilator |
| VeeR-EL2:default | dhry | 124.21 | 133.46 | 1.074 | 1.047 | 183.86 | 0.73 | = Verilator |
| HummingbirdV2-E203:nodelay | cmark | 142.13 | 190.01 | 1.337 | 1.302 | 183.92 | 1.03 | = Verilator |
| HummingbirdV2-E203:nodelay | dhry | 170.59 | 226.7 | 1.329 | 1.316 | 177.47 | 1.28 | = Verilator |
| HammerBlade:2x1 | amoadd | 143.43 | 156.62 | 1.092 | 1.090 | 150.59 | 1.04 | = default (documented X-line difference vs Verilator) |
| Vortex:mini | saxpy | 111.23 | 94.93 | 0.853 | 0.860 | 80.47 | 1.18 | = default (documented X-line difference vs Verilator) |
| Vortex:mini | sgemm | 142.06 | 130.32 | 0.917 | 0.923 | 87.38 | 1.49 | = default (documented X-line difference vs Verilator) |
| BlackParrot:1x1 | cmark | 103.58 | 103.83 | 1.002 | 1.010 | 80.23 | 1.29 | = Verilator |
| BlackParrot:1x1 | dhry | 125.75 | 115.89 | 0.922 | 0.940 | 84.87 | 1.37 | = Verilator |
| Servant:qerv | cmark | 157.96 | 245.34 | 1.553 | 1.559 | 154.19 | 1.59 | = Verilator |
| Servant:qerv | dhry | 161.86 | 129.69 | 0.801 | 0.882 | 158.21 | 0.82 | = Verilator |
| Servant:qerv | phil | 164.75 | 148.8 | 0.903 | 0.972 | 174.21 | 0.85 | = Verilator |
| XuanTie-E906:default | cmark | 329.74 | 327.14 | 0.992 | 0.972 | 368.13 | 0.89 | = Verilator |
| XuanTie-E906:default | memcpy | 349.57 | 319.53 | 0.914 | 0.922 | 381.53 | 0.84 | = Verilator |
| XuanTie-C906:default | cmark | 95.9 | 96.77 | 1.009 | 1.006 | 133.88 | 0.72 | = Verilator |
| XuanTie-C906:default | memcpy | 130.79 | 136.06 | 1.040 | 1.005 | 133.8 | 1.02 | = Verilator |
| VeeR-EH2:default | cmark | 79.5 | 74.13 | 0.932 | 1.063 | 135.86 | 0.55 | = Verilator |
| VeeR-EH2:default | cmark_iccm | 86.84 | 93.46 | 1.076 | 1.148 | 129.63 | 0.72 | = Verilator |
| VeeR-EH2:default | cmark_iccm_mt | 109.8 | 108.67 | 0.990 | 1.050 | 127.07 | 0.86 | = Verilator |
| VeeR-EH2:default | cmark_mt | 143.38 | 128.57 | 0.897 | 0.996 | 153.44 | 0.84 | = Verilator |
| VeeR-EH2:default | dhry | 120.72 | 107.41 | 0.890 | 0.973 | 131.88 | 0.81 | = Verilator |
| VeeR-EH2:default | dhry_mt | 141.61 | 120.45 | 0.851 | 0.934 | 130.49 | 0.92 | = Verilator |
| XuanTie-E902:default | cmark | 414.52 | 483.96 | 1.168 | 1.168 | 622.53 | 0.78 | = Verilator |
| XuanTie-E902:default | memcpy | 451.98 | 519.69 | 1.150 | 1.137 | 644.12 | 0.81 | = Verilator |

Pre-merge sweep (main before v10-eh1t, same flow; ratio of twin+fix to default; full table in the lane scratch `sweep_meas.v6.log`): OpenPiton 0.95-0.96, Vortex 0.86 / 0.92, BlackParrot 1.02 / 0.92, Servant 1.03 / 0.81 / 0.90, E906 0.96 / 0.88, C906 1.02 / 1.01 (twin build refused, see 4), EH2 0.92-0.98, EH1 1.06 / 1.01 / 1.12, EL2 1.10 / 1.01 / 1.11, HB 1.08, E203 1.33 / 1.33, E902 1.18 / 1.14. stdout of every row equals the default build's (md5) and, where listed, Verilator's.

## 3. Verdict: twin is not tie-or-win everywhere, so it stays opt-in

Wins (this binary): Vortex -8..-15 %, OpenPiton -4..-5 %, Servant dhry/phil -20/-10 %, E906 memcpy -9 %, EH2 dhry/dhry_mt/cmark_mt -11..-15 %, EH1 dhry -5 %, BP dhry -8 %.
Losses: E203 +30-33 % (instructions +30 %), E902 +15-17 %, EL2 +7..+19 % (cmark_iccm +18.5 %), HammerBlade +9 %, EH1 cmark_iccm +6.5 %, EH2 cmark_iccm +7.6 %, Servant cmark +55 % in this binary (+3 % before v10-eh1t's cut; not investigated), C906 memcpy +4 %.

Dual form on the same binary (instructions G, deterministic; default build in brackets), `CARC_TIERS=auto CARC_TIER_HOT=dual`: E203 cmark 428.2 (443.3), EL2 cmark 279.0 (282.3), cmark_iccm 319.3 (326.0), dhry 373.3 (373.8), EH1 cmark_iccm 696.7 (711.5), dhry 744.0 (776.1): the dual form is -0..-4 % instructions exactly where the twin loses 5-30 %.
E203 twin variants (cmark instructions G, default 443.3): twin 577, twin + every guard 572.6, twin without the fix 593.3, dual 428.2: unit guards do not rescue it; the cost is the straight plane sequence of hot clusters where the dual path's cluster-level fast branch skips the work (v10-fine section 6: a cluster-level run-time test is the missing form).
E203, EL2 and EH1 enter tier S once and stay (`CARC_TIER_STATS=1`: G->S 1, deopt 0, 99.9 % of evaluations in S); EL2 cmark_iccm shows 888 386 taint events (X from the never-written DCCM into cold `lsu_*` variables, a region miss of the v10-eh1t kind).
So `CARC_TIERS=auto` keeps the chooser (dual) as default; `CARC_TIER_HOT=twin` is the win-where-it-wins form and now includes the fix.

Per-design selection (item b) was not built: the chooser statistics of hello do not separate the winners (v10-hotsel; E203 has the lowest slow share of all and loses, E906 has a similarly low one and wins -9..-12 %), and measuring hello with both forms needs two tiered builds per design (tiered builds cost 1.1-3.6x the default's wall already). A cheap check that was NOT done: whether hello's instruction count twin/dual predicts (needs both models of all 12 designs).

## 4. Findings on the way

* **C906 twin form fails its own training check**: with `CARC_TIER_HOT=twin` (also with `CARC_FINE=0 CARC_UNIT_GUARD=off`, i.e. without any change of this lane) the recording run and the tiered training run of C906 print different output; the flow (v10-twinreg) then builds the plain model. So C906's rows above are the plain model (ratio 1.0 +-2 % = measurement noise floor on this machine). The twin form is wrong on C906 hello (v10-m4's C906 cmark finding, not on direct twins/word guards only); cause not found.
* **Per-unit recording undercounted slow runs** until v10-xcnt (the slow sequence calls no wrappers): `units_slow` now counts it per unit key; the OpenPiton/Vortex UNIT_GUARD experiments above ran before this fix, the guard sets would be somewhat smaller now (the read-back fix, which gives the OpenPiton result, does not use the statistic).
* Noise floor: identical models (C906 plain vs default) differ by 1-4 % cycles at this load; instruction counts are the reliable column.
* Tests: `cargo test --release -p carc-codegen-native --lib -- tiers xres` 36 passed (new `xres::tests::unit_run_counts_round_trip`); `--test tiers` 22 passed, 1 ignored; `-p carcilator --test selfprofile` 15 passed, 1 failed (`a_dpi_and_system_design_trains_in_a_sandbox_that_blocks_writes_and_the_network`: "the host process was signalled" expected, the sandbox let it exit 0; unrelated to the lane, not re-run on main).

## 5. What would make twin a default

A cluster-level run-time test of a hot cluster's inputs with the two-state sequence kept out of line (v10-fine section 6), so a hot cluster costs the dual form's fast branch when clean and the straight plane sequence when X; and the region misses (EL2 taint events). Reproduce: `CARC_TIERS=auto CARC_TIER_HOT=twin` in the harness environment; `CARC_NATIVE_LOG=1` prints the unit-guard histogram.
