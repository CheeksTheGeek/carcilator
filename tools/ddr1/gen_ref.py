#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generates docs/ref/ddr1/{timing,speed_bins,commands,mode_registers}.toml from JESD79F (numbers transcribed inline from the tables named
in each `src`; the specification text is kept outside the repository, /mnt/ssd/carc-models-specs/ddr1).

Usage: python3 tools/ddr1/gen_ref.py [docs/ref/ddr1]
Citation convention: `JESD79F <table or figure> (p.<printed page>)`.
"""
import json
import os
import sys

OUT = sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "docs", "ref", "ddr1")
GR = ["DDR200", "DDR266", "DDR333", "DDR400"]
TA = "JESD79F Table 11 Part A (pp.50-51)"   # DDR333, DDR266, DDR200
TB = "JESD79F Table 11 Part B (p.52)"       # DDR400
T12 = "JESD79F Table 12 (p.53)"
HDR = "# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD79F for internal use; the specification itself is not reproduced.\n"


def fmt(x):
    if isinstance(x, bool):
        return "true" if x else "false"
    if isinstance(x, (int, float)):
        return repr(x)
    if isinstance(x, str):
        return json.dumps(x)
    if isinstance(x, list):
        return "[" + ", ".join(fmt(i) for i in x) + "]"
    if isinstance(x, dict):
        return "{ " + ", ".join(f"{k} = {fmt(i)}" for k, i in x.items()) + " }"
    raise TypeError(x)


rows = []


def P(name, desc, group, unit, mn, mx, notes=(), src=None, **extra):
    """mn / mx: 4 values (DDR200, 266, 333, 400) or one value for all; None = printed dash; a str = expression."""
    for gi, g in enumerate(GR):
        r = {"name": name, "desc": desc, "group": group, "grade": g}
        r.update(extra)
        for key, v in (("min", mn), ("max", mx)):
            c = v[gi] if isinstance(v, list) else v
            if c is None:
                continue
            r[key] = {"expr": c} if isinstance(c, str) else {"value": c}
        r["unit"] = unit
        r["notes"] = list(notes)
        r["src"] = src or (TB if gi == 3 else TA)
        rows.append(r)


# ---- clock (the tCK matrix per CL is in speed_bins.toml)
P("tCH", "CK high-level width", "clock", "tCK", 0.45, 0.55)
P("tCL", "CK low-level width", "clock", "tCK", 0.45, 0.55)
P("tCKMAX", "Clock cycle time maximum (every CL)", "clock", "ps", None, 12000, [30])
# ---- write data / strobe (DQS is single-ended in DDR1: no DQS#)
P("tDQSS", "Write command to first DQS latching transition", "strobe", "tCK", [0.75, 0.75, 0.75, 0.72], 1.25)
P("tDQSH", "DQS input high pulse width", "strobe", "tCK", 0.35, None)
P("tDQSL", "DQS input low pulse width", "strobe", "tCK", 0.35, None)
P("tDSS", "DQS falling edge to CK setup time", "strobe", "tCK", 0.2, None)
P("tDSH", "DQS falling edge hold time from CK", "strobe", "tCK", 0.2, None)
P("tWPRES", "Write preamble setup time", "strobe", "ps", 0, None, [17])
P("tWPST", "Write postamble", "strobe", "tCK", 0.4, 0.6, [16])
P("tWPRE", "Write preamble (DDR400: max(0.25 tCK, 1.5 ns))", "strobe", "tCK", 0.25, None)
P("tIS(base)", "Address and control input setup time (fast slew rate)", "ca", "ps", [1100, 900, 750, 600], None, ["i", 19, 21, 22, 23])
P("tIH(base)", "Address and control input hold time (fast slew rate)", "ca", "ps", [1100, 900, 750, 600], None, ["i", 19, 21, 22, 23])
P("tIPW", "Control and address input pulse width (for each input)", "ca", "ps", [2500, 2200, 2200, 2200], None, [22])
P("tDS(base)", "DQ and DM input setup time", "data", "ps", [600, 500, 450, 400], None, ["j", "k", 31])
P("tDH(base)", "DQ and DM input hold time", "data", "ps", [600, 500, 450, 400], None, ["j", "k", 31])
P("tDIPW", "DQ and DM input pulse width (for each input)", "data", "ps", [2000, 1750, 1750, 1750], None, [22])
# ---- device outputs (produced, never checked)
P("tAC", "DQ output access time from CK/CK#", "output", "ps", [-800, -750, -700, -700], [800, 750, 700, 700])
P("tDQSCK", "DQS output access time from CK/CK# (DDR333B: +-0.7 ns per Table 12)", "output", "ps", [-800, -750, -700, -600], [800, 750, 700, 600])
P("tHZ", "DQ and DQS high-impedance time from CK/CK#", "output", "ps", None, [800, 750, 700, 700], [15])
P("tLZ", "DQ and DQS low-impedance time from CK/CK#", "output", "ps", [-800, -750, -700, -700], [800, 750, 700, 700], [15])
P("tDQSQ", "DQS-DQ skew (TSOP package)", "output", "ps", None, [600, 500, 450, 400], [26])
P("tQHS", "Data hold skew factor (TSOP package)", "output", "ps", None, [1000, 750, 550, 500], [25])
P("tRPRE", "Read preamble (CL = 2, 2.5, 3)", "output", "tCK", 0.9, 1.1, [28, 33])
P("tRPST", "Read postamble", "output", "tCK", 0.4, 0.6, [33])
# ---- bank / refresh / self refresh
P("tWTR", "Internal write to read command delay", "bank", "nCK", [1, 1, 1, 2], None)
P("tXSRD", "Exit self refresh to READ command", "sr", "nCK", 200, None)
P("tMRD", "MODE REGISTER SET command cycle time", "mrs", "nCK", 2, None)
P("tDLLK", "Clocks after the DLL reset before any executable command", "mrs", "nCK", 200, None, [], src="JESD79F Functional Description, Initialization and Extended Mode Register (pp.7, 11)")
P("tXP", "Power-down exit: executable command one clock after CKE high", "pd", "nCK", 1, None, [], src="JESD79F Functional Description, Power-Down (p.44)")
P("tDAL", "Auto precharge write recovery + precharge time = (tWR / tCK) + (tRP / tCK)", "bank", "nCK", "tWR + tRP", None, [27])
# tXSNR / tRFC / tREFI per density (Table 11)
RFC = {  # (grade) -> (64Mb..512Mb, 1Gb) ns
    "DDR200": (80, 120), "DDR266": (75, 120), "DDR333": (72, 120), "DDR400": (70, 120)}
XSNR = {"DDR200": (80, 130), "DDR266": (75, 127.5), "DDR333": (75, 126), "DDR400": (75, 126)}
for g in GR:
    for dens in (128, 256, 512, 1024):
        big = dens == 1024
        src = TB if g == "DDR400" else TA
        rows.append({"name": "tRFC(min)", "desc": "Auto refresh to active / auto refresh command period", "group": "refresh", "grade": g, "density": f"{dens}Mb",
                     "min": {"value": RFC[g][1 if big else 0]}, "unit": "ns", "notes": [], "src": src})
        rows.append({"name": "tXSNR", "desc": "Exit self refresh to non-READ command", "group": "sr", "grade": g, "density": f"{dens}Mb",
                     "min": {"value": XSNR[g][1 if big else 0]}, "unit": "ns", "notes": [29], "src": src})
        rows.append({"name": "tREFI", "desc": "Average periodic refresh interval", "group": "refresh", "grade": g, "density": f"{dens}Mb",
                     "max": {"value": 15.6 if dens <= 128 else 7.8}, "unit": "us", "notes": [18, 31], "src": src})
# ---- initialization waits (Functional Description, Initialization, p.7)
for g in GR:
    rows.append({"name": "tINIT_CK", "desc": "Minimum time of stable power and clock before the NOP and CKE high", "group": "init", "grade": g, "min": {"value": 200}, "unit": "us",
                 "notes": [], "src": "JESD79F Functional Description, Initialization (p.7)"})


def write_timing():
    un = [
        "Table 11 is split in Part A (DDR333 / DDR266 / DDR200) and Part B (DDR400A / B / C) with the per-bin variations in Table 12; the AC column per grade is read here, the bin fields (tRCD, tRP, tRC, tRAS, tRRD, tWR, tCK per CL) live in speed_bins.toml.",
        "tREFI prints the unit 'ms' in the extracted table; the values 15.6 and 7.8 are microseconds (64 ms / 8192 rows).",
        "tIS / tIH / tDS / tDH are the base values at the reference slew rate (the 'fast slew rate' rows for tIS / tIH); the derating Tables 13-19 are not modelled (ideal step, defined here).",
        "tDAL is printed '----' (note 27): the model uses (tWR / tCK) + (tRP / tCK), each rounded up, as the formula row tDAL.",
        "tRAP ('tRCD or tRASmin') is an auto-precharge start constraint: the model resolves it as the lower alternative tRCD for the column command and starts the internal precharge no earlier than tRAS(min) (defined here).",
        "tWPRE is 0.25 tCK for DDR200 - DDR333 and max(0.25 tCK, 1.5 ns) for DDR400; the 1.5 ns branch is not modelled for fast clocks (0.25 tCK at DDR400 5 ns = 1.25 ns < 1.5 ns: the larger value is used, defined here).",
        "tXP is not a Table 11 row: the power-down text (p.44) says a valid executable command may be applied one clock cycle after CKE is registered high.",
        "tCKE is not specified in JESD79F; no minimum CKE pulse width rule exists for DDR1.",
        "tRFC and tXSNR print '64Mb, 512Mb' and '1Gb' rows: the first value is used for 128 / 256 / 512 Mb. 64 Mb is not a catalogued density here.",
        "tREFI 15.6 us applies to 64 / 128 Mb, 7.8 us to 256 Mb - 1 Gb (note 18); the maximum interval between auto refresh commands is 9 x tREFI (eight postponed, note 18).",
        "The CL = 1.5 and 3 (DDR200 - DDR333) optional CAS latencies and the tRPRES setup of CL = 1.5 are 'optional' in Table 11: accepted as optional cells in speed_bins.toml.",
    ]
    with open(os.path.join(OUT, "timing.toml"), "w") as f:
        f.write(HDR)
        f.write("unresolved = [\n" + "".join(f"  {json.dumps(u)},\n" for u in un) + "]\n\n")
        f.write('[meta]\nsource = "JEDEC JESD79F (2008): Table 11 (Parts A and B), Table 12, Functional Description"\n')
        f.write("grades = " + fmt(GR) + "\n")
        f.write('row_schema = "one [[param]] per (name, grade, variant); keys: name, desc, group, grade, [density], min, max, unit, notes, src"\n')
        f.write('absent_min_max = "a missing min or max key means the cell printed a dash (no limit / not specified)"\n\n')
        for r in rows:
            f.write("[[param]]\n")
            for k, v in r.items():
                f.write(f"{k} = {fmt(v)}\n")
            f.write("\n")


# ---------------------------------------------------------------- speed bins: Table 11 columns + Table 12 variations
# name, grade, "CL-tRCD-tRP" label, tRCD, tRP, tRC, tRAS, tRAS max (ns), tRRD, tWR (ns*1000), then {CL x2: (tCK min ps, tCK max ps) or None = N/A, optional flag}
BINS = [
    ("DDR200", 0, "2-2-2", 20000, 20000, 70000, 50000, 120000000, 15000, 15000, {4: (10000, 12000, False), 5: (10000, 12000, False), 3: (10000, 12000, True), 6: (10000, 12000, True)}),
    ("DDR200B", 0, "2-2-2", 20000, 20000, 70000, 50000, 120000000, 20000, 20000, {4: (10000, 12000, False), 5: (10000, 12000, False), 3: (10000, 12000, True), 6: (10000, 12000, True)}),
    ("DDR266A", 1, "2-2-2", 20000, 20000, 65000, 45000, 120000000, 15000, 15000, {4: (7500, 12000, False), 5: (7500, 12000, False), 3: (7500, 12000, True), 6: (7500, 12000, True)}),
    ("DDR266B", 1, "2.5-2-2", 20000, 20000, 65000, 45000, 120000000, 15000, 15000, {4: (10000, 12000, False), 5: (7500, 12000, False), 3: (10000, 12000, True), 6: (7500, 12000, True)}),
    ("DDR333B", 2, "2.5-2-2", 18000, 18000, 60000, 42000, 70000000, 12000, 15000, {4: (7500, 12000, False), 5: (6000, 12000, False), 3: (7500, 12000, True), 6: (6000, 12000, True)}),
    ("DDR400A", 3, "2.5-3-3", 15000, 15000, 55000, 40000, 70000000, 10000, 15000, {4: (7500, 12000, False), 5: (5000, 12000, False), 6: (5000, 7500, False)}),
    ("DDR400B", 3, "3-3-3", 15000, 15000, 55000, 40000, 70000000, 10000, 15000, {4: (7500, 12000, False), 5: (6000, 12000, False), 6: (5000, 7500, False)}),
    ("DDR400C", 3, "3-4-4", 18000, 18000, 60000, 40000, 70000000, 10000, 15000, {4: (7500, 12000, False), 5: (6000, 12000, False), 6: (5000, 7500, False)}),
]


def write_bins():
    with open(os.path.join(OUT, "speed_bins.toml"), "w") as f:
        f.write(HDR)
        un = [
            "Bin fields: DDR333 / DDR266 / DDR200 columns of Table 11 Part A with the A / B variations of Table 12 (tCK per CL, tRRD, tWR); DDR400A / B / C columns of Part B. The DDR266A / DDR266B tRCD, tRP, tRC, tRAS are the DDR266 column.",
            "tCK is printed per CL: DDR400 CL = 3: 5 - 7.5 ns, CL = 2.5: 5 (A) or 6 (B, C) - 12 ns, CL = 2: 7.5 - 12 ns; DDR333B CL = 2.5: 6 - 12, CL = 2: 7.5 - 12; DDR266A 2.5 / 2: 7.5 - 12; DDR266B 2.5: 7.5 - 12, 2: 10 - 12; DDR200 2.5 / 2: 10 - 12.",
            "CL = 3 for DDR200 - DDR333 and CL = 1.5 are optional (Figure 4): CL = 3 is recorded as an optional cell with the tCK of CL = 2.5 (defined here); CL = 1.5 is not catalogued.",
            "tRAS max is 70 us for DDR333B and DDR400 and 120 us for DDR266 and DDR200 (Table 11).",
            "The DDR400A table header reads '2.5-3-3', DDR400B '3-3-3', DDR400C '3-4-4' (CL - tRCD - tRP); the DDR266 / DDR200 names carry no timing triple in the standard: DDR266A is a CL = 2 sort, DDR266B a CL = 2.5 sort (Table 12).",
            "DDR200 CL = 2 and 2.5 both print 10 ns minimum (Table 12); DDR200B adds tRRD 20 ns and tWR 20 ns.",
        ]
        f.write("unresolved = [\n" + "".join(f"  {json.dumps(u)},\n" for u in un) + "]\n\n")
        f.write('[meta]\nsource = "JESD79F Table 11 (Parts A, B) and Table 12"\n')
        f.write("bins_present = " + fmt([b[0] for b in BINS]) + "\n\n")
        for name, g, cl, trcd, trp, trc, tras, tmax, trrd, twr, cls in BINS:
            f.write(f'[[bin]]\nname = "{name}"\ngrade = "{GR[g]}"\ncl_trcd_trp = "{cl}"\ntRCD_ps = {trcd}\ntRP_ps = {trp}\ntRC_ps = {trc}\ntRAS_ps = {tras}\n')
            f.write(f'tRAS_max_ps = {tmax}\ntRRD_ps = {trrd}\ntWR_ps = {twr}\nsrc = "{TB if g == 3 else TA}; {T12}"\n\n')
            for c2, (lo, hi, opt) in cls.items():
                f.write(f'[[cl_cell]]\nbin = "{name}"\ncl_x2 = {c2}\ntck_min_ps = {lo}\ntck_max_ps = {hi}\noptional = {"true" if opt else "false"}\n\n')


CMDS = [
    ("MRS", "MODE REGISTER SET", "H", "H", "L", "L", "L", "L", "BA", "OP", "OP"),
    ("REF", "AUTO REFRESH", "H", "H", "L", "L", "L", "H", "V", "V", "V"),
    ("SRE", "SELF REFRESH entry", "H", "L", "L", "L", "L", "H", "V", "V", "V"),
    ("SRX", "SELF REFRESH exit (DES form)", "L", "H", "H", "X", "X", "X", "V", "V", "V"),
    ("SRX", "SELF REFRESH exit (NOP form)", "L", "H", "L", "H", "H", "H", "V", "V", "V"),
    ("PRE", "PRECHARGE single bank", "H", "H", "L", "L", "H", "L", "BA", "V", "L"),
    ("PREA", "PRECHARGE all banks", "H", "H", "L", "L", "H", "L", "V", "V", "H"),
    ("ACT", "ACTIVE", "H", "H", "L", "L", "H", "H", "BA", "RA", "RA"),
    ("WR", "WRITE", "H", "H", "L", "H", "L", "L", "BA", "CA", "L"),
    ("WRA", "WRITE with auto precharge", "H", "H", "L", "H", "L", "L", "BA", "CA", "H"),
    ("RD", "READ", "H", "H", "L", "H", "L", "H", "BA", "CA", "L"),
    ("RDA", "READ with auto precharge", "H", "H", "L", "H", "L", "H", "BA", "CA", "H"),
    ("BST", "BURST TERMINATE", "H", "H", "L", "H", "H", "L", "V", "V", "V"),
    ("NOP", "NO OPERATION", "H", "X", "L", "H", "H", "H", "V", "V", "V"),
    ("DES", "DESELECT", "H", "X", "H", "X", "X", "X", "V", "V", "V"),
    ("PDE", "POWER-DOWN entry (DES form)", "H", "L", "H", "X", "X", "X", "V", "V", "V"),
    ("PDE", "POWER-DOWN entry (NOP form)", "H", "L", "L", "H", "H", "H", "V", "V", "V"),
    ("PDX", "POWER-DOWN exit (DES form)", "L", "H", "H", "X", "X", "X", "V", "V", "V"),
    ("PDX", "POWER-DOWN exit (NOP form)", "L", "H", "L", "H", "H", "H", "V", "V", "V"),
]


def write_cmds():
    with open(os.path.join(OUT, "commands.toml"), "w") as f:
        f.write(HDR)
        f.write("#\n# DDR SDRAM command truth table (JESD79F Table 1, p.15) and CKE truth table (Table 2, p.16).\n")
        f.write('unresolved = [\n  "BURST TERMINATE (RAS# H, CAS# H, WE# L) applies only to read bursts with auto precharge disabled (Table 1 note 8) and to the most recent READ regardless of bank (Table 3 note 9).",\n  "Table 1 / 2 print the two registered forms of SRX / PDE / PDX as stacked rows; each is recorded as its own row.",\n]\n\n')
        f.write('[meta]\nsource = "JESD79F Table 1, Table 2"\n\n')
        for a, n, cp, c, cs, ras, cas, we, ba, ao, a10 in CMDS:
            f.write(f'[[command]]\nabbr = "{a}"\nname = "{n}"\ncke_prev = "{cp}"\ncke = "{c}"\ncs = "{cs}"\nras = "{ras}"\ncas = "{cas}"\nwe = "{we}"\nba = "{ba}"\na_other = "{ao}"\na10 = "{a10}"\nsrc = "JESD79F Table 1 (p.15)"\n\n')
        for st, pv, cu, cm, ac in (("Power-Down", "L", "L", "X", "Maintain power-down"), ("Power-Down", "L", "H", "DESELECT or NOP", "Exit power-down"),
                                   ("Self Refresh", "L", "L", "X", "Maintain self refresh"), ("Self Refresh", "L", "H", "DESELECT or NOP", "Exit self refresh"),
                                   ("All Banks Idle", "H", "L", "DESELECT or NOP", "Precharge power-down entry"),
                                   ("Bank(s) Active", "H", "L", "DESELECT or NOP", "Active power-down entry"),
                                   ("All Banks Idle", "H", "L", "AUTO REFRESH", "Self refresh entry")):
            f.write(f'[[cke_row]]\nstate = "{st}"\nprev = "{pv}"\ncur = "{cu}"\ncommand = "{cm}"\naction = "{ac}"\n\n')


MRS = [
    ("MR", "00", "JESD79F Figure 4 (p.8)", [
        ("BL", ["A2", "A1", "A0"], {"001": "2", "010": "4", "011": "8"}),
        ("BT", ["A3"], {"0": "sequential", "1": "interleave"}),
        ("CL", ["A6", "A5", "A4"], {"010": "2", "011": "3", "101": "1.5", "110": "2.5"}),
        ("OPMODE", ["A8", "A7"], {"00": "normal operation", "10": "normal operation, DLL reset", "01": "vendor specific"}),
    ]),
    ("EMR", "01", "JESD79F Figure 6 (p.11)", [
        ("DLL", ["A0"], {"0": "enable", "1": "disable"}),
        ("DS", ["A1"], {"0": "normal", "1": "weak (optional)"}),
    ]),
]


def write_mrs():
    with open(os.path.join(OUT, "mode_registers.toml"), "w") as f:
        f.write(HDR)
        un = [
            "BA1:BA0 = 00 selects the Mode Register and 01 the Extended Mode Register; 1x is reserved (Figures 4, 6). Every address bit not listed must be 0 (A2 of the EMR 'for compatibility with early DDR devices').",
            "MR CL codes: 010 = 2, 110 = 2.5 for every grade; 011 = 3 is optional for DDR200 - DDR333 and the DDR400 standard latency; 101 = 1.5 is optional (not catalogued); 000, 001, 100 and 111 are reserved.",
            "The mode register has no defined power-up value; it must be written during initialization. A DLL reset (A8 = 1) must be followed by a MODE REGISTER SET with A8 = 0.",
            "A8 A7 = 01 is vendor specific (test): the model treats it as reserved (defined here).",
        ]
        f.write("unresolved = [\n" + "".join(f"  {json.dumps(u)},\n" for u in un) + "]\n\n")
        f.write('[meta]\nsource = "JESD79F Figures 4 and 6"\nmr_select = { MR = "00", EMR = "01" }\n\n')
        for nm, ba, src, fields in MRS:
            f.write(f'[[mr]]\nname = "{nm}"\nba = "0{ba}"\nsrc = "{src}"\n\n')
            for fn, bits, codes in fields:
                f.write(f"[[mr.field]]\nname = \"{fn}\"\nbits = {fmt(bits)}\ncodes = {fmt(codes)}\n\n")


os.makedirs(OUT, exist_ok=True)
write_timing()
write_bins()
write_cmds()
write_mrs()
print("wrote", OUT, len(rows), "timing rows")
