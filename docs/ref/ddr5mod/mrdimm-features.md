<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# MRDIMM: what JESD82-542 / 543 (MRCD02 / 03) and JESD82-552 / 553 (MDB02 / 03) define digitally

Status of every feature clause, with the clause's own words (short quotes). "done" = implemented and tested here; "partly" = the part that the
text defines in words / tables / equations is done, the rest is named; "not done" = the reason is quoted. Where the MRCD text is the RCD text
(the MRCD is described as a derivative: same host-side rules, control-word write spacing, parity / ALERT_n, SRE handling), the `ddr5mod::rcd`
model and its 18 + 21 rules are the implementation and are not repeated.

Implemented in `crates/ddr5mod/src/mrdimm.rs` (tests `tests/mrdimm.rs`, `tests/mrdimm_digital.rs`; Carcilator runs `mr_*` of `tools/ddr5mod/run_all.sh`):

| Feature | Clause | Text | Status |
|---|---|---|---|
| Operating mode / fCLOCK matrix (rank mode, mux 1N, mux 2N, the 543 high-speed column) | 542 / 543 3.3, Input Timing table | "Supported Operation Combination in Mux Mode and Rank Mode" | done: rules MRDIMM-I1 / I2, period form `check_period` (exact integer arithmetic on the measured DCK period), Carcilator runs `mr_MR-I1a..d`, `mr_MR-I2a/b` |
| Module type | JESD400-5D 8.1.4 Table 21 | key byte 3 bits 3~0 = 0111 | done: MRDIMM-I3, `mr_MR-I3` |
| DCA scrambler LFSR | 542 3.6.3, Figure 16, Tables 16 / 17 | "Figure 16 shows the LFSR topology to be used by the Memory Controller hardware for CA scrambling." | done: `lfsr_next` (x^16 + x^13 + x^10 + x^9 + x^8 + x^4 + 1) reproduces the 33 rows of Table 17; `Scrambler` applies the Table 16 bit mapping (A: bits 15:8, B: bits 7:0), seeds RW2D / RW2E, self-inverse |
| DCA bus CRC | 542 3.7.1 | "The CRC polynomial used by MRDIMM is the ATM-8 HEC X^8+X^2+X^1+1" | partly: `crc8_d64` equals the eight `NewCRC[i]` term sets of the spec's `nextCRC8_D64` (test); the mapping of the eight UIs to D[55:0] is Figure 17 (a figure), and the CRC check inside the CA path (error -> ALERT_n, scrambler reset) is not wired |

Not done, with the reason:

| Feature | Clause | Text | Why not |
|---|---|---|---|
| DCS to QCS mapping, mux and rank mode | 542 3.4.1 / 3.4.2 | "The MRCD supports multiple CS Configuration modes ... using RW09[2] and PG70RW60[3] to decode the CS Mode" | the mapping tables are keyed by control words of the MRCD register file that the model of `ddr5mod::rcd` does not have (RW09 / PG70RW60 are MRCD words); the table content is a pure mapping, but without the pseudo-channel multiplexed command path (next row) nothing consumes it |
| Mux 1N modes A..D, mux 2N, rank 1N command bus | 542 3.5.4 ~ 3.5.9 | "the DCA bus is time multiplexed between the two pseudo-channels on a 2UI (one DCK) granularity" | the path is specified by timing diagrams (Figures of 3.5), the output side interleaves two pseudo-channels per sub-channel and re-times to QCK; no state machine text beyond the figures |
| Parity, ALERT_n | 542 3.8, 3.9 | "The parity signal is received on the same cycle as the command/address bits" | identical to the RCD text: covered by `ddr5mod::rcd` (RCD-O6 ... O9) for the DDR5 DRAM command layout; the MRCD pseudo-channel layout is the multiplexed path above |
| ODT, QCS operation, ZQ | 542 3.10, 3.12, 3.13 | "The MRCD snoops the MPC command to initiate ZQ Calibration" | QCS forwarding is RCD-O5 (`ddr5mod::rcd`); the ZQ MPC snoop is not modelled in `ddr5mod::rcd`; the pseudo-channel multiplexing is the path above |
| Output delay controls, per-pin QCA delay | 542 3.14, 3.15 | "output delay control for output signal groups defined and located in RW12 to RW1E" | analog delay settings in picoseconds of RW12..1E; the model does not carry a delay-line (`ddr5mod::rcd` documents the same gap) |
| VHost mode, transparent mode | 542 3.16, 3.17 | "a sequence of commands to be sent on the DRAM interface without receiving commands via the Host interface" | needs the MRCD's command-generator register block (PG70 words) |
| CTLE, DCS DFE, DCA DFE, RX loopback | 542 3.19 ~ 3.22 | "The MRCD02 supports a 4 Tap DFE on the DCS Host-interface receivers in Mux mode only." | analog receiver equalisation (gain, tap ranges, slicers); no digital behaviour to check |
| Initialisation sequences, dual frequency, QCS_n extend | 542 3.23, 3.25, 3.26 | "QCS Extend Mode is intended to extend QCS_n assertion width by additional QCK cycles." | sequences are step lists of control-word writes and waits (host side: `ddr5mod::rcd::host`); dual-frequency switching needs the re-lock model; QCS extend needs the 2N mux path |
| Self-refresh with / without clock stop | 542 3.24 | "both pseudo-channels and all ranks will receive the SRE command at the same time" | the single-pseudo-channel form is RCD-O19 (`ddr5mod::rcd`); the two-pseudo-channel form needs the multiplexed path |
| DCS / DCA / QCS / QCA training modes, CA pass-through, BCOM pass-through | 542 4.1 ~ 4.3 | "The DCS Training Mode is a method to facilitate the loopback of a sampled sequence of the DCS_n signal" | the RCD's training modes are modelled (RCD-O16 ... O18, pass-through RCD-O15); the MRCD variants differ by the mux-mode loopback equations of figures |
| DFE training, RWUPD, enhanced RWUPD, DESTM, HIT-SR | 542 4.4 ~ 4.7 | "The MRCD02 supports a DCA DFE training mode for both Mux mode and Rank mode" | analog training aids built on the DFE (above); the 8-bit / 6-bit training LFSRs of 4.4.1 are Figures 71 / 72 (figures only) |
| BCOM control bus to the MDB | 542 5.x | "Data Buffer control bus always works in 1N mode regardless of the DRAM command/address interface 1N/2N mode setting" | the BCOM command set is the DB01 text and is implemented and tested by `ddr5mod::db` (MDB02 / 03 add the pseudo-channel and swizzle latency terms of 5.5, whose equations use RW / PG words of the MDB register file) |
| SidebandBus interface of the MRCD | 542 6.x | "I2C Fast-mode Plus (FM+) and I3C Basic supported. In-band interrupt supported in I3C Basic mode." | the bus protocol is the JESD403-1C one implemented at pin level in `ddr5mod::i3c` (engines, monitor, 18 rules); the MRCD register file behind it is the RCD's control-word write entry point (`Rcd::sb_write`) |
| MDB data path: 2:1 rank multiplexing, strobe modes, interamble, programmable read delay, continuous DQS toggle | 552 / 553 3.1 ~ 3.2, 3.9 ~ 3.11, 3.14 | "Data Path Operation in Mux Mode" | defined by analog timing parameters and timing diagrams (tPDM_RD / WR with PS0 / PS1 selects); the digital window equations (DB_WL / DB_RL) are DB-O1 / O2 of `ddr5mod::db` |
| MDB DQ bus CRC | 552 3.8 | "DQ Bus CRC ... Polynomial and Logic Equation" | the polynomial is the DDR5 write CRC that `crates/ddr5` implements; the burst mapping and the ALERT timing (tCRC_Calc_WR, tCRC_ALERT_PW) are figures and analog timings |
| Early swizzle discovery, static MRR mode, DRAM periodic update (tDQS2DQ tracking), loopback, ZQ, ODT, DCA (duty cycle) | 552 / 553 3.4, 3.15, 3.20, 3.12, 3.13, 3.18, 3.19 | "Early Swizzle Discovery" | each is a multi-step sequence over MDB register words and analog calibration (duty-cycle, tDQS2DQ oscillator counts); no free-standing digital rule that a pin monitor could judge without the register file |

Counts: of the 6 digital rule-like clauses that are free-standing text (fCLOCK matrix, module type, LFSR, LFSR bit mapping, CRC polynomial,
CRC equation) all are implemented with spec-number tests; the rest depend on figures, analog parameters or the MRCD / MDB register files.
