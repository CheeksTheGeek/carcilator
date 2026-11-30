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
Not modelled (gaps, listed in the README): on-die ECC correction, PPR, MPSM, ODT latencies (state only), DFE/CTLE, RFM counters, CS gear-down,
the eye mask of DD9.

**D5-4 (DD4) Four-state.** As DDR4: X/Z on CS_n, CA at a CS-low edge, RESET_n, or write DQ/DM is a named violation and stores X.

**D5-5 Simulation speed.** `Options::init_div` divides the long initialization waits (tINIT1/3/4, tPW_RESET) by an integer (defined here);
the E2E controller and the unit benches use 1000, the limits in the tests are the table values divided likewise.

## Gates

* KAT-DDR5 (`tests/kat.rs`): command decode against commands.toml, CRC masks against the ATM-8 polynomial and the single/double-bit
  properties, 13.2 rounding, BL16 read burst order.
* CHK-DDR5 (`tests/chk.rs`): per rule a negative (one nCK inside the limit, exactly that rule, or the documented shadowing set) and a
  positive at the limit; `rule_set_is_complete` fails when a rule has no case.
* CAT-DDR5 (`tests/catalogue.rs`): every timing.toml name classified; generated.rs in sync with timing.toml.
* FUNC-DDR5 (`tests/func.rs`): behaviours that are not timing rules.
* E2E-DDR5 and the mutation test: tools/ddr5 (phase 3 and 4).
