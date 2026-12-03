# LiteDRAM LPDDR4SimPHY against the LPDDR4 die model (PASS; the simulation PHY's strobe is not JEDEC-clean, documented with rule IDs)

Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.

Script: `tools/oss/ld_lpddr4.sh` (in the `tools/oss/*.sh` gate; prints `OSS ld-lpddr4: PASS`), generator `tools/oss/gen/litedram_simphy.py`, bench `tools/oss/rtl/tb_ld_lpddr4.sv`, venv script
`tools/oss/litedram_env.sh` (uv, the pins of `tools/litedram/setup.sh`: litedram `17c5b519`, litex `cb7527b6`, migen `e19524c9`). Nothing generated is committed; LiteDRAM is unmodified.

## Design and bench

LiteDRAM's own generator has no branch for its LPDDR4 / LPDDR5 simulation PHYs (they are LiteDRAM's Verilator co-simulation PHYs, `litedram/phy/lpddr4/simsoc.py`); `litedram_simphy.py` builds that SoC
without CPU, UART and Migen DRAM simulator and adds what the standalone generator gives its cores (Wishbone CSR slave, native user port, `init_done`, pads as `_o` / `_i` / `_oe` ports):
`litedram_core.v`, `MT53E256M16D1`, 1:8, sys 78.125 MHz, CK 625 MHz (tCK 1600 ps), CL 14 / WL 8 (`basephy.get_cl_cw`). The bench makes the five clocks of the simulation PHY from one 400 ps tick
(sys, sys8x = CK, sys8x_ddr, and the two 90 degree clocks with the phases LiteDRAM's `simsoc.get_clocks` gives them), drives the generated `init_sequence()` over the CSR bus
(reset, CKE, MRW MR1 / 2 / 3 / 11 / 12 / 13 / 14, ZQ start and latch), hardware control, the read bitslip scan, then 200 full and masked writes at addresses that spread over rows and banks and read back with
compare. The die's RESET_n and CKE are held low by a board pull-down until the driver asserts reset (the generated core drives both high out of its own reset: DFII control resets to hardware control,
JEDEC power-up forbids that; `+NOPWRGATE` shows `tINIT1` / `tINIT3`). The die model accepts the whole initialisation (MRW writes, ZQ calibration): no violation.

## Root cause of the first-write violations: the simulation PHY, not the bench

The earlier lane's failure: `tDQSS`, `tWPRE`, `X(write data)`, `WR(strobe)` on the first write burst, no word written, no read bitslip returns data. Separation, from the die-side pins with `+TR_FROM_PS=<t>` (one
line per 400 ps tick of CK, CS, CA, `dqs_oe`, `dq_oe`, DQS, DQ0; the table is from the first write, WRITE-1 at CK edge 167 175 600 ps, CAS-2 at 167 178 800 ps, so the write reference of the die is
CAS-2 + 2 tCK = 167 182 000 ps and the first strobe edge is due 8 tCK later, window 167 194 400 .. 167 195 200 ps):

| pin event (ps) | what |
|---|---|
| 167 181 200 | `dqs_oe` rises (the PHY enables the DQS pad a whole sys cycle, 8 tCK, before the data cycle) |
| 167 181 600, 183 200, 184 800, 186 400 | **four DQS rising edges** (the first 7 slots of the preamble pattern `0101000001010101`, LSB first; DQS was low only 400 ps before the first) |
| 167 187 200 .. 191 200 | DQS low, 4 ns (the only part that looks like a preamble) |
| 167 191 200, 192 800 | two more rising edges (slots 12 .. 15 of the same pattern) |
| 167 194 000 | `dq_oe` rises (the data cycle: 16 slots, 800 ps each) |
| 167 194 400 .. 205 600 | the eight rising edges of the burst: the first is exactly at the lower edge of the tDQSS window, DQ is centred on them |
| 167 206 800 | `dq_oe` falls; the die's burst ends |
| 167 208 800 .. 218 400 | **seven more DQS rising edges** (the postamble cycle pattern `0101010101010100`) with `dqs_oe` high until 167 219 600 |

The die sees the first rising edge 12.8 ns (8 tCK) before the window (`tDQSS`), the strobe low only 400 ps before it (`tWPRE`, 2880 ps minimum), data that does not match the burst it believes started
(`X(write data)`), and the seven edges after the burst (`WR(strobe)`: DQS edge with no write burst pending). Counts for the four bursts of the bitslip scan: `WR(strobe)` 208, `X(write data)` 4, `tDQSS` 8,
`tWPRE` 8, nothing else. What this is not: the command phase (CAS-2 position, WL 8, the data cycle's strobe / data alignment and the DMI mask are all inside the JEDEC windows: with the strobe gated, 0 violations
in 204 writes and 264 reads), and not the bench clocks: the extra edges are produced by the PHY's registers alone (`basephy.py`: `dqs_oe = preamble | dq_oe | postamble` is asserted for the whole sys cycle
before and after the data cycle, `DQSPattern` is a free-running 16-slot pattern that is not gated by it; `simphy.py`: `pads.dqs_oe = delayed(out.dqs_oe, Serializer.LATENCY)`, the same latency as the strobe
serialiser, so the pad is enabled with the pattern already toggling). `+WRPHASE=3` / `5` (earlier lane) move the whole picture by one tCK per phase step and do not remove the edges.

LiteDRAM's own simulator (`litedram/phy/lpddr4/sim.py`, `DQSWrite`) only compares DQS against the burst counter during the 16 slots of a burst, so the extra edges are invisible to it: `LPDDR4SimPHY` is a
functional PHY for that simulator, not a timing-accurate one.

Is there a more accurate LiteDRAM LPDDR4 path? Checked in the source: every LPDDR4 PHY inherits `LPDDR4PHY` (`basephy.py`), which holds the `DQSPattern` (the 7 + 5 + 4 slot preamble pattern and the postamble
pattern) and the `dqs_oe = preamble | dq_oe | postamble` logic; `DoubleRateLPDDR4SimPHY` and `S7LPDDR4PHY` / `A7` / `K7` / `V7` only change serialisation and delays (the 7-series PHY's `oe_delay_dqs` is
`TappedDelayLine(oe, 2)` in sys2x, a pure delay of the enable, and the OSERDESE2 tri-state timing). So no LiteDRAM LPDDR4 PHY avoids the extra strobe pattern in logic; whether the pad of the 7-series PHY
shows the early edges depends on how the enable's delay and the OSERDESE2 T path line up with the strobe data, which can only be shown by simulating those primitives. That is possible (the `tools/litedram`
DDR4 flow stages the Vivado unisims, with stand-ins for the encrypted SecureIP) and was not done here: 7-series OSERDESE2 / ISERDESE2 / IDELAYE2 / IOBUF(DS) would have to be staged or stand-in modelled, and
LiteDRAM's S7 LPDDR4 PHY needs a board of 7-series pads (OBUFDS clock, IOBUFDS strobes) that the generator of this lane does not produce. The simulation PHY result stands as a finding on LiteDRAM's
simulation PHY, with the rule IDs above.

Reading of the rules (JESD209-4E §4.9: "a 2*tCK pre-amble is required at all operating frequencies" before the first latching edge; Figures 25 / 26 draw DQS low in it): under the strict reading every strobe rising edge before the tDQSS window is a burst start (`tDQSS`, plus `tWPRE` for the
400 ps of low before the first one, plus `X(write data)` and `WR(strobe)` for what follows). Under a lenient reading (the die ignores strobe edges before the window) the two edges at slots 12 and 14 of the
preamble pattern (167 191 200, 192 800 ps) lie inside the 2 tCK preamble (`tWPRE`), the four edges before them (167 181 600 .. 186 400) precede it, and the seven edges after the burst are
outside any burst (`WR(strobe)`). No reading makes the output clean: the strobe is toggling in the 2 tCK before the first burst edge.

## What the gate runs (three runs of one build)

* **A, `LPDDR4SimPHY` as generated.** The first write must violate exactly the four documented rules and nothing else (`WR(strobe)=208 X(write data)=4 tDQSS=8 tWPRE=8`; each rule ID is the die model's own
  and appears on the bench's log, a fault run counts only for its own rule).
* **B, `+DQSGATE`.** The bench's board-level DQS enable (what a real PHY's DQS tri-state does, LiteDRAM and its pattern unchanged): the pad is Hi-Z until 3600 ps (2.25 tCK) before the first data strobe edge,
  driven low for those 3600 ps (a 2 tCK preamble plus 0.25 tCK), carries the PHY's strobe only while `dq_oe` is high and is released 1200 ps after the data cycle. Result: read bitslip scan `0 4 0 0 ...` (only bitslip 1 returns the four words, 4 of 4,
  deterministic), 200 masked / full random writes (every fourth word with a partial byte mask) at addresses `16 + i * 1031` words, all compared: `LD-LPDDR4: PASS (5649 bytes checked, read bitslip 1)`,
  `LPDDR4 VIOLATIONS: 0` over the whole run (initialisation, writes, reads, refreshes).
* **C, B with `+FLIP_WR=8`** (DQ bit 4 inverted for one write burst on the pads): the data compare reports `LD-LPDDR4: FAIL word 4 byte 0 read 8a want 9a` ... and the model reports 0 violations, so the compare
  is what catches it (the script requires it).

## Bench defect found on the way (fixed, with a control)

The die's read-data delay `tDQSCK_PS` was 0: DQ / DQS then change exactly on the CK edges, which are also the rising edges of the PHY's `sys8x_ddr` clock that samples DQ (`Deserializer` on the DDR clock), so
every read bit was captured on its own transition. The scan returned 0 of 4 at every bitslip even with the strobe gated (control build `-GTDQSCK_PS=0`: `read bitslip scan 0 0 0 ... -> -1`, 0 model violations).
With `TDQSCK_PS = 2000` (JESD209-4 tDQSCK 1.5 .. 3.5 ns; the launch is 400 ps off the 800 ps sampling grid) the scan is clean at bitslip 1. This is a property of the bench's board model, not of the die or of LiteDRAM.

## Not done

LPDDR5 (`litedram/phy/lpddr5/simphy.py`) is item 4 of this lane, see `oss-ld-lpddr5.md`.
