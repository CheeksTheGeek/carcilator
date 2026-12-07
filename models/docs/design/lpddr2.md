# LPDDR2 SDRAM / NVM device model at the pins (owner: DRAM pins first; same method as DDR4, docs/design/ddr4.md)

Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

Source of truth: JEDEC JESD209-2F (June 2013; owner-supplied, kept outside git). Extracted, cited data: `docs/ref/lpddr2/`.
Everything is written from the specification; no vendor model is used. No dependency on the `ddr4` crate (the pin layer and checker
framework are re-implemented for the LPDDR2 interface).

## What it is for
A user's LPDDR2 controller + PHY drives LPDDR2 components at the pins. The model is those devices: `crates/lpddr2` (pure Rust: pin-event API,
state, checks) and `crates/lpddr2-carc` (Carcilator foreign module + run-time plusargs), with `tools/lpddr2/gen_shell.py` emitting the JEDEC pin
module for a configuration. S2, S4 and LPDDR2-N (NVM) are one model with a `Kind` in the configuration; the differences are data and a few
branches (features.md table).

## Decisions
**LP1. Event-driven, like DDR4 (DD2).** The foreign module is combinational (evaluated on every input change, `io.time()` in ps). The device detects
CK_t/CK_c crossings, latches CS_n / CKE and CA0-9 at the rising crossing and the falling half of the 10-bit DDR CA word at the falling crossing
(the command is time-stamped by its rising edge), samples DQ / DM at the DQS_t/DQS_c crossings of every byte lane, and checks setup / hold
against the change times of each pin.
**LP2. Outputs.** Read DQ/DQS leave at CK edges (beat i at RL clocks + i half clocks; tDQSCK = 0 nominal); the shell delays them by `tDQSCK_PS`
(2.5-5.5 ns, longer than a half clock at most bins) with a transport delay, not an inertial one. The model drives the DQS preamble one clock
ahead (>= tRPRE) and the postamble half a clock. DM/DNV is driven only on devices that implement DNV.
**LP3. Four state.** X on a sampled CA / CS_n / CKE pin, X on DQ / DM inside a write burst, a metastable DQS crossing are reported protocol
errors with pin, time and command. Never-written cells read X (configurable); PASR-masked regions and everything after DPD / a violated
access read X.
**LP4. Checker.** Every limit is a named `Rule` (`rules.rs`: name, owner, JESD209-2F source) resolved from `generated.rs` (timing.toml) by
`Timings` for the configured speed bin with `RU` rounding. All limits go through `Device::need` so the mutation hook covers all of them
(`mutation` feature, `tools/lpddr2/mutate.sh`). A violation is reported (default) or fatal (`+LPDDR2_STRICT`).
**LP5. Kinds as data.** `Kind::{S2, S4, Nvm}`: tCCD 1 vs 2, interrupt / BST on even clocks, Table 51 vs 52, PRE / tWR vs PREACT / tWRA, ZQ ignored
on S2, MR16/17 forms, REFpb on 8-bank only, bins 466/266/200 NVM only, tRCD Fast / Typ / Slow (SDRAM) vs MR21 (NVM). Vendor-specific NVM
values are `Options` fields marked "defined here".
**LP6. Memory.** SDRAM: sparse page per (bank, row), four-state words of the configured width. NVM: sparse array in rows of RDB size, RAB/RDB
per row buffer, overlay window registers over the array address space (writes to the array only through the window).
**LP7. Time.** Rules are in whole clocks from the rising-edge index (`need`); absolute limits (tRAS max, refresh, init, self refresh) in ps.
The device is built for one operating tCK(avg); the boot clock (tCKb 18-100 ns) is allowed before MR0.DAI clears.

## Gates
* KAT-LPDDR2: `docs/ref/lpddr2` tables are checked by tests (timing resolution per bin incl. rounding, MR encode/decode, command decode from
  Table 60, burst orders Tables 21/22, geometry Table 3, refresh Tables 101/102).
* CHK-LPDDR2: for every rule a negative test (one clock / one ps inside the limit: exactly that rule reported) and a positive test at exactly
  the limit (nothing reported); the catalogue gate fails on any `timing.toml` parameter that is neither a rule nor classified output / clock
  statistic / not observable, and on any `Rule` without a scenario.
* E2E-LPDDR2: `rtl/lpddr2_ref_ctrl` (a reference controller written from the specification) drives S4 and NVM models under Carcilator with a
  scoreboard, x16 / x32, several bins; one-step negatives per controller rule.
* Mutation: every limit +-1 nCK / ps; 0 unexplained survivors (`docs/ref/lpddr2/mutation-report.md`).
