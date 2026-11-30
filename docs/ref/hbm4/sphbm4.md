<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD330-4 for internal use; the specification itself is not reproduced. -->
# SPHBM4 (JESD330-4) differences from HBM4 (JESD270-4A)

Source: JESD330-4 (SPHBM4, 284 pages) and the bump-map addendum JESD330-4-1 (xlsx, 1.1 MB; physical bump positions only, nothing at the logical level;
not transcribed). SPHBM4 is the same DRAM stack as HBM4 with a different buffer die (§1): the DRAM-side channel ("HBI", the internal interface between the
SPHBM4 PHY and the HBM4 core) is a standard HBM4 channel; the OUTSIDE of the package is a serialized quad-channel interface.

| Item | HBM4 (JESD270-4A) | SPHBM4 (JESD330-4) |
|---|---|---|
| Channel unit | 1 channel, 64 DQ, 2 PC | Quad Channel = 4 internal HBM4 channels; 8 Quad Channels per stack (§2) |
| Data pins | 64 DQ per channel at the data rate (4.8-8.0 Gbps) | 16 DQ per channel (4x the rate: 22.4, 26.7, 32.0, 38.4, 46.0 Gbps, Table 89) |
| Command / address | R[9:0] + C[7:0] (+ APAR) per channel at CK, DDR | one 11-bit CA bus per quad channel at 4x CK rate, RS(11,9) FEC over a 72-bit block of four 18-bit row+column sets (§6.1.1, §6.4); ER[2:0] error output (tFECAC) |
| Clocks | CK, WDQS, RDQS per DWORD | WCK_t/c (write, command capture) and RCK_t/c (read) per quad channel; CK, WDQS, RDQS exist only INSIDE (divided / gated from WCK) |
| Latency adders | none | AW_L = 1..2 nCK (command), DW_L / DR_L (data) (Table 7, Fig 2) |
| DBIac, DPAR | supported (MR0 OP[1:0], OP[5:4]) | not needed, not supported (§2) |
| I/O supply / termination | 0.4 V VDDQ, unterminated | 0.75 V, terminated |
| Speed bins | 4.8..8.0 Gbps, tCK 0.833..0.500 ns | external 22.4..46.0 Gbps; internal CK 0.5..2.88 GHz (tCK 2000..348 ps), tWDQS 1000..174 ps (Table 89) |
| tWDQS2DQ_I / tWDQS2DQ_O | 100..650 ps / 0.2..2.5 ns | replaced by tWCK2DQ_I -0.4..0.6 UI, tWCK2DQ_O 1 UI (internal window), tRCK2DQ_O +-0.1 UI |
| Training | WDQS-to-CK alignment (MR8 OP3) | adds write/read group alignment, lane sampling time/offset training; registers SPHBM_TRAINING_CNTRL_0/1, SPHBM_LANE_TIMING/OFFSET (Tables 31-36, §5.2, §6.1.3-§6.1.6) |
| Mode registers | MR0..MR19 (Table 9) | the same MR0..MR19 (Table 9), plus the training/lane control registers |
| Row/column timings, banks, refresh, RFM/DRFM, ECC/ECS, power-down, self refresh | §6 | identical per HBM4 channel ("all operations, modes, commands and AC timing as defined in JESD270-4", §2) |
| Command timing (Table 90 Part 2) | Table 108 | same rows (plus tFECAC); tDQSS +-200 ps |

## What the model does with this
* The HBM4 channel core (crate `hbm4`) is the SPHBM4 HBI channel. `Config::variant = Variant::Sphbm4Hbi` (a) rejects DBIac and data parity (MR0 OP1, OP0, OP5, OP4 must be 0; rule `SPHBM4(DBI/DPAR)`),
  (b) removes DBI and DPAR pins from the shell (`gen_shell.py --sphbm4`), (c) accepts the SPHBM4 internal tCK range of Table 89 (tCK 348..2000 ps; every HBM4 AC row is otherwise unchanged).
* NOT modeled (gap, README): the external quad-channel pins (WCK/RCK, 11-bit CA with RS(11,9) FEC and ER[2:0], 16 DQ, DW_L/DR_L/AW_L alignment) and the SPHBM4 group/lane training registers. A user RTL of the SPHBM4 external interface has no model here;
  a user RTL of the internal HBI channel (the SPHBM4 buffer die) does.
