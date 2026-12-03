# LiteDRAM LPDDR5SimPHY against the LPDDR5 die model (PASS; two findings against LiteDRAM with rule IDs)

Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

Script: `tools/oss/ld_lpddr5.sh` (prints `OSS ld-lpddr5: PASS`), generator `tools/oss/gen/litedram_simphy.py --phy lpddr5`, init translator `tools/oss/gen/init_seq_sv.py`, bench
`tools/oss/rtl/tb_ld_lpddr5.sv`, venv `tools/oss/litedram_env.sh` (litedram `17c5b519`, litex `cb7527b6`, migen `e19524c9`). Nothing generated is committed; LiteDRAM is unmodified.

## Design and bench

`LPDDR5SimPHY` is LiteDRAM's Verilator co-simulation PHY (`litedram/phy/lpddr5/simphy.py`); the generator builds the SoC of `lpddr5/simsoc.py` without CPU / UART / Migen DRAM simulator and adds the
Wishbone CSR slave, the native user port and the pad ports, as for LPDDR4 (`oss-ld-lpddr4.md`): `LPDDR5ExampleModule` (8 Gb x16, 16 banks), 1:1 DFI, WCK:CK 2:1, sys = CK = 100 MHz, WCK 200 MHz, data
rate 400 Mbps (MR2 range 0: WL 4, RL 6; our die: `lpddr5_die` 8 Gb x16, grade 6400, CK 10 ns inside its 67..133 MHz tier). The clock set is `simsoc.get_clocks()` unchanged (`sys`, `sys2x`, `sys4x` and their
180 degree versions), made from one 1250 ps tick. The BIOS' `init_sequence()` is replayed over the CSR bus from an include **generated from the core's own `sdram_phy.h`** (`init_seq_sv.py` understands exactly the
statements the sequence uses and fails on anything else): reset, MRW MR1 / 2 / 3 / 10 / 11 / 12 / 13 / 14 / 15 / 17 / 18 / 20 / 22 / 28, ZQ latch; then hardware control, the read bitslip scan and 200 full / masked
writes at addresses spread over rows and banks with read-back compare. The die's RESET_n is held low by a board pull-down until the driver asserts reset (the generated core drives it high out of its own reset), the power-up
waits are shortened with the die's `INIT_DIV` (40). The WCK2CK sync (CAS WS_WR) is issued by the PHY itself and the die accepts it (no WCK rule fires).

## Findings against LiteDRAM (run A: the SimPHY as generated)

Exactly two rules, `ZQ_seq` 1 and `X_data` 12, and the read-back fails:

* **`ZQ_seq`** (JESD209-5C §4.2.1.1.3-4: command-based ZQ calibration needs a ZQ CAL Start before the Latch; in background mode the start is ignored): the generated sequence ends with `ZQ Calibration latch`
  (MPC) without a start, with MR28 left in its default background mode. A defect of LiteDRAM's LPDDR5 init (`litedram/init.py`, `get_lpddr5_phy_init_sequence`). Remains in run B as the documented finding.
* **`X_data`** (§7.4.7, `DQ is X / Z during a write burst`, `DMI is X during a masked write`), one report per lane per write burst, at the end of the burst. The trace (`+TR_FROM_PS`, and the die's `+LPDDR5_TRACE`)
  shows CAS WS_WR and the write command, WCK toggling from the sync, and `dq_oe` / data valid 1 UI after the first WCK data edge the die samples: the die takes UI0 at `t(R1) + WL * tCK` (`crates/lpddr5/src/device.rs`
  header, JESD209-5C write timing), the PHY's first data beat is valid around the *second* WCK edge. So the die samples UI0 from a Hi-Z / undriven pad (X), reads PHY beat 0 as UI 1 and never sees the last beat: the
  data written is shifted by one UI = 2500 ps = tCK / 4 against WL. The same picture for all four writes of the scan. Not the bench's clocks: the offset between the DQ and WCK phases (sys4x vs sys4x_180) is
  the PHY's own and is right (DQ centred on the WCK edges); it is the burst start relative to the command that is one UI late. LiteDRAM's own simulator (`lpddr5/sim.py`) is not a JEDEC checker, so it does not see it.

Diagnostic that decides it (the bench's `+CMDSHIFT=<ps>`): delaying CK, CS, CA and WCK together on their way to the die by 2500 ps (the WCK-to-CK relation is kept, PHY and data untouched) removes every `X_data`
and the writes land. That is the board-level equivalent of the data being one UI early, and it is what the gate's run B uses; it is a bench knob, not a change of LiteDRAM.

## Bench trap found on the way

Read data launched 1250 ps behind CK by the die (`tRDQ_PS` 1250) comes on the edges of the PHY's sampling clock: the bitslip scan returns 0 of 4 at every slip, with or without the shift. The bench's
`+RDDLY=<ps>` (transport delay of DQ / DMI / RDQS on the way to the PHY) is a knob: 0 and 625 give a clean scan (`4 0 0 0 4 0 0 0 ...`: slips 0, 4, 8, 12 are equivalent copies of the same alignment), 1250 / 1875 / 2500 /
3125 do not (a launch on a sampling edge or a UI-multiple off it). The gate uses 625 (a quarter of a UI after the edge).

## What the gate runs (three runs of one build)

* **A** the SimPHY as generated: exactly `X_data` + `ZQ_seq`, `LD-LPDDR5: FAIL` (no read bitslip returns the words).
* **B** `+CMDSHIFT=2500 +RDDLY=625`: `LD-LPDDR5: PASS (5649 bytes checked, read bitslip 0)`, and the model reports exactly `ZQ_seq: 1` and nothing else, over init, 204 writes (every fourth masked), 264 reads.
* **C** B with `+FLIP_WR=8` (DQ bit 4 inverted for one write burst on the pads): `LD-LPDDR5: FAIL word 4 byte 0 read 8a want 9a` ..., still only `ZQ_seq: 1`: the compare is what catches it.
