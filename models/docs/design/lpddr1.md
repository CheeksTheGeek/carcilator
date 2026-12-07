# LPDDR1 (mobile DDR) SDRAM device model at the pins (second DRAM family after DDR4; owner: DRAM pins first)

Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

Source of truth: JEDEC JESD209B (LPDDR, Feb 2010) and JESD209A-1 (1.2 V I/O addendum, Mar 2009), owner-supplied, kept outside git (/mnt/ssd/carc-models-specs/lpddr1/; never committed).
Extracted, cited data: docs/ref/lpddr1/. Everything is written from the specifications; no vendor model is used, and the crates do not depend on `ddr4`.

## What it is for

A user's memory controller + PHY drives mobile-DDR components at the pins. In simulation it needs devices that behave exactly as JESD209B says, reject every protocol and timing violation loudly and run fast.
This family is the same shape as `ddr4`: a pure Rust device model `lpddr1` and a Carcilator foreign module `lpddr1-carc` behind generated SV shells (x16 and x32, 64 Mb - 2 Gb, LPDDR200 - LPDDR400).

## Decisions

**LP1. Crates.** `lpddr1` (pure Rust, no dependencies: pin-event API `eval(t_ps, &PinsIn) -> PinsOut`, all state and checks) and `lpddr1-carc` (foreign module, plusargs, image load/dump). Proprietary. Written fresh: the DDR4 sources are the pattern, not the code.

**LP2. Pin timing: event driven, like DDR4 (DD2).** CK and CK# are separate pins: the clock state is CK != CK# (both known). Commands are registered at CK rising crossings (CKE, CS#, RAS#, CAS#, WE#, BA, A); write DQ/DM are
registered at both edges of the byte lane's single-ended DQS; read DQS/DQ are produced at the CK crossings (tAC = tDQSCK = 0 nominal at the model, the SV shell adds an in-window `tDQSCK_PS`). The foreign module is combinational (evaluated on every input change, `io.time()` is the time).

**LP3. Bidirectional pins.** The shell splits DQ, DQS: the core reads the resolved net and drives `*_val/*_unk/*_oe` (x32 needs 32 DQ + 4 DQS + TQ: three packed output ports of at most 64 bits).

**LP4. Four state.** X/Z on a sampled command/address/control pin, on DQ/DM of an unmasked write beat, or on the clock while CKE is high is a reported violation; a read of a never-written cell, a cell lost to PASR/TCSR/deep power-down/missed refresh, or an access that violated its timing returns X on DQ.
Nothing is silently 0.

**LP5. Timing checker.** Every Table 14 parameter is a named `Rule` with its JESD209B citation: ns limits are checked in picoseconds on the real edges (no rounding), clock-count limits as n x tCK; the rules that the standard states only in prose (state, sequence, X, optional features, clock stop) are rules too.
Report (default) / Strict (first violation fatal) / Panic. Rules that cannot fire alone (tRC, tWPRES) are listed as shadowed with the rules that necessarily fire with them.

**LP6. Functionality.** Initialization (any MR/EMR order), MRS/EMRS/SRR with every field, bank/row/column state, ACTIVE/READ/WRITE/PRECHARGE with auto precharge, burst terminate, DM, CL 2/3/4, BL 2/4/8/16 sequential/interleaved, tDQSS/preamble/postamble waveforms, auto refresh with the
8 x tREFI interval, self refresh with PASR and TCSR, precharge/active power-down, deep power-down (data and registers lost), clock stop and restart, TQ, the optional-feature flags, the 1.2 V I/O drive-strength codes. The electrical chapters are not simulated.

**LP7. Memory.** Sparse (bank,row) pages of four-state words (x16/x32), uninitialised cells X (or zero/pattern by option), backdoor load/dump.

**LP8. Configuration.** `tools/lpddr1/gen_shell.py <width> <density Mb> <grade> [--bin 3-3-3|3-4-4]` emits the component module with the JEDEC pin names and the foreign core's parameters.

## Gates
* KAT-LPDDR1: every table of docs/ref/lpddr1 is checked by a test (timing.toml and speed_bins.toml against the compiled tables, truth-table decode of every pin combination, MR/EMR codes, burst order against hand-typed Table 4 rows, geometry).
* CHK-LPDDR1: for every rule a negative test (one clock or one picosecond step inside the limit) and a positive test at exactly the limit; a catalogue test fails when a rule has no entry.
* EXACT-LPDDR1 (`crates/lpddr1/tests/exact.rs`): the limits that are not a multiple of tCK (tRCD, tRP, tRAS, tRC, tRRD, tWR, tDAL, tRFC, tXSR, tXP, tSR(min), tINIT, tREFI(max), tRAS(max), tDQSS max, tTQ, tCK(max)) are exercised to the picosecond: legal at exactly L, bad at L - 1 (L + 1 for a maximum), by spreading the clock periods between the two events (`Harness::squeeze`, every period a legal clock).
* E2E-LPDDR1 (`tools/lpddr1/run_all.sh`): the reference controller `rtl/lpddr1_ref_ctrl` (init, MRS/EMRS with every field, traffic over all start columns / burst lengths / burst types / CL, DM, auto precharge, burst terminate, read-to-read truncation, two banks interleaved, refresh at the tREFI cadence (x0.25 at 90 degC), precharge and active power-down, self refresh with PASR/TCSR with and without a stopped clock, deep power-down with re-initialization, clock stop, status register read, TQ) drives the model under Carcilator across widths, densities, speed grades, bins and clocks with a beat-by-beat scoreboard (a cell never written or lost must read X) and 0 violations; one-step negative runs per controller rule (`+NEG=n`, 44 cases at command, power, clock and pin level, one of them on the 1.2 V I/O part) must be reported by exactly that rule (plus the rules that necessarily fire with it); a bogus NEG id is rejected; `LONG=1` also waits the 2 ms of tTQ and checks the TQ pin.
* MUT-LPDDR1: every limit of the checker (names passed to `lps` / `lclk`) is offset by one step (`tools/lpddr1/mutate.sh`); 0 unexplained survivors (`docs/ref/lpddr1/mutation-report.md`).

## Known gaps
* Rules with no E2E negative (each has CHK and, for the picosecond limits, EXACT cases): tRC, tXSR(clocks), CKE(clock), tINIT, INIT(sequence), INIT(incomplete), INIT(CKE), CMD(illegal), X(command/address), X(clock), X(write data), WR(strobe), MR(CL), OPT(feature), tCK, tCH, tCL, tIPW, tWPRES, tDIPW.
* TPD (the optional test power-down pad) is not modelled; the electrical chapters (levels, I-V curves, slew, overshoot, IDD) are recorded only.
* A clock frequency change during a clock stop, power-down or self refresh is not exercised by the E2E controller (the model checks tCK per period).
* The mutation hook offsets the checker limits; the derived windows of the clock-stop busy computation (`busy_until`) and of the auto-precharge start are not mutated.
