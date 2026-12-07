// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The RCD rule table. `I*` rules judge the HOST side of the RCD (stimulus that the spec forbids, found by the model); `O*` rules judge the
//! RCD's OUTPUTS against the spec (found by the independent monitor `RcdMon`). Sources are clauses of JESD82-511 unless another document
//! number is given; "defined here" marks behaviour the spec leaves open.

use crate::rules;

rules! { RcdRule;
    I1 => ("RCD-I1", "two control-word accesses, or a control word and a DRAM command, closer than tMRD", "JESD82-511 Table 190 (tMRD, tMRD2N)"),
    I2 => ("RCD-I2", "access closer than tMRD_L after a write to RW0A..RW0D, RW10, RW25..RW27, RW31[7:2], RW40..RW4B, RW5E, RW5F, DFE tap words", "JESD82-511 Table 190 (tMRD_L, tMRD2N_L)"),
    I3 => ("RCD-I3", "access closer than tMRD_L2 after a write to RW00..RW03, RW05..RW07, RW09, RW0E, RW0F, RW11[2:0], RW32[7:6,2:1]", "JESD82-511 Table 190 (tMRD_L2, tMRD2N_L2)"),
    I4 => ("RCD-I4", "access closer than tMRC after a register command word (RW04)", "JESD82-511 Table 190 (tMRC, tMRC2N)"),
    I5 => ("RCD-I5", "a reserved control-word bit written 1", "JESD82-511 8 intro note 1 (reserved bits shall be written to zero), Tables 98~115"),
    I6 => ("RCD-I6", "write to a read-only control word (error log RW20..RW24, error status RW28)", "JESD82-511 Tables 128, 133"),
    I7 => ("RCD-I7", "a global control word written through channel B (global words need channel A access)", "JESD82-511 Table 92"),
    I8 => ("RCD-I8", "DCS_n asserted while the clock-timing settling after RW00[1:0], RW05 or RW06 is not over (tSTAB02)", "JESD82-511 8 intro, 3.4.3; Table 190 note 7; tSTAB02 25 us"),
    I9 => ("RCD-I9", "DCK frequency above the last speed band of this RCD generation", "JESD82-511..516 Table 190 (fCLOCK)"),
    I10 => ("RCD-I10", "an unknown (X / Z) DCS_n, DCA or DPAR value at a sampling edge on which the RCD must register a command", "defined here: four-state pin model, 3.4"),
    I11 => ("RCD-I11", "DCS_n asserted within tCSALT of an ALERT_n pulse edge while RW01[6] = 1 (pulsed mode)", "JESD82-511 8.6.2 Figure 61, Table 190 (tCSALT)"),
    I12 => ("RCD-I12", "PDX (CS low after PDE) earlier than tPDEX after the PDE command of that rank", "JESD82-511 Table 190 (tPDEX)"),
    I13 => ("RCD-I13", "DCS_n low pulse after SRE that is neither one clock nor at least tCSSR", "JESD82-511 4.2; Table 190 (tCSSR)"),
    I14 => ("RCD-I14", "DCK stopped earlier than tCKoff after DCS_n went low following SRE", "JESD82-511 Table 190 (tCKoff)"),
    I15 => ("RCD-I15", "CA pass-through enabled while DRAM commands are blocked (RW01[1] = 0) or parity checking is enabled", "JESD82-511 5.2.2, 5.2.3"),
    I16 => ("RCD-I16", "DCS0_n / DCS1_n of one sub-channel rise more than tDCSLHSK2 (500 ps) apart after reset or clock-stop exit", "JESD82-511 Table 190 (tDCSLHSK2)"),
    I17 => ("RCD-I17", "the DCS_n of the two sub-channels rise more than tDCSLHSK1 (200 ns) apart after reset or clock-stop exit", "JESD82-511 Table 190 (tDCSLHSK1)"),
    I18 => ("RCD-I18", "a control word read pointer RW5E / page RW5F used for MR63 transfer in CA pass-through mode", "JESD82-511 5.2.3 (MRW to MR63 is not supported in pass-through)"),
    O1 => ("RCD-O1", "DDR host mode: QCA[6:0] = DCA of the first UI, QCA[13:7] = DCA of the second UI", "JESD82-511 3.4.1 Table 8"),
    O2 => ("RCD-O2", "SDR host mode: the 14-bit frame (two consecutive DCA samples) is held two cycles on QCA (2N)", "JESD82-511 3.4.2, Table 7"),
    O3 => ("RCD-O3", "with no command both QCA copies and QCS are driven HIGH", "JESD82-511 3.3.3, 3.3.5, 8.6.1 note 8"),
    O4 => ("RCD-O4", "the B copy of QCA is the inversion of the A copy while output inversion is enabled (RW00[5] = 0)", "JESD82-511 3.3.5, Table 98"),
    O5 => ("RCD-O5", "QCS follows DCS (not blocked) when forwarding is enabled; no QCS while RW01[1] = 0", "JESD82-511 3.3.4, Table 99"),
    O6 => ("RCD-O6", "parity error on a one-cycle command or the first cycle of a two-cycle command: QCA forwarded, no QCS asserted", "JESD82-511 3.3.4, 3.5.1"),
    O7 => ("RCD-O7", "parity error on the second cycle of a two-cycle command: the QCS of the first cycle is asserted again", "JESD82-511 3.3.4, 3.5"),
    O8 => ("RCD-O8", "ALERT_n asserted three input clocks after the erroneous command's DCA registration (DDR: first-UI rising edge; SDR: second-half rising edge)", "JESD82-511 3.5"),
    O9 => ("RCD-O9", "pulsed ALERT_n width within Tables 100~103 (0.03 x data rate ... 2x, nCK); static ALERT_n stays low until Clear CA Parity Error", "JESD82-511 8.6.2 Table 100, RW04 CMD 9 / CMD 10"),
    O10 => ("RCD-O10", "command latency adder RW11[2:0] delays QCA / QCS by that many nCK", "JESD82-511 3.3.7, Table 115"),
    O11 => ("RCD-O11", "tPDM: every QCA / QCS output change appears between tPDM min and tPDM max after the launching DCK edge", "JESD82-511..516 Table 191 (tPDM, tPDM2N)"),
    O12 => ("RCD-O12", "a control word write is forwarded to the DRAM bus as an MRW with CW = 1 unless blocked", "JESD82-511 8 intro"),
    O13 => ("RCD-O13", "MRW to DRAM MR63 returns the control word selected by RW5E on CA[7:0] of the second frame", "JESD82-511 8.1, Table 90"),
    O14 => ("RCD-O14", "after reset QRST_n stays LOW (QCS LOW) until RW04 CMD 6 / 8 (QRST_n) and CMD 14 / 15 (QCS) release them", "JESD82-511 3.8, Table 103"),
    O15 => ("RCD-O15", "CA pass-through: the DCA of every cycle goes to QCA, the selected rank's DCS to QCS, the other rank's QCS stays HIGH", "JESD82-511 5.2.3, Table 98"),
    O16 => ("RCD-O16", "DCS training mode: ALERT_n (or QLBx) = (s0 | !s1) | (s2 | !s3) of each group of four DCS_n samples; commands blocked", "JESD82-511 5.1.1"),
    O17 => ("RCD-O17", "DCA training mode: ALERT_n = XOR(DPAR, DCA[6:0]) of the sample taken with DCS0_n low, held until the next sample", "JESD82-511 5.2.1.2, Table 19"),
    O18 => ("RCD-O18", "QCS training mode: QCS of the selected rank toggles every cycle, QCA carries NOP, commands blocked", "JESD82-511 5.1.2"),
    O19 => ("RCD-O19", "self refresh with clock stop: QCS driven LOW and the other outputs high-Z; exit restores QCS HIGH on the NOP (SRX)", "JESD82-511 4.2.1, 4.2.2; Table 191 (tQDIS)"),
    O20 => ("RCD-O20", "error log RW20..RW24 holds the offending command's CA / DPAR / CS bits and the parity-error status bits", "JESD82-511 8.14 Tables 128, 129"),
    O21 => ("RCD-O21", "a CA parity error blocks later commands (no QCS) until Clear CA Parity Error", "JESD82-511 3.5, 8.6.2 notes 4, 5; defined here for the blocking after the first error"),
}
