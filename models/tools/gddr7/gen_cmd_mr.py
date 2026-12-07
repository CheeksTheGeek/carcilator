#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Generates docs/ref/gddr7/commands.toml (JESD239F section 6.2 Table 75, p.126-130) and docs/ref/gddr7/mode_registers.toml
# (section 4 Tables 20-55, p.42-86) from a transcription kept inline.  Usage: python3 -I tools/gddr7/gen_cmd_mr.py docs/ref/gddr7
import sys

D = sys.argv[1]


def q(s):
    return '"' + str(s).replace("\\", "\\\\").replace('"', '\\"') + '"'


# ------------------------------------------------------------------ commands (Table 75)
H, L, V = "H", "L", "V"
# row bus cycles: [CA0, CA1, CA2]; column bus cycles: [CA3, CA4]
CMD = []


def row(sym, name, cycles, colreq, notes, desc=""):
    CMD.append(dict(sym=sym, name=name, bus="row", row=cycles, col=colreq, notes=notes, desc=desc))


def col(sym, name, cycles, notes, desc=""):
    CMD.append(dict(sym=sym, name=name, bus="column", col=cycles, row="valid row command(s)", notes=notes, desc=desc))


B = "CABI"
row("RNOP1", "Row No Operation 1", [[H, B, H], [H, H, H], [V, V, V], [V, V, V]], "valid column command", [1, 2, 3])
row("RNOP2", "Row No Operation 2", [[H, H, H]] * 4, "CNOP2", [1, 3])
row("ACT", "Activate (select bank and activate row)", [[L, B, "V/R16"], ["R13", "V/R14", "V/R15"], ["BA2", "BA3", "R12"], ["BA0", "BA1", "R11"], ["R9", B, "R10"], ["R6", "R7", "R8"], ["R3", "R4", "R5"], ["R0", "R1", "R2"]], "valid column command(s)", [1, 2, 4])
row("MRS", "Mode Register Set", [[H, B, H], [L, H, "M5"], ["M2", "M3", "M4"], ["M0", "M1", "OP11"], ["OP9", B, "OP10"], ["OP6", "OP7", "OP8"], ["OP3", "OP4", "OP5"], ["OP0", "OP1", "OP2"]], "CNOP1", [1, 2, 5])
row("LDFF", "Load FIFO", [[H, B, H], [H, L, L], ["B2", "B3", "B4"], ["B0", "B1", V], ["D9", B, "D10"], ["D6", "D7", "D8"], ["D3", "D4", "D5"], ["D0", "D1", "D2"]], "CNOP1", [1, 2, 6])
row("PREpb", "Precharge Per-Bank", [[H, B, H], [L, L, H], ["BA2", "BA3", "DRFM"], ["BA0", "BA1", V]], "valid column command", [1, 2, 8])
row("PREab", "Precharge All-Bank", [[H, B, H], [L, L, L], [V, V, V], [V, V, V]], "valid column command", [1, 2])
row("REFpb", "Refresh Per-Bank", [[H, B, L], [L, H, H], ["BA2", "BA3", V], ["BA0", "BA1", V]], "valid column command", [1, 2, 8])
row("REFab", "Refresh All-Bank", [[H, B, L], [L, H, L], [V, V, V], [V, "TR", V]], "valid column command", [1, 2])
row("RFMpb", "Refresh Management Per-Bank", [[H, B, L], [H, L, H], ["BA2", "BA3", "DRFM"], ["BA0", "BA1", V]], "valid column command", [1, 2, 8])
row("RFMab", "Refresh Management All-Bank", [[H, B, L], [H, L, L], [V, V, V], [V, V, V]], "valid column command", [1, 2])
row("PDE", "Power-Down Entry", [[H, H, L], [L, L, L], [L, H, H], [H, H, H]], "CNOP1", [1, 9])
row("SLE", "Sleep Entry", [[H, H, L], [L, L, L], [H, H, H], [H, H, H]], "CNOP1", [1, 9])
row("SRE", "Self Refresh Entry", [[H, H, L], [L, L, L], [L, L, H], [H, "TR", H]], "CNOP1", [1, 9])
row("SRSE", "Self Refresh Sleep Entry", [[H, H, L], [L, L, L], [H, L, H], [H, H, H]], "CNOP1", [1, 9])
row("PDX/SRX", "Power-Down Exit / Self Refresh Exit", [[H, H, L], [L, L, L], [H, H, L], [H, H, L]], "CNOP1", [1, 9])
row("CATE", "CA Training Entry", [[H, H, L], [L, L, H], [V, L, L], [V, V, V]], "CNOP1", [1, 9])
col("CNOP1", "Column No Operation 1", [[H, H], [H, H], [V, V], [V, "CAPAR"]], [1, 3])
col("CNOP2", "Column No Operation 2", [[H, H]] * 4, [1, 3])
col("IRD", "Info Read", [[H, H], [L, L], [V, V], [V, "CAPAR"], ["OP5", "OP6"], ["OP3", "OP4"], ["OP1", "OP2"], ["OP0", "CAPAR"]], [1, 2])
col("RDTR", "Read Training", [[H, H], [L, H], [V, V], [L, "CAPAR"], [V, V], [V, V], [V, V], [V, "CAPAR"]], [1, 2])
col("RDWTEC", "Read the Write Training Error Counter", [[H, H], [L, H], [V, V], [H, "CAPAR"], [V, V], [V, V], [V, V], [V, "CAPAR"]], [1, 2, 12])
col("WRTR", "Write Training", [[H, H], [H, L], [H, V], [H, "CAPAR"], [V, V], [V, V], [V, V], [V, "CAPAR"]], [1, 2])
col("RCKSTRT", "RCK Start", [[H, H], [H, L], [L, V], [L, "CAPAR"], [V, V], [V, V], [V, V], [V, "CAPAR"]], [1, 2, 12])
col("RCKSTOP", "RCK Stop", [[H, H], [H, L], [H, V], [L, "CAPAR"], [V, V], [V, V], [V, V], [V, "CAPAR"]], [1, 2, 12])
col("RD", "Read (select bank, column, start burst)", [[L, H], ["BA2", "BA3"], ["BA0", "BA1"], [H, "CAPAR"], ["C5", "V(C6)"], ["C3", "C4"], ["C1", "C2"], ["C0", "CAPAR"]], [1, 2, 7])
col("RDA", "Read with Autoprecharge", [[L, H], ["BA2", "BA3"], ["BA0", "BA1"], [L, "CAPAR"], ["C5", "V(C6)"], ["C3", "C4"], ["C1", "C2"], ["C0", "CAPAR"]], [1, 2, 7])
col("WR", "Write (select bank, column, start burst)", [[H, L], ["BA2", "BA3"], ["BA0", "BA1"], [H, "CAPAR"], ["C5", "V(C6)"], ["C3", "C4"], ["C1", "C2"], ["C0", "CAPAR"]], [1, 2, 7])
col("WRA", "Write with Autoprecharge", [[H, L], ["BA2", "BA3"], ["BA0", "BA1"], [L, "CAPAR"], ["C5", "V(C6)"], ["C3", "C4"], ["C1", "C2"], ["C0", "CAPAR"]], [1, 2, 7])

NOTES = {
    1: "H = Logic High Level; L = Logic Low Level; V = Valid, signal may be H or L, but not floating.",
    2: "Values shown for CA[4:0] are logical values; the physical values are inverted when CABI is enabled and CABI = L.",
    3: "Both encodings perform the same NOP. NOP2 encodings are used when the state of the CA bus is required to be High.",
    4: "BA[3:0] bank address, R[(16),(15),(14),13:0] row address; R14 only on 16 Gb 2-channel, 24/32 Gb 4-channel and 48/64/96/128 Gb; R15 only on 24/32 Gb 2-channel and 48/64/96/128 Gb; R16 only 48/64/96/128 Gb 2-channel (see Addressing).",
    5: "M[5:0] provide the Mode Register address (MRA), OP[11:0] the opcode to be loaded.",
    6: "B[4:0] select the burst position, D[10:0] provide the data.",
    7: "BA[3:0] bank address, C[(6),5:0] column address; no sub-word addressing within a burst of 16 symbols. C6 reserved for future use.",
    8: "BA[3:0] provide the bank address.",
    9: "CNOP1 required on the column bus (CA[4:3]).",
    10: "CABI and CAPAR are calculated on CA[4:0].",
    11: "CATX is 16 consecutive WCK cycles of L (n to n+15) on all CA inputs.",
    12: "Vendors may support an optional alternate Command Set B selected by MR29 OP5 (Vendor ID5).",
}

o = ["# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD239F for internal use; the specification itself is not reproduced.",
     "# GENERATED by tools/gddr7/gen_cmd_mr.py - do not edit.", "",
     "[meta]",
     'source = "JEDEC JESD239F section 6.1-6.4, Table 74 and Table 75 (p.125-131), rendered pages checked against the text extraction"',
     'cycle_unit = "WCK cycles (CA is sampled at every rising WCK edge); 4 WCK cycles = 1 CK4 cycle; a command spans 4 or 8 WCK cycles (1 or 2 CK4 cycles); the row bus is CA[2:0], the column bus CA[4:3]; CABI is CA1 of cycle 0 and again of cycle 4, CAPAR is CA4 of cycle 3 (and 7) (Table 74, p.125)"',
     'cabi_parity_rule = "section 2.6-2.8 (p.10-11): CAPAR even parity over the 18 CA bits + CABI + CAPAR (20 bits per 4-cycle row+column pair); the host inverts all 20 bits (CABI becomes low) when more than 10 of them would be low, so that at most 9 pins are low (Figure 4 prints only the question count > 10; the counted quantity is low bits by the statement of a maximum of 9 low CA inputs, p.11: defined here)"',
     'notes_ref = "see [notes]"', ""]
for c in CMD:
    o.append("[[command]]")
    o.append("symbol = %s" % q(c["sym"]))
    o.append("name = %s" % q(c["name"]))
    o.append("bus = %s" % q(c["bus"]))
    o.append("wck_cycles = %d" % len(c["row"] if c["bus"] == "row" else c["col"]))
    if c["bus"] == "row":
        o.append("row = [" + ", ".join("[" + ", ".join(q(x) for x in cy) + "]" for cy in c["row"]) + "]")
        o.append("column = %s" % q(c["col"]))
    else:
        o.append("column = [" + ", ".join("[" + ", ".join(q(x) for x in cy) + "]" for cy in c["col"]) + "]")
        o.append("row = %s" % q(c["row"]))
    o.append("notes = [" + ", ".join(str(n) for n in c["notes"]) + "]")
    o.append('src = "JESD239F Table 75 (p.126-130)"')
    o.append("")
# CSP and CATX (all five CA pins)
o.append("[[command]]\nsymbol = \"CSP\"\nname = \"Command Start Point\"\nbus = \"all\"\nwck_cycles = 4")
o.append('ca = [["H", "L", "H", "L", "H"], ["H", "H", "H", "H", "H"], ["H", "H", "H", "H", "H"], ["H", "H", "H", "H", "H"]]')
o.append('note = "cycle 0 CA1 and CA3 low, all else high; the low bits land on UI 0..3 of the CK4 cycle according to the DRAM phase (Figure 60): LHHH aligned, HLHH, HHLH, HHHL = CK4 90/180/270 degrees off"')
o.append("notes = [1]\nsrc = \"JESD239F Table 75 (p.130), section 6.4 (p.132)\"\n")
o.append("[[command]]\nsymbol = \"CATX\"\nname = \"CA Training Exit\"\nbus = \"all\"\nwck_cycles = 16")
o.append('ca = "all five CA pins low for 16 consecutive WCK cycles (n .. n+15)"')
o.append("notes = [1, 11]\nsrc = \"JESD239F Table 75 (p.130), section 5.2\"\n")
o.append("[notes]")
for k, v in NOTES.items():
    o.append("n%d = %s" % (k, q(v)))
o.append("")
o.append("# Table 90 (p.192): minimum command-to-command delays after RD/WR/RDA/WRA and the PRE / refresh rules, in nCK4")
T90 = [
    ("RD", "PREpb(same bank)", "RU(tRTPSB/tCK)"), ("RD", "PREpb(other bank)", "0"), ("RD", "PREab", "RU(tRTPSB/tCK)"), ("RD", "MRS", "tRDMRS"),
    ("RD", "WR/WRA(any bank)", "RU(tRTW/tCK)"), ("RD", "RD/RDA(same bank)", "tCCDSB"), ("RD", "RD/RDA(other bank)", "tCCD"),
    ("RDA", "PREpb(other bank)", "0"), ("RDA", "PREab", "RU(tRTPSB/tCK)"), ("RDA", "MRS", "tRDMRS"),
    ("RDA", "ACT or REFpb/RFMpb(same bank)", "RTPSB + RU(tRP/tCK)"), ("RDA", "WR/WRA(same bank)", "illegal"),
    ("RDA", "WR/WRA(other bank)", "RU(tRTW/tCK)"), ("RDA", "RD/RDA(same bank)", "illegal"), ("RDA", "RD/RDA(other bank)", "tCCD"),
    ("WR", "PREpb(same bank)", "WL + BL/8 + RU(tWR/tCK)"), ("WR", "PREpb(other bank)", "0"), ("WR", "PREab", "WL + BL/8 + RU(tWR/tCK)"),
    ("WR", "MRS", "tWRMRS"), ("WR", "WR/WRA(same bank)", "tCCDSB"), ("WR", "WR/WRA(other bank)", "tCCD"),
    ("WR", "RD(same bank)", "WL + BL/8 + RU(tWTR/tCK)"), ("WR", "RDA(same bank)", "WL + BL/8 + MAX(RU(tWR/tCK) - RU(tRTPSB/tCK), RU(tWTR/tCK))"),
    ("WR", "RD/RDA(other bank)", "WL + BL/8 + RU(tWTR/tCK)"),
    ("WRA", "PREpb(other bank)", "0"), ("WRA", "PREab", "WL + BL/8 + RU(tWR/tCK)"), ("WRA", "MRS", "tWRAMRS"),
    ("WRA", "ACT or REFpb/RFMpb(same bank)", "WL + BL/8 + WR + RU(tRP/tCK)"), ("WRA", "WR/WRA(same bank)", "illegal"),
    ("WRA", "WR/WRA(other bank)", "tCCD"), ("WRA", "RD/RDA(same bank)", "illegal"), ("WRA", "RD/RDA(other bank)", "WL + BL/8 + RU(tWTR/tCK)"),
    ("PREpb", "PREpb(any bank) or PREab", "tPPD"), ("PREpb", "ACT(other bank), MRS or REFpb(other bank)", "tRPD"),
    ("PREab", "PREpb(any bank) or PREab", "tPPD"),
]
for a, b, v in T90:
    o.append('[[table90]]\nfrom = %s\nto = %s\ndelay = %s\nunit = "nCK4"\nsrc = "JESD239F Table 90 (p.192)"\n' % (q(a), q(b), q(v)))
open(D + "/commands.toml", "w").write("\n".join(o) + "\n")
print("commands", len(CMD) + 2, "table90", len(T90))

# ------------------------------------------------------------------ mode registers (Tables 20-55)
# (mr, field, hi, lo, default, summary, notes)
F = []


def f(mr, name, hi, lo, default, enc, tab, page, kind="field"):
    F.append((mr, name, hi, lo, default, enc, tab, page, kind))


f(0, "CABI", 0, 0, 0, "0 enable (default), 1 disable", 21, 43)
f(0, "RFU", 2, 1, 0, "reserved 00", 21, 43)
f(0, "RDCRC", 3, 3, 0, "0 disable, 1 enable", 21, 43)
f(0, "WRCRC", 4, 4, 0, "0 disable, 1 enable", 21, 43)
f(0, "SLX2CAT", 5, 5, 0, "0 automatic exit from Sleep to CA training (default), 1 disable", 21, 43)
f(0, "SRSLX2CAT", 6, 6, 0, "0 automatic exit from Self Refresh Sleep to CA training (default), 1 disable", 21, 43)
f(0, "TM", 7, 7, 0, "0 normal, 1 vendor test mode", 21, 43)
f(0, "PAM3", 8, 8, 0, "0 NRZ (default), 1 PAM3 for DQ[9:0] and DQE", 21, 43)
f(0, "SEVERITY", 9, 9, 0, "0 disable, 1 ECC severity reporting on reads", 21, 43)
f(0, "POISON", 10, 10, 0, "0 disable, 1 data poisoning for writes and reads; SEVERITY must be on when POISON is", 21, 43)
f(0, "FD_FLAG", 11, 11, 0, "0 postpone MR10-MR15 updates to the next sleep entry (default), 1 disable postponement", 21, 43)
f(1, "RL", 5, 0, None, "6-bit: 001010B = 10 .. 101111B = 47, others reserved", 22, 44)
f(1, "RFU", 7, 6, 0, "reserved", 22, 44)
f(1, "DQERL", 11, 8, None, "0000B = 0 .. 1100B = 12, others reserved", 22, 44)
f(2, "WL", 4, 0, None, "5-bit: 00110B = 6 .. 11111B = 31, others reserved", 23, 45)
f(2, "RFU", 5, 5, 0, "reserved", 23, 45)
f(2, "WRCRC2ERR", 11, 6, None, "normal range OP[11:7] 01010B = 10 .. 11111B = 31 (OP6 = 0); extended OP[11:6] 010100B = 10, 010110B = 11 .. 111100B = 30, 111110B = 31, 000001B = 32 .. 111111B = 63", 23, 45)
f(3, "RAS", 6, 0, None, "0000100B = 4 .. 1010000B = 80, others reserved; must be >= RU(tRAS / tCK4)", 24, 46)
f(3, "RFU", 11, 7, 0, "reserved", 24, 46)
f(4, "WR", 6, 0, None, "0000100B = 4 .. 1010000B = 80; must be >= RU(tWR / tCK4)", 25, 46)
f(4, "RTPSB", 11, 7, None, "normal OP[11:8] 0100B = 4 .. 1111B = 15 (OP7 = 0); extended OP[11:7] 00100B = 4 .. 10100B = 20", 25, 46)
f(5, "DQ/DQE/RCK Driver Strength", 1, 0, 0, "00 40 ohm auto-calibrated (default), 01 80 ohm, 10/11 vendor specific", 26, 47)
f(5, "DQ/DQE Termination", 3, 2, 0, "00 disable (default), 01 40 ohm, 10 48 ohm, 11 80 ohm", 26, 47)
f(5, "RFU", 4, 4, 0, "reserved", 26, 47)
f(5, "ERR Driver Strength", 5, 5, 0, "0 40 ohm (default), 1 80 ohm", 26, 47)
f(5, "RFU", 6, 6, 0, "reserved", 26, 47)
f(5, "CAL_UPD", 8, 7, 0, "00 enable all (default), 01 disable WCK only (optional), 10 reserved, 11 disable all", 26, 47)
f(5, "SEV2ERR", 9, 9, 0, "0 disable, 1 severity on ERR in NRZ mode with RDCRC, WRCRC, POISON off and SEVERITY on (optional)", 26, 47)
f(5, "DQE_HZ", 10, 10, 0, "0 disable, 1 DQE High-Z (optional; NRZ, CRC/poison off)", 26, 47)
f(5, "DPP_TM", 11, 11, 0, "0 disable, 1 data path protection test mode", 26, 47)
f(6, "PD Offset Leg 1", 3, 0, 0, "signed offset: 0000B = 0, 0001B..0111B = +1..+7, 1000B = -8 .. 1111B = -1", 27, 48)
f(6, "PD Offset Leg 2", 7, 4, 0, "same coding", 27, 48)
f(6, "RFU", 11, 8, 0, "reserved", 27, 48)
f(7, "PU Offset Leg 1", 3, 0, 0, "signed offset as MR6", 28, 49)
f(7, "PU Offset Leg 2", 7, 4, 0, "signed offset as MR6", 28, 49)
f(7, "DQ/DQE Data Termination Offset", 11, 8, 0, "signed offset as MR6", 28, 49)
f(8, "ARFM", 1, 0, 0, "00 default level, 01 level A, 10 level B, 11 level C (optional)", 29, 50)
f(8, "DRFM", 2, 2, 0, "0 disable, 1 enable directed refresh management", 29, 50)
f(8, "BRC", 4, 3, 0, "00 BRC2, 01 BRC3 (optional), 10 BRC4 (optional), 11 reserved", 29, 50)
f(8, "DCC", 6, 5, 0, "00 disable, 01 start, 10 reserved, 11 hold (optional)", 29, 50)
f(8, "TSRange", 7, 7, 0, "0 range 0 (from -40 C), 1 range 1 (from -50 C, optional)", 29, 50)
f(8, "DPP", 8, 8, 0, "0 disabled, 1 data path protection (optional)", 29, 50)
f(8, "Self Refresh", 10, 9, 0, "00 fixed interval (default), 01/10 vendor fixed rates, 11 temperature compensated", 29, 50)
f(8, "Hibernate", 11, 11, 0, "1 = hibernate self refresh sleep at the next SRSE (self-clearing)", 29, 50)
f(9, "RCKMODE", 1, 0, 0, "00 disable, 01 start with read command, 10 start with RCKSTRT, 11 always on", 30, 51)
f(9, "RCK_LS", 2, 2, None, "0 = 0, 1 = 2 half-frequency preamble cycles", 30, 51)
f(9, "RCKEN", 7, 3, None, "00000B = 6 .. 11111B = 37 (RCK enable latency)", 30, 51)
f(9, "RFU", 8, 8, 0, "reserved", 30, 51)
f(9, "RCKSTOP_LAT", 11, 9, None, "000B = 10, 12, 14, 16, 18, 20, 22, 111B = 24", 30, 51)
f(10, "RFU", 11, 0, 0, "reserved", 31, 52)
f(11, "RFU", 11, 0, 0, "reserved", 32, 52)
f(12, "VDD Range", 1, 0, 0, "00 default .. 11 lowest (optional)", 33, 53)
f(12, "VDDQ Range", 3, 2, 0, "00 default .. 11 lowest (optional)", 33, 53)
f(12, "WCK Frequency", 8, 4, 0, "00000B fWCK <= fWCKNRZ (default); 00001B fWCK < 0.5 GHz; code n: (n-1) x 0.5 GHz <= fWCK < n x 0.5 GHz, up to 11000B = 12 GHz", 33, 53)
f(12, "RFU", 9, 9, 0, "reserved", 33, 53)
f(12, "RCKTYPE", 10, 10, 0, "0 single-ended (RCK_c High-Z), 1 differential", 33, 53)
f(12, "RCKLEVEL", 11, 11, 0, "0 full swing (+1/-1), 1 half swing (+1/0), PAM3 only", 33, 53)
f(13, "CA Termination", 2, 0, 0, "000 latched on CA1 at reset exit, 001 48, 010 60, 011 96, 101 80 (optional), 111 disable", 34, 54)
f(13, "CA Termination Offset", 5, 3, 0, "000 0, 001..011 +1..+3, 100..111 -4..-1", 34, 54)
f(13, "WCK Termination", 8, 6, 0, "000 latched on CA2 at reset exit, 001 48, 010 60, 011 96, 100 40, 101 80 (optional), 111 disable", 34, 54)
f(13, "WCK Termination Offset", 11, 9, 0, "000 0, 001..011 +1..+3, 100..111 -4..-1", 34, 54)
f(14, "VREFCA", 6, 0, 47, "linear 0..95: 0.490 x VDDQ + 0.005 x VDDQ x code; default 0101111B = 47 = 0.725 x VDDQ", 35, 55)
f(14, "DFECA", 10, 7, 0, "DFE steps for CA, 1110B +-14, 1111B +-15", 35, 55)
f(14, "Half VREFCA", 11, 11, 0, "0 programmed level, 1 0.5 x VDDQ", 35, 55)
f(15, "CAPAR", 0, 0, 0, "0 disable, 1 enable CA parity", 37, 57)
f(15, "CAPARBLK", 1, 1, 0, "0 disable, 1 CA parity with command blocking (OP0 must be 1)", 37, 57)
f(15, "CSP_FB", 2, 2, 0, "0 disable, 1 CSP feedback (optional)", 37, 57)
f(15, "CAPARBLK_LAT", 5, 3, None, "000 = 0 (implicit), 001 = 1 (optional) .. 111 = 7", 37, 57)
f(15, "CAPARBLK_LAT Control", 6, 6, 0, "0 implicit, 1 explicit CAPARBLK_LAT (optional)", 37, 57)
f(15, "RFU", 7, 7, 0, "reserved", 37, 57)
f(15, "CAPAR2ERR", 11, 8, None, "0000B variable latency (1..15), 0001B = 1 .. 1111B = 15", 37, 57)
f(16, "VREFDL or VREFD2 level", 6, 0, None, "linear 0..127, 0.4389 x VDDQ + code x 1/360 x VDDQ (Table 40)", 38, 58)
f(16, "RFU", 7, 7, 0, "reserved", 38, 58)
f(16, "VREFDL/VREFD2 I/O sub-address", 11, 8, None, "0000..1001 DQ0..DQ9, 1010 DQE, 1100 DQ[7:0]+DQE (NRZ), 1110 common offset, 1111 all", 38, 58)
f(17, "VREFDH level", 6, 0, None, "linear 0..127, 0.6389 x VDDQ + code x 1/360 x VDDQ (Table 40)", 39, 59)
f(17, "RFU", 7, 7, 0, "reserved", 39, 59)
f(17, "VREFDH I/O sub-address", 11, 8, None, "0000..1010 single input, 1110 common offset, 1111 all", 39, 59)
f(18, "DQ/DQE CTLE", 3, 0, 0, "step count, saturating", 41, 62)
f(18, "RFU", 5, 4, 0, "reserved", 41, 62)
f(18, "CTLE RX sub-address", 7, 6, 0, "00 both receivers, 01 upper only (optional), 10 lower only (optional)", 41, 62)
f(18, "CTLE I/O sub-address", 11, 8, None, "0110..1010 DQ6..DQE (0000..0101 DQ0..DQ5), 1111 all", 41, 62)
f(19, "DQ/DQE DFE", 3, 0, 0, "1-tap DFE steps, saturating", 42, 63)
f(19, "RFU", 5, 4, 0, "reserved", 42, 63)
f(19, "DFE RX sub-address", 7, 6, 0, "00 both, 01 upper (optional), 10 lower (optional)", 42, 63)
f(19, "DFE I/O sub-address", 11, 8, None, "DQ0..DQE single, 1111 all", 42, 63)
f(20, "Scramble Code", 7, 0, 0, "8-bit code or one byte of a 32-bit code", 43, 64)
f(20, "RFU", 8, 8, 0, "reserved", 43, 64)
f(20, "Scramble Code Byte Address", 11, 9, 0, "000..011 byte 0..3, 111 all four bytes", 43, 64)
f(21, "DQ/DQE/RCK TX EQ", 3, 0, 0, "TX EQ steps, saturating", 44, 65)
f(21, "RFU", 7, 4, 0, "reserved", 44, 65)
f(21, "TX EQ I/O sub-address", 11, 8, None, "DQ0..DQE, 1011 RCK_t/RCK_c, 1111 all", 44, 65)
f(22, "RFU", 7, 0, 0, "reserved", 45, 65)
f(22, "ECS_LOG_RULES", 8, 8, 0, "0 maintain, 1 overwrite the auto ECS error log", 45, 65)
f(22, "ECS_FLAG_RESET", 9, 9, 0, "1 reset ECS flag (self-clearing)", 45, 65)
f(22, "ECS_RESET", 10, 10, 0, "1 reset auto ECS (self-clearing)", 45, 65)
f(22, "ECS_ON", 11, 11, 0, "0 disable, 1 enable auto ECS", 45, 65)
f(23, "DT_LFSR", 0, 0, 0, "0 data training via Read FIFO, 1 via LFSR", 46, 66)
f(23, "LFSR_TYPE", 1, 1, None, "0 PRBS15, 1 PRBS11", 46, 66)
f(23, "LFSR_CNT_RESET", 2, 2, 0, "1 reset the per-lane error counter (self-clearing)", 46, 66)
f(23, "LFSR_RST_MODE", 3, 3, None, "0 automatic reset after RDWTEC, 1 manual", 46, 66)
f(23, "DT_EYE_MASK", 5, 4, 0, "00 none, 01 upper eye active, 10 lower eye active, 11 reserved", 46, 66)
f(23, "CAOSC", 6, 6, 0, "0 disable, 1 enable CA bus oscillator", 46, 66)
f(23, "LFSR_CNT_MODE", 7, 7, None, "0 one 12-bit counter, 1 two 6-bit counters", 46, 66)
f(23, "FIFO_PTR_RST", 8, 8, 0, "1 reset Read FIFO pointers (self-clearing)", 46, 66)
f(23, "DT_ERR_PATTERN", 11, 9, 0, "000 normal, 001 High-Z, 010 +1, 011 0, 100 -1, 101 clock at CK4 rate, 110 half CK4 rate (optional)", 46, 66)
f(24, "LFSR Seed [9:0]", 9, 0, None, "lower 10 bits of the 15-bit seed", 47, 67)
f(24, "LFSR Sub-Address", 11, 10, None, "00 group 0 (DQ[3:0]), 01 group 1 (DQ[7:4]), 10 group 2 (DQ[9:8], DQE), 11 reserved", 47, 67)
f(25, "LFSR Seed [14:10]", 4, 0, None, "upper 5 bits of the seed (bits [14:11] = 0 for PRBS11)", 48, 67)
f(25, "RFU", 9, 5, 0, "reserved", 48, 67)
f(25, "LFSR Sub-Address", 11, 10, None, "as MR24", 48, 67)
f(26, "LFSR_SHIFT_SEL", 1, 0, None, "00 0, 01 4, 10 8, 11 12 symbols", 49, 68)
f(26, "LFSR_INV", 2, 2, None, "1 invert", 49, 68)
f(26, "DT_LANE_MASK", 3, 3, 0, "1 lane masked", 49, 68)
f(26, "RFU", 7, 4, 0, "reserved", 49, 68)
f(26, "I/O Sub-Address", 11, 8, None, "DQ0..DQ9, 1010 DQE", 49, 68)
f(27, "ERR Pulldown Offset", 3, 0, 0, "signed offset (optional)", 50, 69)
f(27, "ERR Pullup Offset", 7, 4, 0, "signed offset (optional)", 50, 69)
f(27, "RFU", 11, 8, 0, "reserved", 50, 69)
f(28, "RFU", 11, 0, 0, "reserved", 51, 69)
f(29, "DQ Map Mode", 4, 0, 0, "00000 disabled, 10000 DQ0, 10001 DQ1, 11000 DQ8, 11001 DQ9", 52, 69)
f(29, "CMDS", 5, 5, 0, "0 command set A (default), 1 set B (optional)", 52, 69)
f(29, "RFU", 11, 6, 0, "reserved", 52, 69)
f(30, "ECC_TM", 0, 0, 0, "ECC engine test mode", 53, 71)
f(30, "ECC_VEC", 1, 1, None, "0 code word 0, 1 code word 1", 53, 71)
f(30, "ECC_PAR_SEL", 7, 2, None, "00xxxxB none; 010000B..011111B inject on parity bit 0..15", 53, 71)
f(30, "ECC_2CH", 8, 8, None, "0 first pass, 1 second pass ECC engine (optional)", 53, 71)
f(30, "RFU", 11, 9, 0, "reserved", 53, 71)
f(31, "PPR Guard Key", 7, 0, None, "sequence 11001111B, 01110011B, 10111011B, 00111011B", 54, 72)
f(31, "RFU", 10, 8, 0, "reserved", 54, 72)
f(31, "hPPR", 11, 11, 0, "0 disable (default), 1 enable", 54, 72)

PAGES = {21: 42, 22: 43, 23: 44, 24: 45, 25: 46, 26: 47, 27: 49, 28: 50, 29: 51, 30: 53, 31: 54, 32: 54, 33: 55, 34: 56, 35: 57, 37: 59, 38: 60, 39: 61, 41: 65, 42: 66, 43: 67, 44: 67, 45: 68, 46: 69, 47: 70, 48: 70, 49: 71, 50: 72, 51: 72, 52: 73, 53: 74, 54: 75}
F = [(a, b, c, d, e, g, t, PAGES[t], k) for (a, b, c, d, e, g, t, _p, k) in F]
o = ["# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD239F for internal use; the specification itself is not reproduced.",
     "# GENERATED by tools/gddr7/gen_cmd_mr.py - do not edit.", "", "[meta]",
     'source = "JEDEC JESD239F section 4 (p.40-75): Table 20 overview, Tables 21-54 (MR0-MR31), Table 55 defaults"',
     'mrs_format = "MRS command (Table 75): M[5:0] = MR address on CA2 cycle 1 (M5), cycle 2 (M4 M3 M2), cycle 3 (M1 M0); OP[11:0] across cycles 3-7"',
     'mr_count = "64 mode registers MR0..MR63; MR0..MR31 defined, MR32..MR47 RFU, MR48..MR63 vendor specific"',
     'bank_active_writable = "MR5-MR7, MR16-MR21, MR23-MR26 (section 4, p.40); all other registers require all banks idle and tMOD"',
     'fdmr = "MR10..MR15 are frequency dependent mode registers: with MR0 FD_FLAG = 0 (default) a write is held until the next Sleep / Self Refresh Sleep entry; MR12 only changes in sleep mode (p.40-41)"',
     'vendor = "fields marked optional are implemented per vendor (Info Read IRA 2, 3, 43 report support); the model implements them as selectable options"', ""]
for mr, name, hi, lo, dflt, enc, tab, page, kind in F:
    o.append("[[field]]")
    o.append("mr = %d" % mr)
    o.append("name = %s" % q(name))
    o.append("op_hi = %d\nop_lo = %d" % (hi, lo))
    if dflt is not None:
        o.append("default = %d" % dflt)
    else:
        o.append("default = \"none defined\"")
    o.append("encoding = %s" % q(enc))
    o.append("src = %s" % q("JESD239F Table %d (p.%d)" % (tab + 1 if False else tab, page)))
    o.append("")
o.append("# Table 20: register overview")
for mr in range(0, 32):
    o.append("[[register]]\nmr = %d\naddress = \"%02XH\"\nsrc = \"JESD239F Table 20 (p.40-41)\"\n" % (mr, mr))
open(D + "/mode_registers.toml", "w").write("\n".join(o) + "\n")
print("fields", len(F))
