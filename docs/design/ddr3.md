# DDR3 SDRAM device model at the pins (PLAN.md section 5.1 family; built exactly like docs/design/ddr4.md)

Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

Source of truth: JEDEC JESD79-3F (July 2012; owner-supplied, kept outside git at /mnt/ssd/carc-models-specs/ and /root/hw-specs/jedec/ddr/; never committed).
Extracted, cited data: docs/ref/ddr3/ (timing.toml, speed_bins.toml, derating.toml, commands, mode registers, features, pinout). Everything is written from the specification; no vendor model is used.

## What it is for

A user's DDR3 memory controller + PHY RTL drives DDR3 components at the pins. In simulation it needs devices that behave exactly as JESD79-3F says, reject every protocol and timing violation loudly, and
run fast. This model is those devices: drop-in SystemVerilog modules with the JEDEC pin names, one per component (x4/x8/x16, 512 Mb - 8 Gb, DDR3-800 .. 2133), behind which a Rust device model runs under Carcilator.

## Decisions (DD1-DD9 mirror ddr4.md; the crates share structure, not code)

**DD1. Crates.** `ddr3` (pure Rust device model, a pin-event API, all state and checks) and `ddr3-carc` (the Carcilator foreign module + plusargs). Proprietary. No dependency between `ddr3` and `ddr4`.
**DD2. Pin timing: event driven.** Commands are sampled at CK rising crossings; write DQ/DM are sampled at both DQS edges, which sit tDQSS from CK; read DQS/DQ are driven edge aligned to CK (tDQSCK = tDQSQ = 0
nominal). The foreign module is combinational (evaluated on every input change, `io.time()`), detects CK/CK# and DQS/DQS# crossings itself and checks setup, hold and strobe timing against those edge times.
**DD3. Bidirectional pins.** The shell splits DQ, DQS/DQS#, DM/TDQS: the model reads the resolved net and drives `*_out` + `*_oe`; DQS is single-ended-pair (DQS, DQS#) only.
**DD4. Four-state.** X/Z on a sampled command/address/control pin, on DQ/DM in a write burst, or a metastable DQS crossing is a reported protocol error; reads of unwritten or corrupted locations return X.
**DD5. Timing checker.** Every JESD79-3F AC parameter (timing.toml) is a named rule with min/max resolved for the configured speed bin with the round-up rule of Specific Note e (13.3). Violations: report (default) or fatal.
**DD6. Functionality.** Reset and initialization (§3.3), MR0-MR3 with every field (§3.4), command and CKE truth tables (§4.1-4.2), burst order BL8/BC4/OTF (Table 3), DLL on/off (§4.5-4.6), clock frequency change (§4.7),
write leveling (§4.8), SRT/ASR (§4.9), MPR (§4.10), READ/WRITE with AL/CL/CWL and auto-precharge (§4.11-4.14), refresh with postpone/pull-in (§4.15), self refresh (§4.16), power-down fast/slow exit (§4.17), ODT incl.
dynamic and asynchronous ODT (§5), ZQ calibration (§5.5), TDQS. Resistances are recorded, not simulated. Electrical chapters 6-12 are out of scope.
**DD7. Memory.** Sparse page store per (bank, row); uninitialised cells read X (configurable); backdoor load/dump.
**DD8. Configuration.** `tools/ddr3/gen_shell.py <width> <density> <speed bin>` emits the component module.
**DD9. DQ data eye.** DDR3 gives setup and hold in time against Vref levels: tDS(base)/tDH(base) per threshold with the slew-rate derating of Tables 77-80 (13.6). `eye.rs` computes, per bit, the window [DQS edge - tDS_total,
DQS edge + tDH_total] from a configured DQ/DQS slew pair; a write bit that transitions inside it is the named violation `tDS` / `tDH` and is stored X. The slews are inputs of the model (*defined here*, the spec derates them but
never fixes the application's slew); tVAC cannot be checked on a digital pin. Opt-in (`Device::set_eye`); without it the zero-width rule (a change exactly at the DQS edge) is the only DQ check.

## Gates

* KAT-DDR3: every table in docs/ref/ddr3 is checked by a test (timing resolution per speed bin incl. rounding; speed-bin cells; MR encode/decode; command decode from the truth table; burst order; generated.rs hashes).
* CHK-DDR3: for every timing rule a negative test (violate it by one clock / one ps) that the checker reports with its own rule ID, and a positive test at exactly the limit; a catalogue gate fails when a rule has no pair.
* E2E-DDR3: a reference controller written in SV (init, MRS, ZQCL, write leveling, MPR read, random traffic with refresh, power-down, self refresh) drives the model under Carcilator across x4/x8/x16 and several speed
  bins with a scoreboard and 0 violations; one-step negative runs per controller rule are caught by exactly that rule.
* Mutation: every limit of the checker offset by one nCK/ps (`tools/ddr3/mutate.sh`); 0 unexplained survivors.
