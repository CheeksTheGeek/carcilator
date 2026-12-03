# LiteDRAM LPDDR5SimPHY against the LPDDR5 die model (PASS; one finding against LiteDRAM, one model bug fixed)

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

## Model bug found and fixed: `ZQ_seq` on a ZQ latch in background mode

The first run reported `ZQ_seq` for LiteDRAM's last initialisation step (MPC ZQ CAL Latch with MR28 OP[5] = 0, the default background mode). JESD209-5C §4.2.1.1.2 allows the latch anytime outside power-down with no DQ
operation pending (it loads the most recent background result) and §3 initialisation step 7 asks for it; only in command-based mode (OP[5] = 1) does a latch need a preceding start. The check fired in both modes:
**our bug**. Fixed in `crates/lpddr5/src/exec.rs`; test `zq_latch_in_background_mode_needs_no_start` (`crates/lpddr5/tests/chk.rs`; it failed with `[ZQ_seq]` before the fix); the existing command-mode negative
(`s_zq_seq`) still reports exactly `ZQ_seq`.

## Finding against LiteDRAM (run A: the SimPHY as generated): `X_data`

Exactly one rule, `X_data` 12 (three per write burst: DQ and the two DMI lanes), and the read-back fails. The pin trace (`+TR_FROM_PS`, the die's `+LPDDR5_TRACE`) for the first masked write: the write command's R1
edge is at 156 921 250 ps, WL = 4 nCK of 10 ns later is 156 961 250 ps, exactly where the PHY raises `dq_oe` (the PHY's data starts at WL: its first beat is valid 156 961 250 .. 156 963 750 ps, centred on the
WCK crossing at 156 962 500). The PHY's WCK crossings are at 156 960 000, 156 962 500, ...: **1250 ps (a quarter of tWCK, 45 degrees of CK) away from the CK-defined UI0 point**, i.e. tWCK2CK is -1250 ps. The die
(`device.rs` header, `burst.rs ui_index`) samples UI0 at the WCK crossing nearest to `t(R1) + WL * tCK`; the two crossings are exactly half a UI (2500 / 2) from it, a tie that the die resolves to the earlier one, where
the PHY has not started to drive (DQ Hi-Z, DMI undriven: X), so PHY beat 0 lands in UI 1 and the last beat in none. With an unleveled WCK-to-CK phase the capture edge of D0 is ambiguous by construction: JESD209-5C
§3 (initialisation step 8) and §4.2.5 require the controller to run WCK2CK leveling after command bus training so that "tWCK2CK is determined and WCK2CK sync operates with the optimized margin"; LiteDRAM's
LPDDR5 initialisation never does (MR18 OP[6] stays 0: `get_lpddr5_phy_init_sequence`; the SimPHY's leveling CSRs are stubs). Reported under `X_data` because that is what the die sees; the cause is the missing leveling
of a WCK phase that is 0.25 tWCK off. (Our model has no rule for "write without WCK2CK leveling": that would be a stricter check than the spec's wording gives a rule ID to.)

Diagnostic that shows it (the bench's `+CMDSHIFT=<ps>`): delaying CK, CS, CA and WCK together on their way to the die by 2500 ps keeps the WCK-to-CK relation, moves the die's UI0 point to 156 963 750 ps, whose nearest
crossing (156 962 500, off by 1250 the other way, the tie now resolves to it) is the centre of the PHY's beat 0; every `X_data` disappears and the writes land. It is a bench knob (board skew between command path and data
path), not a change of LiteDRAM, and it only moves which side of the tie the die sits on; a real controller would level WCK2CK instead.

## Bench trap found on the way

Read data launched 1250 ps behind CK by the die (`tRDQ_PS` 1250) comes on the edges of the PHY's sampling clock: the bitslip scan returns 0 of 4 at every slip, with or without the shift. The bench's
`+RDDLY=<ps>` (transport delay of DQ / DMI / RDQS on the way to the PHY) is a knob: 0 and 625 give a clean scan (`4 0 0 0 4 0 0 0 ...`: slips 0, 4, 8, 12 are equivalent copies of the same alignment), 1250 / 1875 / 2500 /
3125 do not (a launch on a sampling edge or a UI-multiple off it). The gate uses 625 (a quarter of a UI after the edge).

## What the gate runs (three runs of one build)

* **A** the SimPHY as generated: exactly `X_data`, `LD-LPDDR5: FAIL` (no read bitslip returns the words).
* **B** `+CMDSHIFT=2500 +RDDLY=625`: `LD-LPDDR5: PASS (5649 bytes checked, read bitslip 0)`, and `LPDDR5 VIOLATIONS: 0` over init, 204 writes (every fourth masked) and 264 reads.
* **C** B with `+FLIP_WR=8` (DQ bit 4 inverted for one write burst on the pads): `LD-LPDDR5: FAIL word 4 byte 0 read 8a want 9a` ..., with `LPDDR5 VIOLATIONS: 0`: the compare is what catches it.
