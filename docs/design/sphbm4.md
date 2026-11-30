# SPHBM4 (standard-package HBM4) device model at the pins

Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

Source of truth: JEDEC JESD330-4 v1.0 (June 2026) and its bump-map addendum (owner-supplied, kept outside git at /mnt/ssd/carc-models-specs/sphbm4/; never committed).
Extracted, cited data: docs/ref/sphbm4/. Built the way DDR4 was (docs/design/ddr4.md): crate `sphbm4` (pure Rust device model), crate
`sphbm4-carc` (Carcilator foreign module + plusargs), tools/sphbm4 (generators, build/run/mutation scripts), rtl/sphbm4_ref_ctrl (a reference
controller written by us). No vendor model is used. Proprietary.

## What it is for

A host (compute die, ASIC or FPGA) drives SPHBM4 stacks through a serialised, 4x faster, 18-lane-per-channel interface (the standard-package
cousin of HBM4). In simulation it needs devices that accept exactly what JESD330-4 says, reject every protocol and timing violation loudly, and
run fast. One model instance is one **quad channel** (four HBM4 channels, eight pseudo channels, one FEC-coded CA bus, one WCK/RCK pair); a stack is eight of them
plus the shared RESET_n / IEEE 1500 / CATTRIP pins.

## Decisions

**SD1. Crates.** Decision (2026-11-30, evidence in docs/ref/sphbm4/deltas-vs-hbm4.md): SPHBM4 is NOT a configuration of `crates/hbm4`. `hbm4::Device::eval` takes HBM4 channel pins only (CK, R/C, APAR, DQ, WDQS/RDQS, DBI, DPAR); it has no entry for decoded row/column words, its limits are the HBM4 ones, and parity/DBI cannot be removed from the rule set, so reuse would mean regenerating four channels of HBM4 pins per UI from the FEC bus and then re-deriving every limit. `crates/hbm4` stays unchanged (its E2E and mutation results cannot move); its `Sphbm4Hbi` variant keeps modelling the internal channel for a user RTL of the SPHBM4 buffer die. `sphbm4` and `sphbm4-carc` (not a workspace member, Cargo.toml generated from `Cargo.toml.in` like ddr4-carc). The core has no
simulator dependency and exposes `Quad::eval(t_fs, &PinsIn) -> PinsOut`.

**SD2. Time.** The API time unit is **femtoseconds** (`t_fs: u64`), a documented deviation from DDR4's picoseconds: a UI is tWCK/2 = 31.25 ps at 32 Gbps and 21.75 ps at 46 Gbps, so ps would round every
edge. Carcilator designs use `` `timescale 1fs/1fs ``; the foreign module converts with `TIME_UNIT_FS` as in ddr4-carc. Internal bookkeeping is in UI counts (WCK edge
numbers) and half-CK ticks; the real time is used only for analog-style rules (tINIT*, tREFI, WCK period/duty, the RX eye).

**SD3. Event-driven.** `eval` is called on every input change. The model detects WCK crossings, counts UIs, samples CA/DQ lanes with their history at the sampling
instant (choice M5), and advances the internal HBM channel by one CK-edge tick per decoded frame. Outputs change only at evaluations (choice M6).

**SD4. Two layers inside `sphbm4`.**
* `core` (module `chan`): one HBM4 channel (2 PCs, 16-64 banks), fed with decoded `(row 10b, col 8b)` per CK edge; owns mode registers, bank FSMs, the timing checker, refresh/RFM/DRFM, power-down/self-refresh, the sparse memory, the data path with ECC severity;
* `phy` (module `quad`): WCK tracking and checks, CA deframing with the RS(11,9) x 2 decoder, AW_L/DW_L/DR_L latencies, DQ lane (de)serialisation, RCK/ER/WSO outputs, training status, init sequencing;
* `ieee1500`: the test port and WDRs, independent of both; the reference controller uses it for MRS-free configuration checks and training control.
Tests reach every rule through the pin interface (module `host`: a pin-level driver that encodes frames and toggles WCK), not only at the core.

**SD5. Four-state.** `Bits` pairs val/unk planes (X or Z). X/Z on a sampled CA lane inside a frame, on a DQ lane inside a write window or on WCK is reported (rules `X(CA)`,
`X(write data)`, `X(clock)`); reads of never-written or violated locations return X on the lanes.

**SD6. Tiers.** F functional / S state-only / X out of scope exactly as marked in features.md. Not functional (S): MISR accumulation, DCA/DCM, WOSC, self repair, repair, MBIST, EXTEST content. Out (X): electrical, DA port, power ramp.

**SD7. Timing checker.** Every parameter of timing.toml is classified (`classify_param`): a core rule, a feature-owned rule, a device output guarantee, a latency term,
an eye-covered input offset, a host-only/statistical parameter (not checkable in simulation, with the reason) or the refresh interval. Each rule is a named `Rule` with its citation and
its limit resolved per speed bin and configuration; vendor-undefined values come from `timing.toml kind = "defined"` and `Options::overrides`.
Violations are reported (default) or fatal (`+SPHBM4_STRICT`); the access's data becomes X where the standard gives no defined result.

**SD8. Gates.** KAT (generated tables, table decode, FEC code vs an independent bit-serial third computation, serialisation maps, severity encodings), CHK (negative one-step + positive at-limit per rule, at the pins), catalogue (every timing.toml
parameter classified, every rule documented and tested), E2E under Carcilator with scoreboard and one-step negative runs per controller rule caught by exactly that rule, mutation (every limit +-1: no unexplained survivor).

**SD9. Simulation cost.** Carcilator evaluates the foreign module on every WCK and data change (16 GHz => 32 G evals/s of model time). Initialisation waits (tINIT1/3/11/12, tPW_RESET: 0.2-4 ms) are scaled by `INIT_SCALE` in E2E runs (M11); Rust unit tests prove the full-length limits. E2E runs use the 22.4 Gbps bin at a reduced WCK frequency.

**SD10. Configuration.** `tools/sphbm4/gen_shell.py <quad> <density/config> <bin>` emits the quad-channel module with exactly the JEDEC pin names; a stack shell instantiates eight with shared globals.

## Status (2026-11-30)

* **Model** `crates/sphbm4` (standalone, see SD1): 90 named rules, 126 `timing.toml` parameters classified, KAT (RS code, command codecs), CHK (101 cases = a one-step-short run that must report exactly its rule, plus an at-limit run that must report nothing, all at the pins through `host.rs`; WCK / power-up / self-refresh restart / IEEE 1500 cases in `tests/chk_pin`, IEEE 1500 timing against a recording device), catalogue gate (every rule covered or listed with its reason: only `tWRMRS` is structural; the gate is itself tested against a removed case), 4 positive-only cases for PDE entry limits that no placement can undershoot.
* **E2E** `crates/sphbm4-carc` + `rtl/sphbm4_ref_ctrl` + `tools/sphbm4/{gen_shell.py,build.sh,run_all.sh}`: four reference controllers (command scheduler of the HBM4 reference, independently written) behind a host PHY that serialises them onto WCK / CA (RS(11,9) x 2) / 18 DQ lanes per channel. Seven configurations (bins 22.4 / 26.7 / 32.0, 24 / 32 Gb, 4 / 8 / 16-high, AW_L 1 and 2, metadata lanes) run 600 transactions per controller with 0 violations; 26 one-step negatives each caught by exactly its rule (tRRDS / tRRDL / tFAW at a fast configuration, where their limits exceed the three-slot ACT), a bogus NEG id is rejected. `docs/ref/sphbm4/e2e-results.txt`.
* **Mutation** `tools/sphbm4/mutate.sh`: 190 mutants, 116 killed, 42 equivalent by pin granularity (verified by killing the same limit one granule away), 4 structural, 28 without a numeric limit, 0 unexplained (`docs/ref/sphbm4/mutation-report.md`).
* **Findings that changed the model or the references**: the IEEE 1500 sequencing check compared SelectWIR against levels instead of changes (the host's WIR load violated Fig 99); the tCKTPH / tCKTPL pulse widths are relative to the minimum tCKTP, not the measured period (a gated test clock flagged every pause); a violated-every-cycle limit made the stored violation list unbounded (now capped, the counts stay exact); the mutation marker was written on every consultation (a file write per WCK edge).

### Gaps

* E2E does not drive the IEEE 1500 port or run the training procedures (default lane codes, `WRST_n` low): both are covered at the pins in `cargo test`. CA FEC errors (CE / UE) are injected only in Rust tests.
* The RS(11,9) x 2 code (generator roots a^1, a^2, lane / nibble layout) is the choice M2 of features.md: the standard names only the field polynomial; model and RTL agree because both are ours.
* The highest E2E WCK frequency is bounded by the MR ranges (tRAS needs MR4 <= 63 nCK, tWR MR3 <= 63 nCK): tCK >= about 0.52 ns with the example values of timing.toml.
* A PREab restarts the precharge time of an idle bank and cuts a pending auto precharge short (model rule, features.md); the controller follows it.
* On-die ECC arithmetic, MISR accumulation, DCA/DCM, WOSC, self repair, DA port, electrical chapters: not modelled (tier S / X of features.md).
