#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Generates docs/ref/lpddr6/commands.toml (JESD209-6 Table 254), docs/ref/lpddr6/mode_registers.toml (Tables 43-253 map and the fields the
# model implements) and crates/lpddr6/src/link_ecc.rs (H-matrix of 7.8.21.7 Appendix B as 272 syndrome columns).
# Usage: python3 tools/lpddr6/gen_tables.py
import json, os

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.normpath(os.path.join(HERE, "..", ".."))
D = json.load(open(os.path.join(HERE, "spec_data.json")))

def fmt(x):
    if isinstance(x, bool): return "true" if x else "false"
    if isinstance(x, (int, float)): return repr(x)
    if isinstance(x, str): return json.dumps(x)
    if isinstance(x, list): return "[" + ", ".join(fmt(i) for i in x) + "]"
    if isinstance(x, dict): return "{ " + ", ".join(f"{k} = {fmt(v)}" for k, v in x.items()) + " }"
    raise TypeError(x)

# ------------------------------------------------------------------ commands (Table 254, p.183-185)
# phases: r1 = (CS, CA0, CA1, CA2, CA3) at the first rising edge, f1 = (CA0..CA3) first falling edge, r2 = (CS, CA0..CA3), f2 = (CA0..CA3).
# H/L literal; names are operands; V = any defined level, X = don't care. CA3 at R1 is PAR when CA parity is on, WS where marked.
CMDS = [
    ("DES", "deselect", ["L", "X", "X", "X", "X"], ["X"] * 4, ["X"] * 5, ["X"] * 4, [2]),
    ("NOP", "no operation, also starts CK sync", ["H", "L", "L", "L", "V/PAR"], ["L", "L", "L", "V"], ["H", "X", "X", "X", "X"], ["X"] * 4, [1, 2, 17]),
    ("PDE", "power-down entry", ["H", "L", "L", "L", "V/PAR"], ["L", "H", "L", "V"], ["H", "X", "X", "X", "X"], ["X"] * 4, [1, 2, 9, 17]),
    ("PDX-NT", "power-down exit (non-target, dynamic write NT-ODT only)", ["H", "V", "X", "X", "X"], ["V", "X", "X", "X"], ["H", "V", "X", "X", "X"], ["V", "X", "X", "X"], [1, 2, 9, 15]),
    ("SRE", "self refresh entry (PD=1 also power-down)", ["H", "L", "L", "L", "V/PAR"], ["L", "L", "H", "PD"], ["H", "X", "X", "X", "X"], ["X"] * 4, [1, 2, 8, 17]),
    ("SRX", "self refresh exit", ["H", "L", "L", "L", "V/PAR"], ["L", "H", "H", "V"], ["H", "X", "X", "X", "X"], ["X"] * 4, [1, 2, 17]),
    ("PRE", "precharge per bank (AB=0) or all banks (AB=1)", ["H", "L", "L", "L", "V/PAR"], ["H", "H", "V", "SC"], ["H", "V", "V", "V", "AB"], ["BA0", "BA1", "BG0", "BG1"], [1, 2, 3, 5, 12, 17]),
    ("REF", "refresh: dual bank (AB=0) or all banks (AB=1); RFM=1 refresh management", ["H", "L", "L", "L", "V/PAR"], ["H", "L", "RFM", "SC"], ["H", "dBG0", "dBG1", "V", "AB"], ["BA0", "BA1", "BG0", "BG1"], [1, 2, 3, 5, 11, 12, 17]),
    ("ACT-1", "activate 1: R15-R11 and bank", ["H", "H", "H", "H", "V/PAR"], ["H", "R15", "R16", "SC"], ["H", "R11", "R12", "R13", "R14"], ["BA0", "BA1", "BG0", "BG1"], [1, 2, 3, 4, 12, 17]),
    ("ACT-2", "activate 2: R10-R0", ["H", "H", "H", "H", "V/PAR"], ["L", "R8", "R9", "R10"], ["H", "R4", "R5", "R6", "R7"], ["R0", "R1", "R2", "R3"], [1, 2, 4, 17]),
    ("WR-S", "write BL24 (32 byte)", ["H", "H", "L", "H", "WS/PAR"], ["C0", "C1", "AP", "SC"], ["H/L", "C2", "C3", "C4", "C5"], ["BA0", "BA1", "BG0", "BG1"], [1, 2, 3, 6, 10, 12, 13, 16, 17, 18]),
    ("WR-L", "write BL48 (64 byte)", ["H", "L", "L", "H", "WS/PAR"], ["L", "C1", "AP", "SC"], ["H/L", "C2", "C3", "C4", "C5"], ["BA0", "BA1", "BG0", "BG1"], [1, 2, 3, 6, 10, 12, 13, 17, 18]),
    ("RD-S", "read BL24", ["H", "H", "H", "L", "WS/PAR"], ["C0", "C1", "AP", "SC"], ["H", "C2", "C3", "C4", "C5"], ["BA0", "BA1", "BG0", "BG1"], [1, 2, 3, 6, 10, 12, 16, 17, 18]),
    ("RD-L", "read BL48", ["H", "L", "H", "L", "WS/PAR"], ["L", "C1", "AP", "SC"], ["H", "C2", "C3", "C4", "C5"], ["BA0", "BA1", "BG0", "BG1"], [1, 2, 3, 6, 10, 12, 17, 18]),
    ("CAS", "WCK2CK sync control (WS, WS_OFF, WSOE)", ["H", "H", "L", "L", "WS"], ["H", "H", "H", "WS_OFF"], ["H", "V", "V", "V", "V/PAR"], ["V"] * 4, [1, 2, 7, 17, 18]),
    ("MRR", "mode register read", ["H", "H", "L", "L", "WS/PAR"], ["L", "H", "H", "SC"], ["H", "MA4", "MA5", "MA6", "MA7"], ["MA0", "MA1", "MA2", "MA3"], [1, 2, 10, 12, 14, 17]),
    ("MPC", "multi purpose command", ["H", "H", "L", "L", "V/PAR"], ["H", "L", "H", "V"], ["H", "OP4", "OP5", "OP6", "OP7"], ["OP0", "OP1", "OP2", "OP3"], [1, 2, 17]),
    ("MRW-1", "mode register write 1 (address; BC=1 broadcast to both sub-channels)", ["H", "H", "L", "L", "V/PAR"], ["L", "L", "H", "BC"], ["H", "MA4", "MA5", "MA6", "MA7"], ["MA0", "MA1", "MA2", "MA3"], [1, 2, 17, 19]),
    ("MRW-2", "mode register write 2 (data)", ["H", "H", "L", "L", "V/PAR"], ["H", "H", "L", "V"], ["H", "OP4", "OP5", "OP6", "OP7"], ["OP0", "OP1", "OP2", "OP3"], [1, 2, 17]),
    ("WFF", "write FIFO", ["H", "H", "L", "L", "WS/PAR"], ["L", "H", "L", "V"], ["H/L", "V", "V", "V", "V"], ["V"] * 4, [1, 2, 10, 13, 17]),
    ("RFF", "read FIFO", ["H", "H", "L", "L", "WS/PAR"], ["H", "L", "L", "V"], ["H", "V", "V", "V", "V"], ["V"] * 4, [1, 2, 10, 17]),
    ("RDC", "read DQ calibration", ["H", "H", "L", "L", "WS/PAR"], ["L", "L", "L", "V"], ["H", "V", "V", "V", "V"], ["V"] * 4, [1, 2, 10, 17]),
    ("RFU", "reserved", ["H", "L", "H", "H", "V/PAR"], ["V"] * 4, ["H", "V", "V", "V", "V"], ["V"] * 4, [1, 2, 17]),
]
NOTES = {
    1: "commands are two clock cycles; CS and CA[3:0] at R1, F1, R2, F2; ACTIVATE and MRW need two commands",
    2: "V = defined level, X = don't care (CK may float)",
    3: "BG[1:0] and BA[1:0] select the bank",
    4: "ACT-1 must be followed by ACT-2; only CAS, WR, RD, PRE (other bank), REF (other bank) may sit between; max gap tAAD is TBD",
    5: "AB high on PRE or REF = all banks",
    6: "AP high = auto precharge",
    7: "CAS is stand-alone, needed for WS always-on / WS_OFF / sync extension",
    8: "PD high on SRE = self refresh with power down",
    9: "CS must obey power-down entry/exit timing",
    10: "WR, RD, MRR, WFF, RFF, RDC carry the WS (WCK2CK sync) operand",
    11: "dBG[1:0] + BA[1:0] select the second bank of a dual-bank refresh",
    12: "SC selects the sub-channel when efficiency mode is on (ACT-1, PRE, REF/RFM, WR, RD, MRR)",
    13: "write: target rank CS high at R1 and R2; non-target CS high at R1, low at R2 (NT-ODT control)",
    14: "some registers of the secondary sub-channel are readable from the primary in efficiency mode",
    15: "PDX-NT is valid only with dynamic write NT-ODT enabled",
    16: "with System Meta Mode on, meta-write/read are told apart by the PAMM segment hit and C[5:2]",
    17: "CA parity: PAR from R1/F1/R2/F2 CA bits when MR2 OP[0]=1 and MR26 OP[2]=1; X becomes V",
    18: "WSOE (MR26 OP[3]): a CAS with WSOE=1 right after a WR/RD extends the WCK sync-off timing",
    19: "BC high on MRW-1 broadcasts the write to both sub-channels",
}
o = []
w = o.append
w("# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD209-6 for internal use; the specification itself is not reproduced.")
w("# @generated by tools/lpddr6/gen_tables.py. Do not edit.")
w("[meta]")
w('source = "JESD209-6 7.1 Table 254 (printed p.183-185)"')
w('phases = "r1 = [CS, CA0, CA1, CA2, CA3] first CK_t rising edge (even edge); f1 = [CA0..CA3] first falling edge; r2 = [CS, CA0..CA3] next rising edge; f2 = [CA0..CA3]"')
w('classes = "R1 CA[2:0] = LLL class A (NOP PDE SRE SRX PRE REF, told apart by F1 CA[2:0]), HHH ACT, HLH WR-S, LLH WR-L, HHL RD-S, LHL RD-L, HLL class B (CAS MRR MPC MRW-1 MRW-2 WFF RFF RDC by F1 CA[2:0]), LHH RFU"')
w("")
for n, d in NOTES.items():
    w(f"[[note]]\nid = {n}\ntext = {json.dumps(d)}\n")
for name, desc, r1, f1, r2, f2, notes in CMDS:
    w("[[command]]")
    w(f"name = {json.dumps(name)}")
    w(f"desc = {json.dumps(desc)}")
    w(f"r1 = {fmt(r1)}")
    w(f"f1 = {fmt(f1)}")
    w(f"r2 = {fmt(r2)}")
    w(f"f2 = {fmt(f2)}")
    w(f"notes = {fmt(notes)}")
    w('src = "JESD209-6 Table 254"')
    w("")
open(os.path.join(ROOT, "docs/ref/lpddr6/commands.toml"), "w").write("\n".join(o) + "\n")

# ------------------------------------------------------------------ mode registers (Table 43 map)
# (mr, access, name, fsp_banked, fields: [(name, hi, lo)], notes)
def F(*a): return list(a)
MRS = [
    (0, "R", "Device info", False, [("Type", 1, 0), ("Eff status", 2, 2), ("Sub-Ch", 3, 3), ("Density per die", 7, 4)], "Table 44/45: type 00B = up to 10667 Mbps; Eff status 1 = static efficiency only; density 0000B 4Gb .. 1000B 64Gb"),
    (1, "R/W", "RL/WL/nWTP/nRTP/nACU; WLS; efficiency", True, [("RL/WL band", 4, 0), ("WLS", 5, 5), ("Eff CTL", 6, 6), ("Eff Latency", 7, 7)], "Table 46-72; default band 0, WL set A, normal"),
    (2, "R", "Support flags", False, [("CA Parity Support", 0, 0), ("System Meta Support", 1, 1), ("sPPR Support", 2, 2)], "Table 74: 0 = supported for CA parity and sPPR, 1 = supported for System Meta"),
    (3, "R/W", "DBI, PDDS", True, [("DBI-RD", 0, 0), ("EDBI-WR", 1, 1), ("PDDS", 7, 5)], "Table 76; PDDS default 110B (RZQ/6)"),
    (4, "R", "Temperature / refresh multiplier", False, [("RM", 4, 0), ("ZQUF", 5, 5), ("ZQ Initiator", 6, 6), ("TUF", 7, 7)], "Table 78; reading MR4 clears TUF"),
    (5, "R", "Manufacturer ID", False, [("ID", 7, 0)], "Table 80"),
    (6, "R", "Revision ID-1", False, [("ID", 7, 0)], "Table 82"),
    (7, "R", "Revision ID-2", False, [("ID", 7, 0)], "Table 84"),
    (8, "R", "Revision ID-3", False, [("ID", 7, 0)], "Table 86"),
    (9, "W", "Vendor specific test", False, [("test", 7, 0)], "Table 88"),
    (10, "W", "RDQS", True, [("RDQS PS", 0, 0), ("RDQS RT", 1, 1), ("RDQS PRE", 4, 2), ("RDQS PST Mode", 5, 5), ("RDQS PST Length", 7, 6)], "Table 90"),
    (11, "W", "DVFS, WCK frequency mode", True, [("DVFSH", 2, 2), ("DVFSB", 3, 3), ("DVFSL", 4, 4), ("DVFSQ", 5, 5), ("WCK FM", 6, 6), ("WCK2DQ OSC FM", 7, 7)], "Table 92"),
    (12, "R/W", "VREF(CA)", True, [("VREF(CA)", 6, 0)], "Table 94; default 1010000B = 50.0 % VDDQ"),
    (13, "R/W", "FSP, VRCG, VRO, thermal offset", False, [("Thermal Offset", 1, 0), ("VRO", 2, 2), ("VRCG", 3, 3), ("FSP-WR", 5, 4), ("FSP-OP", 7, 6)], "Table 97"),
    (14, "R/W", "VREF(DQ)", True, [("VREF(DQ)", 6, 0)], "Table 99; default 1010000B"),
    (15, "R/W", "VREF(CS), OCC", True, [("VREF(CS)", 6, 0), ("OCC", 7, 7)], "Table 102; default 1010000B"),
    (16, "W", "training select", False, [("WCK2CK Leveling", 0, 0), ("RDC DQ mode", 1, 1), ("CBT/CST Select", 5, 4), ("CBT/CST Mode", 6, 6)], "Table 105 (bit positions as printed in Table 43: CBT/CST Mode OP[6], select OP[5:4], WCK2CK leveling OP[2] in the text of 4.1.1); see UNRESOLVED"),
    (17, "R/W", "CS ODT, SoC ODT", True, [("SoC ODT", 2, 0), ("CS ODT", 5, 3)], "Table 107"),
    (18, "R/W", "CK ODT, CA ODT", True, [("CK ODT", 2, 0), ("CA ODT", 5, 3)], "Table 109"),
    (19, "R/W", "DQ ODT, WCK ODT", True, [("DQ ODT", 2, 0), ("WCK ODT", 5, 3)], "Table 111"),
    (20, "R/W", "DQ NT-ODT, DQ write NT-ODT", True, [("DQ NT-ODT", 2, 0), ("DQ WR NT-ODT", 5, 3)], "Table 113"),
    (21, "R", "DVFS requirement", False, [("DVFSH Requirement", 1, 0), ("DVFSB Requirement", 3, 2), ("DVFSL Support", 5, 4)], "Table 115"),
    (22, "W", "WCK mode, RDQS", True, [("RDQS", 1, 0), ("WCK Mode", 3, 2), ("WCK ON CK Mode", 5, 4), ("WCK PST", 7, 6)], "Table 117; MR22 OP[5] selects WCK always-on in the text of 7.3.1.2"),
    (23, "W", "Link ECC/EDC", False, [("Write Link ECC", 0, 0), ("Write Link EDC", 1, 1), ("Read Link ECC/EDC", 2, 2), ("CS ODT in PD", 4, 4)], "Table 354/119"),
    (24, "W", "RFU", False, [], ""),
    (25, "W", "Optimized refresh, PARC, terminations", False, [("CK pair TERM", 0, 0), ("CA inputs TERM", 1, 1), ("PARC", 6, 6), ("Optimized Refresh", 7, 7)], "Table 121"),
    (26, "W", "DCM, CA parity, WSOE, sPPR", False, [("DCM Flip", 0, 0), ("DCM Start/Stop", 1, 1), ("CA Parity", 2, 2), ("WSOE", 3, 3), ("sPPR", 5, 4)], "Table 123"),
    (27, "W", "PASR segment mask", False, [("Segment Mask", 7, 0)], "Table 125"),
    (28, "W", "ZQ", False, [("ZQ Reset", 0, 0), ("ZQ Stop", 1, 1), ("ZQ interval", 2, 2), ("ZQ Mode", 5, 5)], "Table 128"),
    (30, "W", "DQ calibration per-bit control (DQ[11:8])", False, [("DQ[11:8]", 3, 0)], "Table 130"),
    (31, "W", "DQ calibration per-bit control (DQ[7:0])", False, [("DQ[7:0]", 7, 0)], "Table 133"),
    (32, "W", "DQ calibration pattern A", False, [("A", 7, 0)], "Table 136"),
    (33, "W", "DQ calibration pattern B", False, [("B", 7, 0)], "Table 138"),
    (34, "W", "DQ calibration pattern C", False, [("C", 7, 0)], "Table 140"),
    (35, "R", "WCK2DQI oscillator count LSB", False, [("count", 7, 0)], "Table 142"),
    (36, "R", "WCK2DQI oscillator count MSB", False, [("count", 7, 0)], "Table 144"),
    (37, "R/W", "WCK2DQI interval timer", False, [("run time", 7, 0)], "Table 146"),
    (38, "R", "WCK2DQO oscillator count LSB", False, [("count", 7, 0)], "Table 148"),
    (39, "R", "WCK2DQO oscillator count MSB", False, [("count", 7, 0)], "Table 150"),
    (40, "R/W", "WCK2DQO interval timer", False, [("run time", 7, 0)], "Table 152"),
    (41, "R/W", "MBIST / PPR availability / per-pin DFE", False, [("per-pin DFE", 0, 0)], "Table 154"),
    (42, "W", "PPR guard key", False, [("key", 7, 0)], "Table 156/348"),
    (43, "R", "PPR resources BG0/BG1", False, [("resources", 7, 0)], "Table 158"),
    (44, "R", "PPR resources BG2/BG3", False, [("resources", 7, 0)], "Table 160"),
    (45, "W", "DCA", False, [("DCA", 3, 0)], "Table 162"),
    (46, "W", "Read DCA, RDQS toggle, enhanced RDQS", False, [], "Table 164"),
    (47, "R", "Serial ID-1", False, [("ID", 7, 0)], "Table 166"),
    (48, "R", "Serial ID-2", False, [("ID", 7, 0)], "Table 168"),
    (49, "R", "Serial ID-3", False, [("ID", 7, 0)], "Table 170"),
    (50, "R", "Serial ID-4", False, [("ID", 7, 0)], "Table 172"),
    (51, "R", "Serial ID-5", False, [("ID", 7, 0)], "Table 174"),
    (52, "R", "Serial ID-6", False, [("ID", 7, 0)], "Table 176"),
    (53, "R", "Serial ID-7", False, [("ID", 7, 0)], "Table 178"),
    (54, "R", "Serial ID-8", False, [("ID", 7, 0)], "Table 180"),
    (56, "W", "valid 0 or 1", False, [], "Table 43"),
    (60, "W", "valid 0 or 1", False, [], "Table 43"),
    (69, "W", "RFU", False, [], "Table 43"),
    (85, "R/W", "PRAC / alert back-off", False, [("Counter Error Flag", 0, 0), ("Counter Address Report Flag", 1, 1), ("Counter Initialization", 2, 2), ("Counter Initialization Complete", 3, 3), ("Alert Back-Off Flag", 5, 5), ("Alert Verification Support", 6, 6), ("Alert Verification", 7, 7)], "Table 208, 7.8.27"),
    (86, "R/W", "PRAC control", False, [("MRFMaACT / ABO_RFM", 1, 0), ("Adaptive PRAC", 3, 2), ("PRAC Testing Support", 4, 4), ("PRAC Testing Enable", 5, 5), ("PRAC Test Initialization", 6, 6)], "Table 210, 7.8.27"),
    (87, "R", "PRAC row address [7:0]", False, [("row", 7, 0)], "Table 212"),
    (88, "R", "PRAC row address [15:8]", False, [("row", 7, 0)], "Table 214"),
    (89, "R", "PRAC row address [16], bank, bank group", False, [("row16", 0, 0), ("BA", 3, 2), ("BG", 5, 4)], "Table 216"),
    (92, "W", "System meta, loopback", False, [("Loopback", 4, 0), ("Loopback Phase Select", 6, 5), ("System Meta Mode", 7, 7)], "Table 218; note: Table 43 and note 16 of Table 254 use MR92 OP[7] for System Meta Mode"),
    (93, "W", "Enhanced write DBI set 0", False, [("set 0", 7, 0)], "Table 220"),
    (94, "W", "Enhanced write DBI set 1", False, [("set 1", 7, 0)], "Table 222"),
    (95, "W", "PAMM segment enable", False, [("segments", 7, 0)], "Table 224/298"),
    (97, "R", "FMR1 fault status", False, [("PRAC limit exceeded", 0, 0), ("Write link ECC MBE / EDC fault", 1, 1), ("Write link ECC SBE corrected", 2, 2), ("On-die ECC MBE", 3, 3), ("CA parity fault", 5, 5), ("Sum of FMR2", 7, 7)], "Table 227/359/363"),
    (98, "R", "FMR2", False, [], "Table 229/360"),
    (99, "W", "FMR3 fault alert control", False, [], "Table 231/361"),
    (100, "N/A", "FMR4", False, [], "Table 233/362"),
    (111, "R/W", "ECS", False, [], "Table 237/370"),
]
o = []
w = o.append
w("# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD209-6 for internal use; the specification itself is not reproduced.")
w("# @generated by tools/lpddr6/gen_tables.py. Do not edit.")
w("[meta]")
w('source = "JESD209-6 6.1 Table 43 (register map), 6.2 Tables 44-253 (definitions); fields listed are those the model implements"')
w('fsp = "registers marked fsp_banked = true have three physical copies (set points 0, 1, 2): MRW writes the copy selected by MR13 OP[5:4] (FSP-WR), the device operates from the copy selected by MR13 OP[7:6] (FSP-OP)"')
w("")
for mr, acc, name, fsp, fields, note in MRS:
    w("[[mr]]")
    w(f"mr = {mr}")
    w(f"ma = {mr}")
    w(f"access = {json.dumps(acc)}")
    w(f"name = {json.dumps(name)}")
    w(f"fsp_banked = {fmt(fsp)}")
    w("fields = [" + ", ".join(f'{{ name = {json.dumps(n)}, hi = {h}, lo = {l} }}' for n, h, l in fields) + "]")
    if note: w(f"note = {json.dumps(note)}")
    w("")
w("unresolved = [")
for u in [
    "Table 43 prints MR17 'CS ODT / SOC ODT' and MR2 'System Meta Mode Support'/'CA Parity Support' OP positions in a garbled multi-row layout; the per-register Definition tables (Tables 73-74 etc.) were used.",
    "MR16: Table 43 prints CBT/CST Mode OP[6], CBT/CST Select OP[5:4], RDC DQ mode OP[3], WCK2CK Leveling OP[2]; 4.1.1 step 8 says WCK2CK leveling is enabled when MR16 OP[2] is high; the model uses OP[2] for leveling, OP[3] for RDC DQ mode, OP[6] for CBT/CST enable and OP[5:4] for the selection.",
    "MR22 WCK ON CK Mode position and the always-on bit: Table 43 prints WCK Mode OP[3:2]; 7.3.1.2 says MR22 OP[5] selects WCK always on. Both are recorded as printed.",
    "VRCG is MR13 OP[3] in Table 43/97 and MR16 OP[6] in the text of 7.8.9 and 7.8.10.",
    "MR92 OP[7] is System Meta Mode in Table 43 and Table 254 note 16; Table 217 describes a combined loopback/meta register.",
    "No MR default values are stated centrally (Table 16 is TBD); defaults are the '(default)' entries of the definition tables.",
    "Registers MR55, MR57-59, MR61-68, MR76-77, MR90-91, MR96, MR101-110, MR112-126 are RFU or Do-Not-Use in Table 43 or have definitions the model does not implement (ECS MR109-117, MBIST, per-pin DFE MR70-75, pre-emphasis MR78-84, loopback).",
]:
    w("  " + json.dumps(u) + ",")
w("]")
open(os.path.join(ROOT, "docs/ref/lpddr6/mode_registers.toml"), "w").write("\n".join(o) + "\n")

# ------------------------------------------------------------------ link ECC H-matrix: syndrome of each of the 272 data/meta columns
H = D["hmatrix"]
cols = [0] * 272
for k, terms in H.items():
    for kind, idx in terms:
        c = idx if kind == "D" else 256 + idx
        cols[c] |= 1 << int(k)
assert all(cols) and len(set(cols)) == 272
rs = ["// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.",
      "// @generated by tools/lpddr6/gen_tables.py from tools/lpddr6/spec_data.json (JESD209-6 7.8.21.7 Appendix B H-matrix). Do not edit.",
      "//! Selectable Link ECC/EDC H-matrix (272 data+meta columns, 16 check bits).",
      "",
      "/// Syndrome (check-bit mask CB15..CB0) contributed by data bit D0..D255 (index 0..255) and system meta bit M0..M15 (index 256..271).",
      "pub static COLS: [u16; 272] = ["]
for i in range(0, 272, 8):
    rs.append("    " + ", ".join(f"0x{c:04x}" for c in cols[i:i + 8]) + ",")
rs.append("];")
open(os.path.join(ROOT, "crates/lpddr6/src/link_ecc_table.rs"), "w").write("\n".join(rs) + "\n")
print("commands", len(CMDS), "mrs", len(MRS))
