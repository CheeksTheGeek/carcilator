# HBM4 stack-channel device model at the pins (owner: DRAM pins first; built the way docs/design/ddr4.md DD1-DD9 built DDR4)

Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

Source of truth: JEDEC JESD270-4A (HBM4, November 2025; owner-supplied, outside git at /mnt/ssd/carc-models-specs/hbm4/; never committed) and
JESD330-4 (SPHBM4) for the variant. Extracted, cited data: docs/ref/hbm4/. Everything is written from the specifications; no vendor model is used.

## What it is for
A user's HBM4 memory controller + PHY RTL drives an HBM4 stack channel at the pins. In simulation it needs a device that behaves exactly as JESD270-4A says,
rejects every protocol and timing violation loudly, and runs fast. The model is one HBM4 **channel** (64 DQ, two pseudo channels, one row and one column
command bus) as a drop-in SystemVerilog module with the JEDEC pin names, behind which a Rust device model runs under Carcilator. A stack is N instances.

## Decisions
**HD1. Crates.** `hbm4` (pure Rust: pin-event API `Device::eval(t_fs, &PinsIn) -> PinsOut`, all state and checks) and `hbm4-carc` (the Carcilator foreign module,
plusargs). Independent of `hbm3` (another agent builds that) and of `ddr4`. Proprietary.

**HD2. Event-driven, combinational foreign module.** Time is in femtoseconds (UI = tCK/4 is not a whole picosecond at most rates; designs use `timescale 1fs/1fs`, TIME_UNIT_FS = 1).
Row and column commands are sampled at CK crossings (both edges: the model works in half-cycles, `hc`); the write path samples DQ at WDQS edge + tWDQS2DQ_I
(the unmatched WDQS-DQ path, §6.3.3.3) from a per-pin transition history (so tDIVW and tDIPW are real checks, rule `tDIVW`); read data are produced as a function of
time at every evaluation, and evaluations happen at CK edges and at WDQS edges (the strobe is the read timing source, §6.3.3.2): a controller that does not toggle
WDQS around a read gets stale read data AND the rule `tWPRE2`/`tWPST2`. The optional SV `#` delays of the shell model tWDQS2DQ_O skew.

**HD3. Pins.** One shell per channel (`gen_shell.py`): CK_t/CK_c, R[9:0], C[7:0], APAR, ARFU, RESET_n, DQ[63:0], DBI[7:0], ECC[3:0], SEV[3:0], DPAR[1:0], WDQS0/1_t/c,
RDQS0/1_t/c, AERR, DERR[1:0], CATTRIP. Bidirectional pins are split as in DDR4 (DD3): the core reads the resolved net and drives `*_o` + `*_oe`.
SPHBM4 variant (`--sphbm4`): the HBI channel without DBI and DPAR pins.

**HD4. Four-state.** X/Z on a sampled command/address pin (except V-don't-care bits), on write DQ at a sample point, on a WDQS crossing is a reported error;
unwritten memory reads X; a corrupted write stores X. Nothing is silently 0.

**HD5. Vendor-specific timings.** JESD270-4A Table 108 prints "-" for tRC, tRCDRD, tRCDWR, tRRDL/S, tFAW, tRTP, tRP, tWR, tWTRL/S, tCCDR, tMOD, tMRD, ... (vendor datasheet);
there is no JEDEC speed-bin table. They are `Options::vendor` values of the profile `ref` (docs/ref/hbm4/timing.toml `[[profile]]`), every one **defined here**, user overridable,
and flagged `vendor` in the rule citation. All other limits are the printed numbers per data rate (4.8-8.0 Gbps) and density with the printed formulas and the half-clock rounding of §6.3.2.4.

**HD6. Test port.** IEEE1500 is a global serial port with 2000 lines of instructions. The model exposes the instructions that matter to a user as backdoor APIs
(DEVICE_ID configuration: RFM/ARFM/DRFM/ECS/optional features; TEMPERATURE; ECS error log read-out; memory load/dump; fault injection; CATTRIP read). The IEEE 1500 serial protocol itself (14-bit WIR with channel select, WDR capture / shift / update on the WRCK edges, WSO) is modelled for BYPASS, HBM_RESET, DEVICE_ID, TEMPERATURE,
MODE_REGISTER_DUMP_SET and SOFT_ / HARD_LANE_REPAIR (crates/hbm4 `port1500`, docs/ref/hbm4/ieee1500.md), together with the lane repair remapping of the row and column bus and of the data bytes
(Tables 49 / 50 / 55: remap `remap`, redundant pins RA and RD[3:0]); the limits tCKTP, tCKTPH / L, tWRSTL, tWINIT1 and tSLREP are named rules. Loopback (the MISR / LFSR engines) is not modelled. The other instructions (EXTEST_RX / EXTEST_TX boundary scan, CHANNEL_ID / _DISABLE / _TEMPERATURE, WOSC, ECS_ERROR_LOG, HS_REP_CAP, SOFT_ / HARD_REPAIR, SELF_REP, MBIST) are modelled too (docs/ref/hbm4/ieee1500.md).

**HD7. ECC.** §6.9: symbol size, H-matrix and ERRTH are implementation specific. Defined here: 304-bit codeword (272 data+metadata, 32 check) as 16 symbols of 16 bits over the 272 user
bits + 2 check symbols; the model does not compute a code: an injected fault is a bit-error mask over the stored 272-bit word; severity = NE (none), CEs (one bit), CEm (>1 bit confined to one symbol),
UE (bits in more than one symbol); corrected data is returned for NE/CEs/CEm, uncorrected for UE; ERRTH = 0 default. This satisfies Tables 65-71 (the externally visible behaviour).

**HD8. Rules.** Every check is a named `Rule` with a citation; every `timing.toml` parameter is classified (core rule, feature rule, device-produced). Violations are reported
(default) or fatal (`+HBM4_STRICT`); the access's data become X where the spec gives no defined result. Counts per rule at the end.

**HD9. Configuration.** `gen_shell.py <density Gb per channel> <rate Mbps> [--sphbm4]` plus plusargs. Parameters: density/height (3/6/9/12 Gb on 24 Gb die, 4/8/12/16 on 32 Gb die), data rate bin, tCK in fs,
profile, optional features, fast-init waits.

## Gates
* KAT-HBM4: every table in docs/ref/hbm4 is checked by a test (timing resolution per data rate and rounding; MR encode/decode; command decode from the truth tables; DBI rule; parity; addressing).
* CHK-HBM4 (`tests/chk.rs`, `tests/chk/`): for every one of the 102 core rules (106 in the catalogue, 4 of them errors the device is supposed to detect) a negative test (violate it by one
  half-clock / one ps) that the checker reports with exactly that rule (plus the listed shadows), and a positive test at exactly the limit that it does not; the rules whose limit lies below the
  smallest spacing the command bus allows have the at-limit case only (`unreachable`). Catalogue gate: every `Rule` has both. The same cases run at the other eight data rates
  (`rule_cases_at_other_rates`). `tests/exact.rs`: picosecond-exact boundary scenarios (a sampling edge placed exactly on the limit and 1 ps inside it) for every limit given in time.
* E2E-HBM4: an SV reference controller (rtl/hbm4_ref_ctrl: reset/init, MRS, per-bank refresh and REFab, RFM, parity, DBI, metadata, power-down, self refresh) drives the model under Carcilator with
  a scoreboard at all nine data rates (24 Gb die 8-high), at 32 Gb 16-high (64 banks per pseudo channel), 24 Gb 4-high (16 banks), with CA / data parity + DBIac + metadata and as the SPHBM4 channel:
  `HBM4: PASS`, `HBM4 VIOLATIONS: 0`; 26 one-step negative runs (`+NEG=<id>`, one clock short on exactly one controller rule), each caught by exactly its own rule with the shift applied, and a bogus id rejected.
* MUT-HBM4: mutation of every limit of the checker (tools/hbm4/mutate.sh) to 0 unexplained survivors (docs/ref/hbm4/mutation-report.md).
