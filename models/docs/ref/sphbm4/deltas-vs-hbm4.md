<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD330-4 for internal use; the specification itself is not reproduced. -->

# SPHBM4 (JESD330-4) versus HBM4 (JESD270-4A): what is different

Citations are to JESD330-4 v1.0 (`§x.y Table n (p.N)`, N the printed page); the HBM4 column is JESD270-4A as summarised in docs/ref/hbm4/. JESD330-4 restates
the HBM4 channel behaviour in full (§2: "all operations, modes, commands and AC timing as defined in JESD270-4"), so a delta is only listed where
JESD330-4 prints something different or additional. "HBI" below is the internal HBM4-style channel behind the SPHBM4 buffer (§1, Fig 1).

## Structure decision (why a separate crate)

`crates/hbm4` exposes only the per-channel HBM4 pins (CK, R[9:0], C[7:0], APAR, DQ, WDQS/RDQS, DBI, DPAR): there is no entry below the pins that takes decoded
row/column words with the SPHBM4 limits. Wrapping it would mean re-synthesising four channels of HBM4 pins per UI from the 11-lane FEC bus, and the limits
(Table 90 rows per SPHBM4 speed bin, the AW_L/DW_L/DR_L latency terms, no parity, no DBI) differ from the HBM4 ones. The
SPHBM4 channel core (crates/sphbm4/src/chan.rs) is therefore its own, fed with decoded `(row, column)` words per internal CK edge, and the crate
`hbm4` is untouched (its results cannot change). The `Variant::Sphbm4Hbi` of `hbm4` stays as the model of the HBI channel for a user RTL of the SPHBM4 buffer die.

## Deltas

| Area | HBM4 | SPHBM4 | Source |
|---|---|---|---|
| Unit | one channel, two pseudo channels, 64 DQ | quad channel = 4 HBM channels `{n, n+4, n+16, n+20}`, 8 per stack; 90 signals per quad | §2, §3.1.1 Tables 1-2 (p.4-5), addendum legend |
| Data pins | 64 DQ + DBI/DPAR per channel at 4.8-8.0 Gbps | 18 lanes per channel (16 DQ + ECC/SEV serialised 4:1), 22.4 / 26.7 / 32.0 / 38.4 / 46.0 Gbps per pin | §11.1 Table 91 (p.196), §10 Table 89 (p.190) |
| Command/address | R[9:0] + C[7:0] + APAR per channel at CK (DDR) | one 11-lane CA bus per quad, 8 UI frames; two RS(11,9) codes over GF(16) per 88-bit codeword protect the four 18-bit row+column sets | §6.1.1, §6.4 (p.118) Table 51 |
| FEC bus | none (parity only) | ER[0] reports NE / CE / UE of the previous frame, delayed tFECAC; ER[2:1] data error words (always 0: no data parity) | §6.4 Table 51, §11.1 Table 91, Table 90 tFECAC |
| Clocks | CK, WDQS, RDQS per channel | WCK_t/c (write + command capture) and RCK_t/c (read) per quad, CK = WCK/8, WDQS/RDQS = WCK/4 exist only inside | §6.1.1, Table 89 notes 5, 41 |
| Latencies | RL, WL, PL only | adds AW_L (1..2 nCK, command), DW_L and DR_L (data) from the buffer; external read latency AW_L + RL + DR_L, write AW_L + WL - DW_L | Table 7, Fig 9-11, 39, 47 |
| Parity | CAPAR, WPAR (MR0 OP[6:4]), RPAR, DBIac | not supported: parity is replaced by the FEC code; MR0 OP[6:4] and OP[1:0] must be 0 (text left over from HBM4 in Tables 37-38 notes is recorded as errata E1) | §2, §6.2, §6.4, errata E1 |
| Commands | Tables 37-39 of JESD270-4A | same encodings; the row bus carries RA14 on the ACT falling edge but the table keeps RA[13:0]: the model requires RA14 = 0 (E7). All command timing is counted from the internal CK edge | §6.3.1 Tables 37-39 (p.58-60), E7 |
| Mode registers | MR0..MR19 | the same MR0..MR19; MR8 OP3 (WDQS2CK training) is not supported; adds the training/lane registers SPHBM_TRAINING_CNTRL_0/1, SPHBM_LANE_TIMING / LANE_OFFSET (Tables 31-36) | §5.1 Tables 9-30, §5.2 Tables 31-36, §6.1.7, E2 |
| Timing | Table 108 (tCK 0.5-0.83 ns) | Table 90 per SPHBM4 bin, internal tCK 348..2000 ps; tWDQS2DQ replaced by tWCK2DQ_I (-0.4..0.6 UI) / tWCK2DQ_O (1 UI) / tRCK2DQ_O (+-0.1 UI) | §10 Tables 89-90 (p.190-195) |
| ECC severity | SEV lanes drive the error severity on reads | same code points (Table 59) carried on the SEV bits of the serialised word; no DERR lanes | §6.9, Table 59 (p.143), Table 91 |
| Refresh, RFM, DRFM | §6.3.2.5 | identical per HBM4 channel (the same Tables 41-46) | §6.3.2.5 (p.69-83) |
| Power modes | PDE/SRE with CK stop | CK is internal and cannot be stopped: WCK keeps running in power-down; after a WCK restart in self refresh the exit needs tCKSRX (5 nCK) of stable WCK | §6.1.1, §6.3.4.2 (p.113-114), Table 90 |
| Training | WDQS-to-CK (MR8 OP3), read/write DQ training per channel | CA lane sampling time/offset, write group alignment, write lane time/offset, read group alignment and read lane training, status on ER[2:0] / RCK; sweep ranges WGAT_*, WLT_* | §6.1.3-§6.1.6, §5.2, Fig 14 |
| Initialisation | Table 7 of JESD270-4A | adds tINIT2 (WCK static before RESET_n HIGH), tINIT10 (WCK toggling before CA frames), tINIT11-13 (training sweeps), tINIT7 counted in nCK; WRST_n may rise tINIT3 = 4 ms after RESET_n | §4.1 Table 7 (p.14), E10 |
| IEEE 1500 | §13 | the same port plus the quad-channel select (WIR[13:8] / quad), WSO[31:0] per HBM channel, and the training WDRs (3Dh-3Fh); MODE_REGISTER_DUMP_SET 160 bits | §13.2-§13.7 Tables 96-130, E5, E6 |
| Pins / bump map | HBM4 microbump array | SPHBM4 standard-package array: footprints A and B (161 x 108 / 161 x 122), 576 DQ + 88 CA + 24 ER + 16 WCK + 16 RCK + 32 WSO + 40 DA bumps in both | §11.1-§11.4 Tables 91-95, addendum JESD330-4-1 Rev 1.00 |

Items present in both and not repeated: bank/bank-group organisation, density codes, ECS, DRFM, the loopback modes, CATTRIP. Everything JESD330-4 leaves to the vendor
or prints as `-` is marked `defined` in timing.toml and "defined here" in features.md.
