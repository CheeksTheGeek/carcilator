#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generate docs/ref/gddr6/{commands,mode_registers}.{toml,md} and crates/gddr6/src/gen_tables.rs from the tables below, which are
the structure of JESD250D §7.1 Table 30 (command truth table) and §6 Figures 29-51 (mode registers), transcribed as DATA (no
specification text). Usage: python3 -I tools/gddr6/gen_tables.py <repo root>

Command rows: for each command the CKE_n levels (previous cycle, current cycle) and one entry per CK cycle holding the 11 CA values
(CA10 .. CA0) at the rising edge (R) and at the falling edge (F). Tokens: H, L (fixed), V (valid, don't care), or a field name:
BA3..BA0, R15..R0 (row), C6..C0 (column), M3..M0 + OP11..OP0 (MRS), B3..B0 + D9..D0 (LDFF), CE, BST15..BST0 (masks), the
refresh/AP flag names are fixed levels listed per command. CKE_n current cycle = L for every command except PDE, SRE, CAT (H).
"""
import json
import os
import sys

ROOT = sys.argv[1]
C = lambda t, p: f"JESD250D §7.1 Table 30 (p.{p})"
CA = ["CA10", "CA9", "CA8", "CA7", "CA6", "CA5", "CA4", "CA3", "CA2", "CA1", "CA0"]


def row(s):
    t = s.split()
    assert len(t) == 11, s
    return t


V11 = "V V V V V V V V V V V"
# name, symbol, cke_prev, cke_cur, note, cycles=[(R, F), ...]
CMDS = [
    ("NO OPERATION (1)", "NOP", "L", "L", "all three NOP encodings are the same NOP; (2) and (3) are allowed only during CA training", 76,
     [("V H H V V V V V V V V", "V H H V V V V V V V V")]),
    ("NO OPERATION (2)", "NOP2", "L", "L", "CA training only", 76, [("V H H V V V V V V V V", "V H L V V V V V V V V")]),
    ("NO OPERATION (3)", "NOP3", "L", "L", "CA training only", 76, [("V H L V V V V V V V V", "V H H V V V V V V V V")]),
    ("MODE REGISTER SET", "MRS", "L", "L", "M[3:0] = register address, OP[11:0] = opcode", 76,
     [("V H H M3 M2 M1 M0 OP3 OP2 OP1 OP0", "V H L OP11 OP10 OP9 OP8 OP7 OP6 OP5 OP4")]),
    ("ACTIVATE", "ACT", "L", "L", "R15 is CA10 and R14 is CA8 at the rising edge (V for densities without them); CA9 = L", 76,
     [("R15 L R14 BA3 BA2 BA1 BA0 R3 R2 R1 R0", "V R13 R12 R11 R10 R9 R8 R7 R6 R5 R4")]),
    ("READ", "RD", "L", "L", "CE = channel enable (H in two-channel mode)", 76,
     [("V H H BA3 BA2 BA1 BA0 C3 C2 C1 C0", "V L H L L V L CE C6 C5 C4")]),
    ("READ with Autoprecharge", "RDA", "L", "L", "", 76, [("V H H BA3 BA2 BA1 BA0 C3 C2 C1 C0", "V L H L L V H CE C6 C5 C4")]),
    ("Load FIFO", "LDFF", "L", "L", "B[3:0] = burst position, D[9:0] = DQ[7:0], DBI0_n, EDC0 data", 76,
     [("V H H B3 B2 B1 B0 D3 D2 D1 D0", "V L H H L D9 D8 D7 D6 D5 D4")]),
    ("READ Training", "RDTR", "L", "L", "", 76, [("V H H V V V V V V V V", "V L H H H V L CE V V V")]),
    ("WRITE without Mask", "WOM", "L", "L", "", 76, [("V H H BA3 BA2 BA1 BA0 C3 C2 C1 C0", "V L L L L V L CE C6 C5 C4")]),
    ("WRITE without Mask with Autoprecharge", "WOMA", "L", "L", "", 76, [("V H H BA3 BA2 BA1 BA0 C3 C2 C1 C0", "V L L L L V H CE C6 C5 C4")]),
    ("WRITE with double-byte mask", "WDM", "L", "L", "cycle 2 carries BST[15:0] (burst-position mask, 1 = write inhibit, Table 31)", 76,
     [("V H H BA3 BA2 BA1 BA0 C3 C2 C1 C0", "V L L H L V L CE C6 C5 C4"),
      ("V H H BST7 BST6 BST5 BST4 BST3 BST2 BST1 BST0", "V H H BST15 BST14 BST13 BST12 BST11 BST10 BST9 BST8")]),
    ("WRITE with double-byte mask with Autoprecharge", "WDMA", "L", "L", "", 76,
     [("V H H BA3 BA2 BA1 BA0 C3 C2 C1 C0", "V L L H L V H CE C6 C5 C4"),
      ("V H H BST7 BST6 BST5 BST4 BST3 BST2 BST1 BST0", "V H H BST15 BST14 BST13 BST12 BST11 BST10 BST9 BST8")]),
    ("WRITE with single-byte mask", "WSM", "L", "L", "cycle 2 = byte 0 mask BST[15:0], cycle 3 = byte 1 mask", 76,
     [("V H H BA3 BA2 BA1 BA0 C3 C2 C1 C0", "V L L L H V L CE C6 C5 C4"),
      ("V H H BST7 BST6 BST5 BST4 BST3 BST2 BST1 BST0", "V H H BST15 BST14 BST13 BST12 BST11 BST10 BST9 BST8"),
      ("V H H BST7 BST6 BST5 BST4 BST3 BST2 BST1 BST0", "V H H BST15 BST14 BST13 BST12 BST11 BST10 BST9 BST8")]),
    ("WRITE with single-byte mask with Autoprecharge", "WSMA", "L", "L", "", 76,
     [("V H H BA3 BA2 BA1 BA0 C3 C2 C1 C0", "V L L L H V H CE C6 C5 C4"),
      ("V H H BST7 BST6 BST5 BST4 BST3 BST2 BST1 BST0", "V H H BST15 BST14 BST13 BST12 BST11 BST10 BST9 BST8"),
      ("V H H BST7 BST6 BST5 BST4 BST3 BST2 BST1 BST0", "V H H BST15 BST14 BST13 BST12 BST11 BST10 BST9 BST8")]),
    ("WRITE Training", "WRTR", "L", "L", "", 76, [("V H H V V V V V V V V", "V L L H H V L CE V V V")]),
    ("PRECHARGE (per bank)", "PREpb", "L", "L", "", 76, [("V H L BA3 BA2 BA1 BA0 V V V V", "V L L V V V L V V V V")]),
    ("PRECHARGE (all banks)", "PREab", "L", "L", "", 76, [("V H L V V V V V V V V", "V L L V V V H V V V V")]),
    ("PER-BANK / PER-2-BANK REFRESH", "REFpb", "L", "L", "REFp2b when MR8 OP7 = 1; CA5(F) = V (REF) for devices without refresh management", 77,
     [("V H L BA3 BA2 BA1 BA0 V V V V", "V L H V V V L V V V V")]),
    ("REFRESH (all banks)", "REFab", "L", "L", "", 77, [("V H L V V V V V V V V", "V L H V V V H V V V V")]),
    ("PER-BANK / PER-2-BANK REFRESH MANAGEMENT", "RFMpb", "L", "L", "only for devices that require refresh management (Vendor ID2); CA5(F) = L", 77,
     [("V H L BA3 BA2 BA1 BA0 V V V V", "V L H V V L L V V V V")]),
    ("REFRESH MANAGEMENT (all banks)", "RFMab", "L", "L", "as above", 77, [("V H L V V V V V V V V", "V L H V V L H V V V V")]),
    ("POWER DOWN ENTRY", "PDE", "L", "H", "", 77, [("V H H V V V V V V V V", "V H H V V V V V V V V")]),
    ("POWER DOWN EXIT", "PDX", "H", "L", "", 77, [("V H H V V V V V V V V", "V H H V V V V V V V V")]),
    ("SELF REFRESH ENTRY", "SRE", "L", "H", "", 77, [("V H L V V V V V V V V", "V L H V V V V V V V V")]),
    ("SELF REFRESH EXIT", "SRX", "H", "L", "", 77, [("V H H V V V V V V V V", "V H H V V V V V V V V")]),
    ("COMMAND ADDRESS TRAINING CAPTURE", "CAT", "L", "H", "CKE_n = H; only decoded in CA training mode", 77,
     [("V V V V V V V V V V V", "V V V V V V V V V V V")]),
]
NOTES_CMD = [
    "CKE_n(n) for the CKE_n truth table (Table 50, p.132): CKE_n is an SDR pin sampled at the rising edge of CK; H H = maintain power-down / self refresh, "
    "H L with NOP = exit, L H with NOP = power-down entry (all banks idle: precharge PD, else active PD), L H with REFab encoding = self refresh entry.",
    "CE (channel enable) is meaningful in PC mode; in two channel mode CE shall be driven HIGH (Table 30 note 6).",
    "With CABI enabled and CABI_n = L the physical CA values are inverted (Table 30 note 2, §4.2).",
]

MRS = {}  # register -> list of fields (name, hi, lo, desc, encodings)


def F(mr, name, hi, lo, desc, enc=None):
    MRS.setdefault(mr, []).append(dict(name=name, hi=hi, lo=lo, desc=desc, enc=enc or {}))


FIG = {0: 30, 1: 31, 2: 32, 3: 34, 4: 35, 5: 36, 6: 37, 7: 42, 8: 43, 9: 38, 10: 44, 11: 46, 12: 47, 15: 50}
PG = {0: 45, 1: 47, 2: 49, 3: 52, 4: 54, 5: 56, 6: 58, 7: 63, 8: 65, 9: 59, 10: 67, 11: 69, 12: 71, 15: 74}
# MR0
F(0, "WLmrs", 2, 0, "write latency", {"000": 8, "001": 9, "010": 10, "011": 11, "100": 12, "101": 5, "110": 6, "111": 7})
F(0, "RL[3:0]", 6, 3, "read latency low bits (RL = {MR12 OP3, MR8 OP8, MR0 OP[6:3]} + 5, codes 4..49 valid -> 9..54)")
F(0, "TM", 7, 7, "test mode (vendor; must be 0)")
F(0, "WR[3:0]", 11, 8, "write recovery low bits (WR = {MR12 OP5, MR8 OP9, MR0 OP[11:8]} + 4, codes 0..47 valid -> 4..51)")
F(1, "DRV", 1, 0, "driver strength", {"00": "auto 60/40", "01": "auto 48/40", "10": "vendor", "11": "vendor"})
F(1, "DTERM", 3, 2, "data termination", {"00": "disabled", "01": "60 ohm", "10": "120 ohm", "11": "48 ohm"})
F(1, "PLLRANGE", 5, 4, "PLL/DLL range (vendor)")
F(1, "CALUPD", 6, 6, "calibration update", {"0": "on", "1": "off"})
F(1, "PLLDLL", 7, 7, "PLL/DLL enable", {"0": "off", "1": "on"})
F(1, "RDBI", 8, 8, "read DBI", {"0": "on", "1": "off"})
F(1, "WDBI", 9, 9, "write DBI", {"0": "on", "1": "off"})
F(1, "CABI", 10, 10, "command address bus inversion", {"0": "on (default after reset)", "1": "off"})
F(1, "PLLRST", 11, 11, "PLL/DLL reset (self clearing)", {"0": "no", "1": "yes"})
F(2, "OCDPD", 2, 0, "OCD pulldown driver offset", {"000": 0, "001": 1, "010": 2, "011": 3, "100": -4, "101": -3, "110": -2, "111": -1})
F(2, "OCDPU", 5, 3, "OCD pullup driver offset", {"000": 0, "001": 1, "010": 2, "011": 3, "100": -4, "101": -3, "110": -2, "111": -1})
F(2, "SELFREF", 7, 6, "self refresh rate", {"00": "32 ms", "01": "vendor", "10": "vendor", "11": "temperature controlled"})
F(2, "EDCMODE", 8, 8, "EDC rate", {"0": "full data rate", "1": "half data rate"})
F(2, "RDQS", 9, 9, "RDQS mode (EDC pins act as read strobe; no CRC)", {"0": "off", "1": "on"})
F(2, "CADTSRF", 10, 10, "CA training with self refresh", {"0": "off", "1": "on"})
F(2, "EDCHR", 11, 11, "EDC hold rate", {"0": "full data rate", "1": "half data rate"})
F(3, "DQTERMOFF", 2, 0, "data and WCK termination offset", {"000": 0, "001": 1, "010": 2, "011": 3, "100": -4, "101": -3, "110": -2, "111": -1})
F(3, "CATERMOFF", 5, 3, "CA termination offset", {"000": 0, "001": 1, "010": 2, "011": 3, "100": -4, "101": -3, "110": -2, "111": -1})
F(3, "INFO", 7, 6, "DRAM info readout", {"00": "off", "01": "Vendor ID1", "10": "temperature readout", "11": "Vendor ID2"})
F(3, "WRSCALE", 9, 8, "WR scaling", {"00": "1x", "01": "2x", "10": "3x", "11": "RFU"})
F(3, "BG", 11, 10, "bank groups", {"00": "off (tCCDL = tCCDS = 2 tCK)", "01": "off", "10": "on, tCCDL = 4 tCK", "11": "on, tCCDL = 3 tCK"})
F(4, "EDCHOLD", 3, 0, "EDC hold pattern (reset 1111); OP0 is burst position 0", {})
F(4, "CRCRL", 8, 7, "CRC read latency", {"00": 4, "01": 1, "10": 2, "11": 3})
F(4, "RDCRC", 9, 9, "read CRC", {"0": "on", "1": "off"})
F(4, "WRCRC", 10, 10, "write CRC", {"0": "on", "1": "off"})
F(4, "CRCWL[2:0]", 6, 4, "CRC write latency low bits, code {MR12 OP4, OP6, OP5, OP4}: x000 15, x001 16, 0010 RFU, 0011 10, 0100 11, 0101 12, 0110 13, 0111 14, 1010 17, 1011 18, 1100 19, 1101 20, 1110 21, 1111 RFU")
F(4, "EDCINV", 11, 11, "EDC hold pattern invert for EDC1", {"0": "not inverted", "1": "inverted"})
F(5, "LP1", 0, 0, "low power mode 1 (relaxed core timing, optional)", {"0": "off", "1": "on"})
F(5, "LP2", 1, 1, "WCK receivers off in power-down (WCK2CK training needed on exit)", {"0": "off", "1": "on"})
F(5, "LP3", 2, 2, "no RDTR/WRTR/LDFF/temperature readout during REFab", {"0": "off", "1": "on"})
F(5, "PLLBW", 5, 3, "PLL/DLL bandwidth (vendor)")
F(5, "RAS", 11, 6, "tRAS in clocks (0 = RFU, 1..63)")
F(6, "VREFD", 6, 0, "VREFD level, 0..95 = 0.490 + 0.005 x n VDDQ; 96..127 not valid")
F(6, "PINSUB", 11, 7, "pin sub-address: 0..7 DQ0..7, 8 DBI0_n, 0x10..0x17 DQ8..15, 0x18 DBI1_n, byte-wide codes 0x0F (byte 0) / 0x1F (byte 1), TX EQ 0x0A / 0x1A")
F(7, "WCKAP", 0, 0, "WCK2CK alignment point", {"0": "at the phase detector", "1": "at the balls"})
F(7, "HIBERNATE", 1, 1, "hibernate self refresh with the next SRE (self clearing)", {"0": "off", "1": "on"})
F(7, "PLLDELC", 2, 2, "PLL delay compensation", {"0": "off", "1": "on"})
F(7, "LFMODE", 3, 3, "low frequency mode", {"0": "off", "1": "on"})
F(7, "AUTOSYNC", 4, 4, "WCK2CK auto synchronization", {"0": "off", "1": "on"})
F(7, "DQPRE", 5, 5, "DQ preamble", {"0": "off", "1": "on"})
F(7, "HALFVREFC", 6, 6, "half VREFC", {"0": "0.7 x VDDQ / programmed", "1": "0.5 x VDDQ"})
F(7, "HALFVREFD", 7, 7, "half VREFD", {"0": "programmed VREFD and DFE", "1": "0.5 x VDDQ"})
F(7, "VDDRANGE", 9, 8, "VDD range", {"00": "default"})
F(7, "DCC", 11, 10, "duty cycle corrector", {"00": "off", "01": "start", "11": "hold"})
F(8, "CATERM_L", 1, 0, "CAL termination", {"00": "disabled", "01": "60 ohm", "10": "120 ohm"})
F(8, "CATERM_H", 3, 2, "CAH termination", {"00": "disabled", "01": "60 ohm", "10": "120 ohm", "11": "240 ohm"})
F(8, "CATO", 4, 4, "CA termination override", {"0": "off", "1": "on"})
F(8, "EDCHIZ", 5, 5, "EDC Hi-Z", {"0": "off", "1": "on"})
F(8, "CKAC", 6, 6, "CK auto calibration during REFab", {"0": "disabled", "1": "enabled"})
F(8, "REFP2B", 7, 7, "per-bank (0) or per-2-bank (1) refresh", {"0": "REFpb", "1": "REFp2b"})
F(8, "RLEHF", 8, 8, "read latency extra high frequency (RL bit 4)")
F(8, "WREHF", 9, 9, "write recovery extra high frequency (WR bit 4)")
F(8, "CKTERM", 11, 10, "CK termination", {"00": "value at RESET", "01": "60 ohm", "10": "120 ohm", "11": "disabled"})
F(9, "DFE", 3, 0, "decision feedback equalization, +- 0.5% VDDQ per step (0 = off, 15 = +-7.5%)")
F(9, "PINSUB", 11, 7, "pin sub-address (as MR6)")
F(10, "VREFCOFF", 3, 0, "VREFC offset", {"0000": 0, "0001": 1, "0010": 2, "0011": 3, "0100": 4, "0101": 5, "0110": 6, "0111": 7, "1000": 0, "1001": -7, "1010": -6, "1011": -5, "1100": -4, "1101": -3, "1110": -2, "1111": -1})
F(10, "WCKINV0", 5, 4, "WCK inversion / quad shift byte 0", {"00": "0 deg", "01": "90 deg", "10": "180 deg", "11": "270 deg"})
F(10, "WCKINV1", 7, 6, "WCK inversion / quad shift byte 1", {"00": "0 deg", "01": "90 deg", "10": "180 deg", "11": "270 deg"})
F(10, "WCK2CK", 8, 8, "WCK2CK training", {"0": "off", "1": "on"})
F(10, "WCKRATIO", 9, 9, "WCK ratio", {"0": "half data rate (WCK DDR)", "1": "quarter data rate (WCK QDR)"})
F(10, "WCKTERM", 11, 10, "WCK termination", {"00": "disabled", "01": "60 ohm", "10": "120 ohm", "11": "reserved"})
F(11, "PASRBANK", 7, 0, "PASR 2-bank mask (bit n masks banks 2n, 2n+1 from refresh in self refresh)")
F(11, "PASRSEG", 11, 8, "PASR row segment mask (R[MSB:MSB-1])")
F(12, "VDDQOFF", 0, 0, "hibernate self refresh with VDDQ off (optional)", {"0": "disabled", "1": "enabled"})
F(12, "P2BR", 1, 1, "REFp2b don't-care bank address bit", {"0": "BA0", "1": "BA3"})
F(12, "PRBS", 2, 2, "pseudo random EDC pattern (optional, vendor)", {"0": "disabled", "1": "enabled"})
F(12, "RLEHF2", 3, 3, "read latency extra high frequency 2 (RL bit 5)")
F(12, "CRCWLEHF", 4, 4, "CRC write latency extra high frequency")
F(12, "WREHF2", 5, 5, "write recovery extra high frequency 2 (WR bit 5)")
F(15, "MREA", 0, 0, "MRS to MR0-MR14 blocked for channel A (evaluated by channel A only)", {"0": "not blocked", "1": "blocked"})
F(15, "MREB", 1, 1, "MRS to MR0-MR14 blocked for channel B (evaluated by channel B only)", {"0": "not blocked", "1": "blocked"})
F(15, "CADT", 3, 2, "command address training", {"00": "off", "01": "CA[9:0] rising edge", "10": "CA[9:0] falling edge", "11": "CABI_n and CA10"})

PINS = """# GDDR6 pins as modelled (JESD250D §9.5 Table 78 area, p.177; §9.7 x8 mode; §9.8 pseudo-channel mode)
common: CK_t CK_c RESET_n (and ZQ, VREFC, TEST pins: electrical / test, not modelled)
per channel (A, B): CKE_n CABI_n CA[10:0] (CA10 only for 24 Gb and 32 Gb; CA[9:0] otherwise) WCK0_t/c WCK1_t/c DQ[15:0] DBI0_n DBI1_n EDC0 EDC1
channel A byte 0 = DQ[7:0] DBI0_n EDC0 WCK0; byte 1 = DQ[15:8] DBI1_n EDC1 WCK1; same for channel B
x16 mode: both bytes of both channels active; x8 mode (clamshell, byte 0 of channel A and byte 1 of channel B active): selected by EDC1_A and EDC0_B at the rising edge of RESET_n (HIGH = x16, LOW = x8)
2-channel / pseudo-channel mode: CA6 of both channels at the rising edge of RESET_n (HIGH = 2 channel, LOW = PC)
CK termination: CA[5:4] at RESET_n rising; CA termination: CA[1:0]_A and CA[3:2]_B at RESET_n rising (Tables 3, 4)
"""


def emit_cmds():
    t = ["# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.",
         "# GENERATED by tools/gddr6/gen_tables.py; do not edit. JESD250D §7.1 Table 30 (p.76-77): the command truth table as data.",
         "# Columns CA10..CA0 at the rising (R) and falling (F) edge of CK; cke = CKE_n (previous, current); V = valid, don't care.",
         ""]
    for n, s, kp, kc, note, pg, cyc in CMDS:
        t += ["[[command]]", f'name = "{n}"', f'symbol = "{s}"', f'cke_prev = "{kp}"', f'cke_cur = "{kc}"', f'cycles = {len(cyc)}',
              f'cite = "JESD250D §7.1 Table 30 (p.{pg})"']
        if note:
            t.append(f'note = {json.dumps(note)}')
        for i, (r, f) in enumerate(cyc):
            t.append(f'r{i + 1} = {json.dumps(r)}')
            t.append(f'f{i + 1} = {json.dumps(f)}')
        t.append("")
    open(f"{ROOT}/docs/ref/gddr6/commands.toml", "w").write("\n".join(t))
    m = ["<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->",
         "# GDDR6 command truth table (JESD250D §7.1 Table 30, p.76-77)", "",
         "One command is the CA[10:0] values at the rising (R) and falling (F) edge of one CK cycle (multi-cycle commands: further cycles). "
         "CKE_n (previous, current). V = valid level, any. Generated from `commands.toml`.", "",
         "| Symbol | CKE_n | Cycle | Edge | " + " | ".join(CA) + " |", "|---|---|---|---|" + "---|" * 11]
    for n, s, kp, kc, note, pg, cyc in CMDS:
        for i, (r, f) in enumerate(cyc):
            for e, v in (("R", r), ("F", f)):
                m.append(f"| {s if i == 0 and e == 'R' else ''} | {kp}{kc if i == 0 and e == 'R' else ''} | {i + 1} | {e} | " + " | ".join(v.split()) + " |")
    m += ["", "Notes:"] + [f"- {x}" for x in NOTES_CMD]
    m += ["", "Per-command notes:"] + [f"- {s}: {note}" for n, s, kp, kc, note, pg, cyc in CMDS if note]
    open(f"{ROOT}/docs/ref/gddr6/commands.md", "w").write("\n".join(m) + "\n")


def emit_mr():
    t = ["# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.",
         "# GENERATED by tools/gddr6/gen_tables.py; do not edit. JESD250D §6 mode register fields as data (Figures 29-51).", ""]
    for mr in sorted(MRS):
        for f in MRS[mr]:
            t += ["[[field]]", f"mr = {mr}", f'name = "{f["name"]}"', f"hi = {f['hi']}", f"lo = {f['lo']}", f'desc = {json.dumps(f["desc"])}',
                  f'cite = "JESD250D §6 Figure {FIG[mr]} (p.{PG[mr]})"']
            if f["enc"]:
                t.append("enc = { " + ", ".join(f'"{k}" = {json.dumps(v)}' for k, v in f["enc"].items()) + " }")
            t.append("")
    open(f"{ROOT}/docs/ref/gddr6/mode_registers.toml", "w").write("\n".join(t))
    m = ["<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->",
         "# GDDR6 mode registers (JESD250D §6)", "",
         "MRS: CA[7:4] (R) = M[3:0], OP[3:0] = CA[3:0] (R), OP[11:4] = CA[7:0]... see `commands.md`. MR13/MR14 are vendor specific (reserved). "
         "Only MR0-MR12 and MR15 are defined. Values are decoded exactly as printed (Figures 30-50); RL/WR/CRCWL are spread over several registers "
         "(MR0 + MR8 + MR12). Generated from `mode_registers.toml`.", ""]
    for mr in sorted(MRS):
        m += [f"## MR{mr} (JESD250D §6 Figure {FIG[mr]}, p.{PG[mr]})", "", "| Bits | Field | Meaning | Encodings |", "|---|---|---|---|"]
        for f in MRS[mr]:
            b = f"OP{f['hi']}" if f["hi"] == f["lo"] else f"OP[{f['hi']}:{f['lo']}]"
            e = "; ".join(f"{k} = {v}" for k, v in f["enc"].items())
            m.append(f"| {b} | {f['name']} | {f['desc']} | {e} |")
        m.append("")
    m += ["## Initial values", "",
          "No mode register has a defined default except: CABI (MR1 OP10 = 0 = on), CA termination, CK termination at RESET (§6.2, §6.9), the EDC hold pattern "
          "(MR4 OP[3:0] = 1111, §6.5), MR1 OP[3:0], OP6 and OP10 = 0, MR2 OP10 = 0, MR7 OP6 = 0, MR8 OP4 = 0, MR10 OP[11:10], OP[3:0] = 0. "
          "The model treats every other bit as never written (reads of its meaning before the first MRS are X in the sense of README Resolved #5).", ""]
    open(f"{ROOT}/docs/ref/gddr6/mode_registers.md", "w").write("\n".join(m))


def emit_rs():
    r = ["// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.",
         "// GENERATED by tools/gddr6/gen_tables.py from the command and mode register tables; do not edit.",
         "//! Generated tables: the command truth table rows (Table 30) and mode register fields (Figures 29-51).", "",
         "use crate::spec::{CmdRow, MrField};", "", "pub static COMMAND_ROWS: &[CmdRow] = &["]
    for n, s, kp, kc, note, pg, cyc in CMDS:
        cs = ", ".join(f'(r#"{a}"#, r#"{b}"#)' for a, b in cyc)
        r.append(f'    CmdRow {{ name: "{n}", symbol: "{s}", cke_prev: b\'{kp}\', cke_cur: b\'{kc}\', cycles: &[{cs}] }},')
    r += ["];", "", "pub static MR_FIELDS: &[MrField] = &["]
    for mr in sorted(MRS):
        for f in MRS[mr]:
            r.append(f'    MrField {{ mr: {mr}, name: "{f["name"]}", hi: {f["hi"]}, lo: {f["lo"]} }},')
    r.append("];")
    open(f"{ROOT}/crates/gddr6/src/gen_tables.rs", "w").write("\n".join(r) + "\n")


if __name__ == "__main__":
    os.makedirs(f"{ROOT}/docs/ref/gddr6", exist_ok=True)
    os.makedirs(f"{ROOT}/crates/gddr6/src", exist_ok=True)
    emit_cmds()
    emit_mr()
    emit_rs()
    open(f"{ROOT}/docs/ref/gddr6/pinout.md", "w").write(
        "<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->\n# GDDR6 pins (JESD250D §9)\n\n```\n" + PINS + "```\n")
    print(f"{len(CMDS)} commands, {sum(len(v) for v in MRS.values())} MR fields, {len(MRS)} registers")
