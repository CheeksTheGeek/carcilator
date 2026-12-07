# DDR SDRAM (DDR1) device model at the pins (PLAN.md section 5.1 family; built exactly like docs/design/ddr3.md)

Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

Source of truth: JEDEC JESD79F (DDR SDRAM specification, 2008; owner-supplied, kept outside git at /mnt/ssd/carc-models-specs/ddr1/ and /root/hw-specs/jedec/ddr/; never committed).
Extracted, cited data: docs/ref/ddr1/ (timing.toml, speed_bins.toml, commands.toml, mode_registers.toml, features, pinout). Everything is written from the specification; no vendor model is used.

## What it is for

A user's DDR memory controller + PHY RTL drives DDR1 components at the pins. In simulation it needs devices that behave exactly as JESD79F says, reject every protocol and timing violation loudly, and run fast.
This model is those devices: drop-in SystemVerilog modules with the JEDEC pin names, one per component (x4/x8/x16, 128 Mb - 1 Gb, DDR200 .. DDR400 sorts), behind which a Rust device model runs under Carcilator.

## Decisions (DD1-DD9 mirror ddr3.md; the crates share structure, not code)

**DD1. Crates.** `ddr1` (pure Rust device model, a pin-event API, all state and checks) and `ddr1-carc` (the Carcilator foreign module + plusargs). Proprietary. No dependency on `ddr2` / `ddr3`.
**DD2. Pin timing: event driven.** Commands are sampled at CK rising crossings; write DQ/DM are sampled at both DQS edges, whose first rising edge lies 0.75 (DDR400: 0.72) .. 1.25 tCK after the WRITE command edge (WL = 1);
read DQS/DQ are driven edge aligned to CK (tAC = tDQSCK = tDQSQ = 0 nominal) with the CAS latency in half clocks (CL 2, 2.5, 3: the first beat at 2 x CL half clocks after the READ edge).
**DD3. Bidirectional pins.** The shell splits DQ, DQS (LDQS / UDQS): the model reads the resolved net and drives `*_out` + `*_oe`. There is no DQS#, no ODT pin, no RDQS.
**DD4. Four-state.** X/Z on a sampled command/address/control pin, on DQ/DM in a write burst or on CKE is a reported protocol error; reads of unwritten or corrupted locations return X.
**DD5. Timing checker.** Every JESD79F AC parameter (timing.toml, Tables 11 / 12) is a named rule with its value resolved for the configured speed bin (RU{tPARAM / tCK}). Violations: report (default) or fatal.
The clock period is bounded to [the bin's smallest specified tCK, the bin's largest maximum] and the per-CL band is checked when the mode register is written (*defined here*).
**DD6. Functionality.** Initialization (PRECHARGE ALL, EMRS DLL enable, MRS DLL reset, 200 clocks, PRECHARGE ALL, two AUTO REFRESH, MRS), MR / EMR (BL 2/4/8, sequential / interleave, CL 2 / 2.5 / 3, DLL, drive strength), command and CKE truth tables
(Tables 1 / 2), burst order (Table 3), BURST TERMINATE, read bursts truncated by a following READ, a BURST TERMINATE or a PRECHARGE of the same bank (X cycles after the READ: X pairs), write bursts truncated by a following WRITE,
auto precharge (internal precharge BL/2 after a READ, tWR after the write data), refresh (eight postponed: 9 x tREFI), self refresh (tXSNR, tXSRD), active / precharge power down (tXP = 1 clock), DM.
A WRITE or PRECHARGE that truncates a write burst, and a READ that truncates a write burst (DM-masked remainder), are reported as tWR / tWTR violations (the DM-masking variants are not modelled). Electrical chapters, QFC#, the optional CL 1.5 and the derating of tIS / tIH / tDS / tDH by slew rate are out of scope.
**DD7. Memory.** Sparse page store per (bank, row); uninitialised cells read X (configurable); backdoor load/dump.
**DD8. Configuration.** `tools/ddr1/gen_shell.py <width> <density> <speed bin>` emits the component module.
**DD9. Rules.** `rules.rs` is the registry: every check is a `Rule` with its JESD79F citation and an `Owner` (Core = checked on the controller's pins; Produced = a device output timing produced inside its printed window). `tests/chk.rs` has a negative case one step
inside the limit that reports exactly that rule (plus listed shadow rules) and an at-limit positive for every Core rule; `chk_covers_every_core_rule` is the catalogue gate.

## Gates

* `cargo test --release -p ddr1` (KAT, CHK, FEAT, EDGE, smoke), `cargo clippy -p ddr1 --all-targets -- -D warnings`.
* `tools/ddr1/gen_ref.py` + `tools/ddr1/gen_tables.py --check` (the generated tables match the TOML).

## E2E

`tools/ddr1/run_all.sh <scratch>`: the width x speed bin x burst length x burst type x density x CL matrix under Carcilator with the reference controller `rtl/ddr1_ref_ctrl` (every run `DDR1: PASS` and `DDR1 VIOLATIONS: 0`), then one
deliberate one-step violation per rule (`+NEG=<n>`, 23 runs) that the device must name exactly. `tools/soak/sweep.sh ddr1 <scratch> 20` runs the same matrix with 20 seeds.

## Mutation

`tools/ddr1/mutate.sh` offsets every limit of the checker by one step (`crates/ddr1/src/mutation.rs`, cargo feature `mutation`); result and explained survivors in `docs/ref/ddr1/mutation-report.md`.
