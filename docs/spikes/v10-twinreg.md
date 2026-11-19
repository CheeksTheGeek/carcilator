# v10-twinreg: the "twin form is 5.7x slower on BlackParrot cmark" was a mis-simulating recorder revision (already fixed on main); the flow now notices such a training run

Lane v10-twinreg (2026-11-19), branch `lane/v10-twinreg` from c0bf3a8f. Code: `crates/carcilator/src/selfpgo.rs` (training output comparison). Scratch `/mnt/ssd/carc-lanes/v10-twinreg` (not committed).
Numbers: CPU 5 (21 idle), `perf stat :u`, other lanes' builds ran on other CPUs, so cycles are +-2 %; instructions are deterministic.

## 1. The finding: main does not have the regression

v10-hotsel measured BlackParrot cmark (`+iterations=8`, the test's default) as base 105.9 G, `CARC_TIER_HOT=twin` 604.3 G cycles (1718 G instructions), same stdout. On main (c0bf3a8f), same flow
(`CARC_TIERS=auto CARC_TIER_HOT=twin CARC_TIER_KEEP=1`, trained on `hello`), and also with `CARC_TIERS=1 CARC_TIER_HOT=twin CARC_XRES_IN=` the v10-tiers2 `bp.xres` and the v10-hotsel `cen6` recording:

| BlackParrot 1x1 cmark | cycles G | instr G |
|---|---:|---:|
| base, `+iterations=8` | 104.84 | 269.18 |
| twin, auto flow | 107.95 | 278.36 |
| twin, `CARC_TIERS=1` + tiers2 `bp.xres` | 108.68 | 275.88 |
| twin, `CARC_TIERS=1` + hotsel `cen6` recording | 106.10 | 275.88 |
| base / twin `+iterations=1` | 18.24 / 18.27 | 45.23 / 46.34 |
| base / twin dhry `+iterations=300` | 9.42 / 8.87 | 21.50 / 20.93 |

Tier S is entered once and stays (G->S 1, deopts 0, 163 taint events, 99.7 % of the static evaluations in S, as v10-bpt found), stdout md5 equal to the base build's.
So the twin form costs +3 % on cmark (-6 % on dhry) here, the known "tie" of v10-bpt, not 5.7x. None of the suspects (v10-c906 memo wrapper, v10-bpt `_qc` twins, v10-arm2s, v10-local) is involved:
the twin form built from main needs no knob (`CARC_TIER_MEMO`, `CARC_TIER_ARMINL`) to be fast.

## 2. What hotsel's 604 G was

Bisect by building the carcilator binary of a commit and running the same flow:

| carcilator at | training run (recorder build) | x region | BlackParrot cmark `+iterations=1` twin |
|---|---|---|---|
| c0bf3a8f (main) | 1.5 s, finishes, 1395 samples | 17 080 of 28 783 variables | 18.27 G |
| 66c466ff (v10-bpt, has no hotsel code) | 1.5 s, finishes, 1395 samples | same | (not run) |
| 4a6262b7 (hotsel branch, between hotsel's v5 and v6 binaries) | **10.1 s: cut by the watchdog**, 44 288 samples | 20 000 variables | **111.3 G cycles, 268.5 G instr (6.1x)** |

At 4a6262b7 the instrumented recorder model of BlackParrot does not simulate the same design: run by hand it prints `bp_cce_fsm.sv:420: Assertion failed` and never reaches `$finish`
(main's finishes with `[BSG-PASS]`). The "second half" window of that run is an idle, broken design, its region is a different set, and with it the tier-S dynamics are wrong:
544 300 taint events (main: 163), the cold variables of the data cache and TLB data (`ld_data_set_select_mux.data_masked` 12 470, `mem_reg.data_i` 10 114 each) are X in tier S over and over. The
tiered model itself is exact (stdout equals the base's), it is just never in the state its region assumed. That is the 5.7x. The code of that recorder revision (hotsel's cluster-level
`slow_mark` prefix in the guarded slow branch plus the `cl_enter/cl_leave` wrapper, `2d80c946`..`4a6262b7`) was replaced by the unit-run counters of `80beb12e` before the merge; main contains only
that final form, the recording of which is correct. Not bisected further than the two commits (the revision is not on main; why the prefix changed the simulation was not chased).

## 3. The silent part, fixed: the training output was discarded

The training run's stdout/stderr went to `/dev/null`, so a recorder (or tiered) build that mis-simulates its own training run was invisible: the run was cut or finished, a region was recorded, the build went on.
Now `selfpgo::train` keeps the first 1 MiB of each training run's output. In the tiered flow (`CARC_TIERS=auto|auto2`, pass 0 = recording run, pass 1 = tiered run) the two outputs of the same
deterministic simulation must agree on what both have (one may be a prefix of the other when the watchdog cut a run): `outputs_disagree`. If they do not, the flow prints
`%Warning: carcilator: self-profile: the recording run and the tiered run of the training simulation printed different output; building the plain model (the X region is not used)` and takes the
existing "tier S unused" exit (plain source, its own training run); `CARC_TIER_KEEP=1` does not override it, a wrong model is not kept. On the bad 4a6262b7 recorder this is exactly the case
(assertion lines against `[BSG-PASS]`). Cost: none measurable (a reader thread on the pipe; the child's stderr is merged into stdout inside the sandboxed `sh`).

## 4. Tests

* `selfpgo::tests::training_outputs_may_differ_only_beyond_the_shorter_one` (prefix allowed, empty allowed, a differing line or an assertion-vs-pass pair detected).
* BlackParrot cmark twin build on this branch: no warning printed (outputs agree), speed as in section 1.

## 5. Sweep of the twin form on main (`CARC_TIERS=auto CARC_TIER_HOT=twin CARC_TIER_KEEP=1`, trained on `hello`; base = same binary, default flow; min of 2-3 runs where noted)

| test | base cycles / instr G | twin cycles / instr G | stdout |
|---|---:|---:|---|
| Vortex saxpy | 116.4 / 232.9 | 99.2 / 204.0 | md5 equal, TEST PASSED |
| Vortex sgemm | 145.0 / 266.7 | 128.1 / 253.5 | md5 equal |
| EH2 dhry_mt | 142.3, 141.8 / 354.0 | 131.4, 138.3 / 325.8 | md5 equal |
| C906 cmark (CRC 0xe714 / 0x1fd7 / 0x8e3a / 0x7de8, "Correct operation validated") | 95.7, 96.1 / 220.1 | 97.2, 96.6 / 231.6 | md5 equal |
| BlackParrot cmark / dhry | section 1 | section 1 | md5 equal |

(hotsel's "twin +7 % on Vortex sgemm" is not present on main either: 0.88x of base here.) The auto flow still chooses dual (hotsel), so none of this changes a default.
