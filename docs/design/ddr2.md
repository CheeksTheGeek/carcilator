# DDR2 SDRAM device model at the pins (PLAN.md section 5.1 family; built exactly like docs/design/ddr3.md)

Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

Source of truth: JEDEC JESD79-2F (November 2009; owner-supplied, kept outside git at /mnt/ssd/carc-models-specs/ddr2/ and /root/hw-specs/jedec/ddr/; never committed).
Extracted, cited data: docs/ref/ddr2/ (timing.toml, speed_bins.toml, commands.toml, mode_registers.toml, features, pinout). Everything is written from the specification; no vendor model is used.

## What it is for

A user's DDR2 memory controller + PHY RTL drives DDR2 components at the pins. In simulation it needs devices that behave exactly as JESD79-2F says, reject every protocol and timing violation loudly, and
run fast. This model is those devices: drop-in SystemVerilog modules with the JEDEC pin names, one per component (x4/x8/x16, 256 Mb - 4 Gb, DDR2-400 .. 800), behind which a Rust device model runs under Carcilator.

## Decisions (DD1-DD9 mirror ddr3.md; the crates share structure, not code)

**DD1. Crates.** `ddr2` (pure Rust device model, a pin-event API, all state and checks) and `ddr2-carc` (the Carcilator foreign module + plusargs). Proprietary. No dependency between `ddr2` and `ddr3`.
**DD2. Pin timing: event driven.** Commands are sampled at CK rising crossings; write DQ/DM are sampled at both DQS edges, which sit tDQSS from CK; read DQS/DQ are driven edge aligned to CK (tAC = tDQSCK = tDQSQ = 0
nominal, a quarter clock of data valid window around every DQS edge). The foreign module is combinational (evaluated on every input change, `io.time()`).
**DD3. Bidirectional pins.** The shell splits DQ, DQS/DQS#, DM/RDQS: the model reads the resolved net and drives `*_out` + `*_oe`; DQS# is Hi-Z when EMR(1) A10 disables it (single-ended strobe); RDQS drives the DM pin of an x8.
**DD4. Four-state.** X/Z on a sampled command/address/control pin, on DQ/DM in a write burst, or on CKE / ODT is a reported protocol error; reads of unwritten or corrupted locations return X.
**DD5. Timing checker.** Every JESD79-2F AC parameter (timing.toml) is a named rule with min/max resolved for the configured speed bin (RU{tPARAM / tCK}). Violations: report (default) or fatal. The 400/533 columns carry absolute tCK / tCH / tCL, the 667/800
columns tCK(avg) and the jitter table; the model bounds every clock period to tCK + tJIT(per) (DDR2-667/800) or [tCK(min), 8000 ps] (DDR2-400/533) *defined here*.
**DD6. Functionality.** Power-up and initialization (§3.3.1: PRECHARGE ALL, EMR(2), EMR(3), DLL enable, DLL reset, PRECHARGE ALL, 2 REF, MRS, OCD default / calibration / exit), MR / EMR(1..3) with every field (§3.4), OCD drive(1) / drive(0) / adjust (§3.4.3), ODT with
tAOND / tAOFD, asynchronous ODT in power down, tANPD / tAXPD, tMOD (§3.4.5), command and CKE truth tables (§4.1-4.2), burst order BL4/BL8 sequential and interleave (Table 10), posted CAS / additive latency 0-5 with RL = AL + CL and WL = RL - 1 (§3.6.1), read and write
burst interrupts (BL8 by a same-direction command exactly two clocks later), PRECHARGE / PRECHARGE ALL with tRPA, auto precharge with tRTP and tDAL, refresh with up to eight postponed REF, self refresh (the extra REF after exit), active (fast / slow exit) and precharge power
down, DM, RDQS, single-ended DQS. Electrical chapters (6, IDD, capacitance) are out of scope; the derating of tIS / tIH / tDS / tDH by slew rate and tVAC are not modelled (base values at the reference slew, *defined here*).
**DD7. Memory.** Sparse page store per (bank, row); uninitialised cells read X (configurable); backdoor load/dump.
**DD8. Configuration.** `tools/ddr2/gen_shell.py <width> <density> <speed bin>` emits the component module.
**DD9. Rules.** `rules.rs` is the registry: every check is a `Rule` with its JESD79-2F citation and an `Owner` (Core = checked on the controller's pins; Produced = a device output timing produced inside its printed window). `tests/chk.rs` has a negative case one step
inside the limit that reports exactly that rule (plus listed shadow rules) and an at-limit positive for every Core rule; `chk_covers_every_core_rule` is the catalogue gate.

## Gates

* `cargo test --release -p ddr2` (KAT, CHK, FEAT, EDGE, smoke), `cargo clippy -p ddr2 --all-targets -- -D warnings`.
* `tools/ddr2/gen_ref.py` + `tools/ddr2/gen_tables.py --check` (the generated tables match the TOML).

## E2E

`tools/ddr2/run_all.sh <scratch>`: the width x speed bin x burst length x additive latency x burst type x density matrix under Carcilator with the reference controller `rtl/ddr2_ref_ctrl` (every run `DDR2: PASS` and `DDR2 VIOLATIONS: 0`), then one deliberate one-step
violation per rule (`+NEG=<n>`, 34 runs) that the device must name exactly. `tools/soak/sweep.sh ddr2 <scratch> 20` runs the same matrix with 20 seeds.

## Mutation

`tools/ddr2/mutate.sh` offsets every limit of the checker by one step (`crates/ddr2/src/mutation.rs`, cargo feature `mutation`); result and explained survivors in `docs/ref/ddr2/mutation-report.md`.
