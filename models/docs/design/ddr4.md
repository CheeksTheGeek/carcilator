# DDR4 SDRAM device model at the pins (PLAN.md section 5.1, owner: DRAM pins first)

Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

Source of truth: JEDEC JESD79-4C (owner-supplied, kept outside git at /mnt/ssd/carc-models-specs/; never committed).
Extracted, cited data: docs/ref/ddr4/ (timing.toml, speed_bins.toml, commands, mode registers, features, ODT, pinout).
Everything is written from the specification; no vendor model is used.

## What it is for

A user's memory controller + PHY RTL (ASIC or FPGA soft PHY) drives DDR4 components at the pins. In simulation it needs
DRAM devices that behave exactly as JESD79-4C says, reject every protocol and timing violation loudly, and run fast. This
model is those devices: drop-in SystemVerilog modules with the JEDEC pin names, one per component (x4/x8/x16, 2-16 Gb,
1600-3200), behind which a Rust device model runs under Carcilator.

## Decisions

**DD1. Crates.** `ddr4` (pure Rust device model: no simulator, a pin-event API, all state and checks; unit- and
scenario-testable on its own) and `ddr4-carc` (the Carcilator foreign module + run-time plusargs). Proprietary.

**DD2. Pin timing: an event-driven model, not a clocked one.** Commands are sampled at CK_t rising edges (§2.7 Table 3);
write DQ/DM_n/DBI_n are sampled at both DQS edges, which sit tDQSS from CK (§4.25.1); read DQS/DQ are driven edge
aligned within tDQSCK of CK (§4.24.1). The device therefore must see every CK and DQS edge with its time. The foreign module
is COMBINATIONAL (Carcilator evaluates it on every input change, `io.time()` gives the time): it detects CK_t/CK_c and
DQS_t/DQS_c crossings itself, samples command/address at CK rising crossings and DQ at DQS crossings, and checks setup,
hold and strobe timing against those edge times. Outputs change only at evaluations, i.e. at CK edges: read DQS toggles with
CK and read DQ changes with it (tDQSCK = 0, tDQSQ = 0 nominal); optional SV delays in the shell (`#tDQSCK`) model skew.

**DD3. Bidirectional pins.** Foreign ports are unidirectional, so the shell splits each inout (DQ, DQS_t/c, DM_n/DBI_n,
TDQS, ALERT_n): the model reads the resolved net as an input and drives `*_out` + `*_oe`; the shell does
`assign DQ = dq_oe ? dq_out : 'z`. The model ignores its own reflection while driving.

**DD4. Four-state.** X/Z on a sampled command/address/control pin, on DQ/DM inside a write burst, or a metastable DQS
crossing is a reported protocol error with pin, time and command; reads of never-written or corrupted locations (e.g. a write
whose data violated setup/hold, an access that violated tRCD) return X on DQ. Nothing is silently 0.

**DD5. Timing checker.** Every JESD79-4C timing parameter (timing.toml: tRCD, tRP, tRAS, tRC, tRRD_S/L, tFAW, tCCD_S/L,
tWTR_S/L, tWR, tRTP, tRFC1/2/4, tREFI and the refresh postpone/pull-in rules, tMRD, tMOD, tXPR, tXS/tXSDLL, tCKE, tCKESR,
tXP, tZQ*, tDQSS, tDSS/tDSH, tWPRE/tWPST, tRPRE/tRPST, tPAR_*, tCRC_*, tWLMRD/tWLDQSEN/tWLO, PDA, MPR, gear-down, CAL,
PPR, ...) is a named rule with min/max in nCK and ns resolved for the configured speed grade with §13.5 rounding.
Violations: report (default) or fatal (`+DDR4_STRICT`); the access's data becomes X where the spec gives no defined result.

**DD6. Functionality.** All digital behaviour of §3-§5: reset/initialization (§3.3), MR0-MR6 with every field (§3.5),
command and CKE truth tables (§4.1-4.2), burst order BL8/BC4/OTF (§4.3), DLL on/off and DLL-off mode (§4.4-4.5), clock
frequency change (§4.6), write leveling (§4.7), temperature-controlled and fine-granularity refresh (§4.8-4.9), MPR pages,
reads, writes and serial/parallel/staggered formats (§4.10), DM/DBI/TDQS (§4.11), ZQ (§4.12), VrefDQ training mode
(§4.13), per-DRAM addressability (§4.14), CS-to-CA latency (§4.15), write CRC with ALERT_n (§4.16), CA parity with the
error log and ALERT_n (§4.17), gear-down (§4.18), §4.19, programmable preambles/postambles and read preamble training
(§4.20-4.21), ACT/PRE/RD/WR with AL/CL/CWL/PL and auto-precharge (§4.22-4.25), refresh (§4.26), self refresh incl. LPASR
(§4.27), power-down (§4.28), maximum power saving mode (§4.29), connectivity test mode (§4.30), hPPR/sPPR row remap
(§4.32-4.33), equalization MRs (§4.34), ODT state machine: synchronous, dynamic and asynchronous ODT, RTT_NOM/WR/PARK
and their latencies (§5), as state and timing (resistance values are recorded, not simulated electrically). 3DS (C0-C2,
chip ID) is a later step. Electrical chapters (§8, §9, §11, §13.6-13.7) are out of scope for a digital model.

**DD7. Memory.** Sparse page store per (bank group, bank, row); uninitialised cells read X (configurable to 0 or a pattern);
backdoor load/dump API (D8: images, snapshots).

**DD8. Configuration.** `tools/ddr4/gen_shell.py <width> <density> <speed grade> [--3ds n]` emits the component module
(JEDEC Table 3 pin names, widths per configuration and density from §2.8 Tables 4-7), with the foreign core's parameters.

**DD9. DQ data eye.** The Rx mask of JESD79-4C §13.6 Table 171 (TdIVW, VdIVW, TdIPW, tDQS2DQ, tDQ2DQ) per speed grade and the read
skew limits tDQSQ / tQH are part of the model (crate `ddr4`, `eye.rs`): per-bit receiver offsets, a write whose DQ / DM_n bit transitions
inside the mask around its DQS edge is a named violation (`TdIVW`) and the bit is stored X, a pulse narrower than `TdIPW` is `TdIPW`. The
specification gives the mask in time and voltage; voltage is not simulated: the mapping of the effective VrefDQ (MR6, §4.13) into the time
window is *defined here* (a constant-slew ramp, `Vref +- VdIVW/2` band against the board's `Vcent_DQ`), documented in `eye.rs`. Opt-in
(`Device::set_eye`); without it the zero-width setup/hold rule is the only DQ check.

## Gates

* KAT-DDR4: every table in docs/ref/ddr4 is checked by a test (timing resolution per speed grade incl. rounding; MR
  encode/decode; command decode from the truth table; burst order; CRC polynomial and bit ordering; CA parity; DBI rule).
* CHK-DDR4: for every timing rule a negative test (violate it by one clock / one ps-step) that the checker reports, and a
  positive test at exactly the limit that it does not.
* E2E-DDR4: a reference controller written in SV by us (init, MRS, ZQCL, write leveling, MPR training, read/write traffic
  with refresh, power-down, self refresh) drives the model under Carcilator with a scoreboard; plus an independent
  third-party controller (LiteDRAM's DDR4 controller and PHY, generated Verilog) against the model, to catch any
  misreading we and our own controller would share.

## Order

1. docs/ref/ddr4 extraction (done by an agent, cited).
2. `ddr4` crate: config + timing resolution + MR + command decode + bank FSM + memory + the timing checker, with KATs and
   Rust pin-level scenario tests (init, RD/WR all burst modes, refresh, PD, SR).
3. `ddr4-carc` foreign module + gen_shell + reference SV controller; E2E under Carcilator.
4. The remaining features (CRC, CA parity, MPR formats, write leveling, VrefDQ, PDA, CAL, gear-down, MPSM, CT, PPR, ODT).
5. LiteDRAM DDR4 against the model; DFI layer (D1) next.
