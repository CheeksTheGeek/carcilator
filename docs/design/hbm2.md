# HBM2 / HBM2E / HBM1 DRAM device model at the pins (PLAN.md section 5.1, owner: DRAM pins first)

Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

Source of truth: JEDEC JESD235D (HBM1, HBM2; primary) and JESD235 (HBM1), owner-supplied, kept outside git. Extracted, cited data: `docs/ref/hbm2/`.
Everything is written from the specification; no vendor model is used. No dependency on the `ddr4` crate or the `hbm3`/`hbm4` crates.

## What it is for

A user's HBM2 memory controller + PHY RTL drives HBM channels at the pins. In simulation it needs DRAM channels that behave exactly as JESD235D says,
reject every protocol and timing violation loudly, and run fast. `hbm2` is the pure-Rust channel model (no simulator dependency); `hbm2-carc` is the
Carcilator foreign module, generated shell and runtime plusargs.

## Decisions

**H1. Crates.** `hbm2` (device model, rule registry, timing checker, IEEE 1500 port; members of the workspace) and `hbm2-carc` (not a workspace member, like
`ddr4-carc`: its Cargo.toml is generated from a template that points at the Carcilator source tree).

**H2. One channel instance; global signals.** `Channel` models ONE channel with its row/column buses, 128 DQ (two pseudo channels in PC mode), DBI/DM/PAR/
DERR/AERR, strobes, redundant lanes, its mode registers, its IEEE 1500 channel slice and its lane-repair registers. A stack is N instances. The global
inputs (RESET_n, WRCK, WRST_n, WSI, SelectWIR, ShiftWR, CaptureWR, UpdateWR) go to every instance; each keeps its own copy of the WIR (identical by
construction, fed by the same WSI) and decodes WIR[11:8] against its channel index, so no cross-instance state exists. Global outputs (TEMP, CATTRIP =
OR over channels, WSO per channel) are produced per instance; the generated stack shell does the OR / wiring. MR15 (one Vref generator) and the DA28
lockout (channels a and e) are per-channel registers with no effect on the digital behaviour.

**H3. Event-driven pin interface.** `Channel::eval(t_ps, &PinsIn) -> PinsOut`, called on every input change (the Carcilator foreign module is
combinational). The channel detects CK_t/CK_c crossings, samples CKE and the row/column buses on both edges, samples write DQ/DM/DBI/PAR at WDQS
crossings and checks setup/hold/pulse widths against per-pin change times. Outputs (read strobes, data, DBI, PAR, AERR/DERR, TEMP, CATTRIP, WSO)
change only at evaluations, i.e. at CK edges: read data and RDQS follow CK at tDQSCK = 0, tDQSQ = 0 nominal; the SV shell may add delays.

**H4. Pins and four-state.** `Bits` is a 128-bit four-state group (value + unknown masks). Unknown on a sampled command bit, in an unmasked write
beat, or on a strobe crossing is reported (`x_pin`, `dq_unknown`, strobe rules); reads of never-written locations, and of accesses that violated a timing
rule, return X. Bidirectional pins (DQ, DBI, DM, PAR) are split in the generated shell (`*_o`, `*_oe`) as in the DDR4 model.

**H5. Modes and variants.** `Variant::{Hbm2, Hbm1}` x `Mode::{Legacy, PseudoChannel}` x organisation (density, stack height, SID bits) x speed `Grade`
(1.0G .. 3.6G). HBM1 (JESD235) differences: legacy only; R[5:0]/C[7:0] pin maps; MR2 RL code 0 = 2 nCK; no ERL/EWL/MR5/MR6; 2-bit MISR control and no
CATTRIP bit; tDQSS +-0.25 tCK; REFSB spaced by tRC and untracked; read auto-precharge at RL + BL/2; no BA4, imPRE, TRR, tRREFD, tCCDR.

**H6. Timing: every limit a named rule with provenance.** `docs/ref/hbm2/rules.toml` is the single registry; `tools/hbm2/gen_ref.py` generates
`timing.toml`, `speed_bins.toml`, `rules.toml` and `crates/hbm2/src/generated.rs`. A rule is `cited` (printed in JESD235D) or `defined-here` (JESD235D Table 68
leaves the cell blank: vendor specific). Defined-here values are listed in `timing.toml`, overridable in `Config::overrides`, and a gate fails
when any value has neither. Rounding is plain round-up in integer ps (not DDR4's §13.5); fractional-tCK minimums round up, maximums round down.
All limits are read through one accessor (`Limits::ck`/`ps`), which is also the mutation hook (feature `mutation`, env `HBM2_MUTATE`).

**H7. Functionality.** Reset/initialisation (§4), MR0-MR8/MR15 with every field (§5), row/column/CKE truth tables, all commands (ACT, PRE, PREA, REF,
REFSB, RD/RDA, WR/WRA, MRS, PDE/PDX, SRE/SRX), PC and legacy mode with per-PC bank state, bank groups, imPRE, auto-precharge, refresh with postponement and
per-bank sequence, TRR mode, power-down and self refresh, DBIac with the preconditioning rules, DM, ECC bits, command/address parity (AERR), DQ parity
(DERR, PL), TEMP/CATTRIP, lane repair at the pins (AWORD row/column, DWORD modes 1 and 2), IEEE 1500 WSP with the instruction set of Table 84, DWORD
and AWORD loopback (MR7, AWORD_MISR_CONFIG, MISR / LFSR engines, MISR_MASK, sticky compare). "Training" in HBM2 means those loopback modes: there is no write-leveling or MPR. Behavioural vs stub IEEE 1500 instructions are listed in
`docs/ref/hbm2/features.md`: MBIST, SOFT_REPAIR, HARD_REPAIR, INTEST_* have vendor-specific lengths and are stubs without array effect; EXTEST is
behavioural at a defined-here chain length. Electrical chapters (7-9, 11-13.3) are out of scope for a digital model.

**H8. Memory.** Sparse store per (pseudo channel, flat bank, row) with 32-byte data + 4-byte ECC granules, per-bit unknown masks, backdoor load/dump.

## Gates

* KAT-HBM2: every table of `docs/ref/hbm2` is checked by a test (timing resolution per bin incl. rounding, MR encode/decode, command decode from the truth
  tables for both variants, parity, DBI, lane-repair tables, DEVICE_ID layout, generated tables match the TOML files).
* CHK-HBM2: for every rule a negative test one nCK (or one ps) inside the limit reporting exactly that rule (plus declared shadows) and a positive test exactly
  at the limit reporting nothing; catalogue gate: a rule without both fails; every timing row has an owner and a provenance.
* E2E-HBM2: `rtl/hbm2_ref_ctrl` (init, MRS, traffic with refresh, power-down, self refresh, parity, DBI, PC and legacy mode, imPRE, REFSB, loopback) drives the
  model under Carcilator with a scoreboard in both modes and several speed bins; 0 violations; one-step negative runs per controller rule must name exactly that rule
  (a timeout never counts).
* Mutation: every limit offset by +-1 nCK/ps through the accessor; survivors are classified in `docs/ref/hbm2/mutation-report.md`.

## Order
1. docs/ref/hbm2 (generated + hand-written, cited). 2. `hbm2` crate with KAT/CHK/feature tests. 3. `hbm2-carc`, `tools/hbm2`, `rtl/hbm2_ref_ctrl`, E2E.
4. Mutation run and report.

## E2E-HBM2 controller (phase 3, as built)

`rtl/hbm2_ref_ctrl/hbm2_ref_ctrl.sv` plans the whole run in simulation time zero into per-cycle arrays (row / column words with parity, CKE, RESET_n) and
per-edge arrays (WDQS toggles, write data / DM, read expectations) and a tCK/4 tick engine plays them: row and column bits change one UI before / after the
sampling edge, write data is centred on its WDQS edge, reads are sampled one UI after their edge and checked byte by byte (DBI undone with the DBI pin)
against a scoreboard of the bytes written (DM masks honoured, legacy BL4 covers a column and its neighbour). Every command is placed at the earliest cycle
the controller's own scoreboard allows, from the clock counts of `hbm2_params.svh` (`Channel::cks()`), so the traffic runs exactly at the limits; an ACT is placed by
its second cycle, and the command gates (tMOD, tXP, tXS) apply to its first cycle. Programs: one-bank, two-bank and five-bank (tFAW) accesses with RDA/WRA or
PRE, REF per pseudo channel (+ a full REFSB set), mode register writes, power-down and self refresh (with the extra REF after the exit).
`tc` overrides: all E2E builds set `tRC = 56 ns` (defined here) so that tRC is not equal to tRAS + tRP (the two limits could not be told apart otherwise); the
tFAW negative uses a build with tRRDS / tRRDL lowered, because with the defaults tFAW = 4 x tRRDS (dominated). Temperature is 60 C (nominal refresh interval).

Negative runs (`+NEG=<n>`, ids of `docs/ref/hbm2/rules.toml`, `tools/hbm2/negs.py`): after the random traffic a DIRECTED program starts from a quiet idle state and issues
exactly one command one clock before the limit of the rule, all other spacings far inside theirs; the run must report exactly that rule (tCKE: together with tPD, the
same event, because tPD = tCKE here). `tools/hbm2/run_all.sh` also runs a bogus id (rejected by `negs.py check`, and a run with an unknown id must fail the comparison).
