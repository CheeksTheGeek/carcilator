# DDR5 SDRAM device model at the pins

Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

Source of truth: JEDEC JESD79-5 (2020 Jul, primary: the numbers) and the 35-page JESD79-5C.01 v1.31 preview (July 2024: contents list and
sections 1-2 only, so structure but no AC values), kept outside git at /mnt/ssd/carc-models-specs/ddr5/. Extracted, cited data:
docs/ref/ddr5/. Every rule is revision "2020" because the preview carries no numeric content. No vendor model is used.

This document is written as deltas from docs/design/ddr4.md; DD1-DD9 apply unless restated here.

## Deltas

**D5-1 (DD1/DD2) Two-cycle commands.** The command bus is 14 CA pins; CS_n LOW selects, a command is one or two CK frames (Table 241:
`command.rs` decodes the first frame; ACT/WR/RD/WRP/MRW/MRR take the operand from the second). CA is sampled on the CK edge where CS_n is
LOW (1N) or, in the default 2N mode, with CS_n delayed one clock by the host (Table 353). The device is event driven: `Device::eval(t_ps,
&PinsIn) -> PinsOut`; DQ/DQS sampled at DQS edges, read DQS/DQ driven edge aligned (tDQSCK = 0).

**D5-2 (DD5) Rule registry.** `rules.rs`: every check is a named `Rule` with its JESD79-5 source; every timing.toml parameter name is
classified (`classify_param`: checked by a rule / produced by the device / unmodelled with a reason). The catalogue gate
(`tests/catalogue.rs`) fails on an unclassified name. Limits resolve per speed grade (generated.rs, from tools/ddr5/gen_timing.py) with the
13.2 rounding.

**D5-3 (DD6) Functionality.** Bank groups/banks per width and density (Tables 4-8), BL16 / BC8 OTF / BL32 (x4, optional) with burst order
Tables 242-245, auto precharge, REFab / REFsb / RFM, FGR, self refresh, power down, ZQ via MPC, DLL reset, MPC with single- or multi-cycle CS_n,
MRW/MRR with all stored registers, write leveling, read preamble training, read training pattern (MR26-MR30, LFSR "defined here"), CA and CS
training, VrefCA/VrefCS shadow + apply, PDA enumerate/select, write/read CRC with ALERT_n, DM, Write Pattern, manual ECS timing.
Also modelled (D5-6 to D5-9): on-die ECC (single error correction, defined-here code) with ECS and MR14-MR20, MPSM, RFM (RAA mirror, RAAMMT, tRFM), hPPR / sPPR with
guard keys, ODT latencies (termination state outputs), DFE registers with tDFE, memory image load / dump in ddr5-carc.
Not modelled (gaps, listed in the README): CS gear-down and CTLE (no definition in the licensed text), MBIST PPR (TBD), the DFE equalizer and the eye mask of DD9, tADC.

**D5-4 (DD4) Four-state.** As DDR4: X/Z on CS_n, CA at a CS-low edge, RESET_n, or write DQ/DM is a named violation and stores X.

**D5-5 Simulation speed.** `Options::init_div` divides the long initialization waits (tINIT1/3/4, tPW_RESET) by an integer (defined here);
the E2E controller and the unit benches use 1000, the limits in the tests are the table values divided likewise.

**D5-6 (ODT) Termination state outputs.** The DRAM has no ODT pin and the resistance is analog, so the model reports the termination state of DQ and DQS as two 3-bit codes
(`PinsOut::odt_dq`, `odt_dqs`; the shell's `ODT_DBG[5:0]`, not a JEDEC pin, "defined here") that change exactly at the latency edge of Table 387. Non-target ODT (CS_n pulse in the second cycle)
is decoded only with `Options::nt_odt` (a single rank cannot tell the held CA of the previous cycle from a first cycle).

**D5-7 (ECC) Code and counters.** The 2020 text fixes 128 + 8 bits, SEC, read correction without write-back and the ECS counters, not the H matrix: the code is "defined here" and documented in
`ecc.rs`. The ECS pass length (2^26..2^29 code words) is shrunk by `Options::ecs_total_cw` / the shell parameter `ECS_CW` for simulation; the address counter, thresholds and MR16-MR20 are exact.

**D5-8 (PPR) Time divisor.** hPPR needs 1 s / 2 s of programming time: `Options::ppr_div` (1e6 in the E2E shell) divides it, "defined here"; everything else is at the table values.

**D5-9 (rules in ps).** Limits in ps that are not whole clocks (tPGMa/b, tPGMPST) use `need_ps`; the others are 13.2-rounded clocks compared in ps. `tests/exact.rs` places two command edges exactly
L and L - 1 ps apart on an off-grid clock (`Bench::shift_clock`).

## Gates

* KAT-DDR5 (`tests/kat.rs`): command decode against commands.toml, CRC masks against the ATM-8 polynomial and the single/double-bit
  properties, 13.2 rounding, BL16 read burst order.
* CHK-DDR5 (`tests/chk.rs`): per rule a negative (one nCK inside the limit, exactly that rule, or the documented shadowing set) and a
  positive at the limit; `rule_set_is_complete` fails when a rule has no case.
* CAT-DDR5 (`tests/catalogue.rs`): every timing.toml name classified; generated.rs in sync with timing.toml.
* FUNC-DDR5 (`tests/func.rs`): behaviours that are not timing rules; FEAT-DDR5 (`tests/features.rs`): RFM, MPSM, DFE; ECC-DDR5 (`tests/ecc.rs`): the code (KAT), correction, ECS and its registers;
  PPR-DDR5 (`tests/ppr.rs`); ODT-DDR5 (`tests/odt.rs`); EXACT-DDR5 (`tests/exact.rs`): picosecond-exact boundaries.
* E2E-DDR5 and the mutation test: tools/ddr5 (phase 3 and 4).
