#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generates docs/ref/ddr2/{timing,speed_bins,commands,mode_registers}.toml from JESD79-2F (numbers transcribed inline from the
tables named in each `src`; the specification text is kept outside the repository, /mnt/ssd/carc-models-specs/ddr2).

Usage: python3 tools/ddr2/gen_ref.py [docs/ref/ddr2]
Citation convention: `JESD79-2F <section> Table <n> (p.<printed page>)`.
"""
import json
import os
import sys

OUT = sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "docs", "ref", "ddr2")
GR = ["DDR2-400", "DDR2-533", "DDR2-667", "DDR2-800"]
T42 = "JESD79-2F 6 Table 42 (pp.79-80)"      # DDR2-400 / 533
T43 = "JESD79-2F 6 Table 43 (pp.81-82)"      # DDR2-667 / 800
T40 = "JESD79-2F 6 Table 40 (p.78)"
HDR = "# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD79-2F for internal use; the specification itself is not reproduced.\n"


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
    """mn / mx: 4 values (one per grade) or one value for all; None = printed dash; a str = expression; (nck, ns) pair = max()."""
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
        r["src"] = src or (T42 if gi < 2 else T43)
        rows.append(r)


# ---- clock (Table 42: tCK absolute, DDR2-400/533; Table 43: tCK(avg), DDR2-667/800)
P("tCK", "Clock cycle time (DDR2-400/533: absolute; DDR2-667/800: tCK(avg))", "clock", "ps", [5000, 3750, 3000, 2500], 8000, [15, 35, 36])
P("tCH", "CK HIGH pulse width (DDR2-667/800: tCH(avg))", "clock", "tCK", [0.45, 0.45, 0.48, 0.48], [0.55, 0.55, 0.52, 0.52])
P("tCL", "CK LOW pulse width (DDR2-667/800: tCL(avg))", "clock", "tCK", [0.45, 0.45, 0.48, 0.48], [0.55, 0.55, 0.52, 0.52])
# jitter, Table in section 6 specific note 35 (p.103)
P("tJIT(per)", "Clock period jitter (DDR2-667/800 only; 400/533 bound tCK absolutely)", "clock", "ps", [None, None, -125, -100], [None, None, 125, 100], [35], src="JESD79-2F 6 Specific Note 35 table (p.102)")
P("tJIT(cc)", "Cycle to cycle clock period jitter (DDR2-667/800 only)", "clock", "ps", [None, None, -250, -200], [None, None, 250, 200], [35], src="JESD79-2F 6 Specific Note 35 table (p.102)")
# ---- write data / strobe
P("tDQSS", "DQS latching rising transition to associated clock edge", "strobe", "tCK", -0.25, 0.25, [30])
P("tDSS", "DQS falling edge to CK setup time", "strobe", "tCK", 0.2, None, [30])
P("tDSH", "DQS falling edge hold time from CK", "strobe", "tCK", 0.2, None, [30])
P("tDQSH", "DQS input HIGH pulse width", "strobe", "tCK", 0.35, None)
P("tDQSL", "DQS input LOW pulse width", "strobe", "tCK", 0.35, None)
P("tWPRE", "Write preamble", "strobe", "tCK", 0.35, None)
P("tWPST", "Write postamble", "strobe", "tCK", 0.4, 0.6, [10])
P("tIS(base)", "Address and control input setup time (reference slew rate)", "ca", "ps", [350, 250, 200, 175], None, [5, 7, 9, 22])
P("tIH(base)", "Address and control input hold time (reference slew rate)", "ca", "ps", [475, 375, 275, 250], None, [5, 7, 9, 23])
P("tIPW", "Control and address input pulse width for each input", "ca", "tCK", 0.6, None)
P("tDS(base)", "DQ and DM input setup time (differential strobe, reference slew rate)", "data", "ps", [150, 100, 100, 50], None, [6, 7, 8, 20, 28])
P("tDH(base)", "DQ and DM input hold time (differential strobe, reference slew rate)", "data", "ps", [275, 225, 175, 125], None, [6, 7, 8, 21, 28])
P("tDS1(base)", "DQ and DM input setup time (single-ended strobe; only DDR2-400/533 list it)", "data", "ps", [25, -25, None, None], None, [6, 7, 8, 25])
P("tDH1(base)", "DQ and DM input hold time (single-ended strobe; only DDR2-400/533 list it)", "data", "ps", [25, -25, None, None], None, [6, 7, 8, 26])
P("tDIPW", "DQ and DM input pulse width for each input", "data", "tCK", 0.35, None)
# ---- device output timings (produced, never checked)
P("tAC", "DQ output access time from CK/CK#", "output", "ps", [-600, -500, -450, -400], [600, 500, 450, 400])
P("tDQSCK", "DQS output access time from CK/CK#", "output", "ps", [-500, -450, -400, -350], [500, 450, 400, 350])
P("tDQSQ", "DQS-DQ skew", "output", "ps", None, [350, 300, 240, 200], [13])
P("tQHS", "DQ hold skew factor", "output", "ps", None, [450, 400, 340, 300], [12, 38])
P("tRPRE", "Read preamble", "output", "tCK", 0.9, 1.1, [19])
P("tRPST", "Read postamble", "output", "tCK", 0.4, 0.6, [19])
P("tHZ", "Data-out high-impedance time from CK/CK#", "output", "ps", None, "tAC(max)", [18])
P("tLZ(DQS)", "DQS low-impedance time from CK/CK#", "output", "ps", "tAC(min)", "tAC(max)", [18])
P("tLZ(DQ)", "DQ low-impedance time from CK/CK#", "output", "ps", "2 x tAC(min)", "tAC(max)", [18])
# ---- bank timing
P("tRRD", "Activate to activate command period", "bank", "ns", 7.5, None, [4], page="1K")
P("tRRD", "Activate to activate command period", "bank", "ns", 10, None, [4], page="2K")
P("tFAW", "Four activate window", "bank", "ns", [37.5, 37.5, 37.5, 35], None, [], page="1K")
for gi, v in enumerate([50, 50, 50, 45]):
    r = {"name": "tFAW", "desc": "Four activate window", "group": "bank", "grade": GR[gi], "page": "2K", "min": {"value": v}, "unit": "ns", "notes": [], "src": T42 if gi < 2 else T43}
    rows.append(r)
P("tCCD", "CAS to CAS command delay", "bank", "nCK", 2, None)
P("tWR", "Write recovery time", "bank", "ns", 15, None)
P("tDAL", "Auto precharge write recovery + precharge time", "bank", "nCK", "WR + tnRP", None, [14, 33])
P("tWTR", "Internal write to read command delay", "bank", "ns", [10, 7.5, 7.5, 7.5], None, [24])
P("tRTP", "Internal read to precharge command delay", "bank", "ns", 7.5, None, [3])
# ---- power down / self refresh
P("tCKE", "CKE minimum pulse width (HIGH and LOW pulse width)", "pd", "nCK", 3, None, [27])
P("tXSNR", "Exit self refresh to a non-read command", "sr", "ns", "tRFC(min) + 10", None)
P("tXSRD", "Exit self refresh to a read command", "sr", "nCK", 200, None)
P("tXP", "Exit precharge power down to any non-read command", "pd", "nCK", 2, None)
P("tXARD", "Exit active power down to read command (fast exit)", "pd", "nCK", 2, None, [1])
P("tXARDS", "Exit active power down to read command (slow exit)", "pd", "nCK", ["6 - AL", "6 - AL", "7 - AL", "8 - AL"], None, [1, 2])
P("tANPD", "ODT to power down entry latency", "odt", "nCK", 3, None)
P("tAXPD", "ODT power down exit latency", "odt", "nCK", 8, None)
P("tDelay", "Minimum time clocks remain ON after CKE asynchronously drops LOW", "pd", "ns", "tIS + tCK + tIH", None, [15])
# ---- ODT
P("tAOND", "ODT turn-on delay", "odt", "nCK", 2, 2, [16])
P("tAOFD", "ODT turn-off delay", "odt", "nCK", 2.5, 2.5, [17, 44, 45])
P("tAON", "ODT turn-on", "odt", "ns", "tAC(min)", ["tAC(max) + 1", "tAC(max) + 1", "tAC(max) + 0.7", "tAC(max) + 0.7"], [16])
P("tAONPD", "ODT turn-on (power-down mode)", "odt", "ns", "tAC(min) + 2", "2 x tCK + tAC(max) + 1")
P("tAOF", "ODT turn-off", "odt", "ns", "tAC(min)", ["tAC(max) + 0.6", "tAC(max) + 0.6", "tAC(max) + 0.6", "tAC(max) + 0.6"], [17, 43, 44, 45])
P("tAOFPD", "ODT turn-off (power-down mode)", "odt", "ns", "tAC(min) + 2", "2.5 x tCK + tAC(max) + 1")
# ---- mode registers
P("tMRD", "Mode register set command cycle time", "mrs", "nCK", 2, None)
P("tMOD", "MRS command to ODT update delay", "mrs", "ns", 0, 12, [32])
P("tOIT", "OCD drive mode output delay", "mrs", "ns", 0, 12, [32])
P("tDLLK", "Clocks after DLL enable / reset before a READ", "mrs", "nCK", 200, None, [], src="JESD79-2F 3.4.2.2 (p.20)")
# ---- refresh, Table 40 (p.78)
for dens, rfc in (("256Mb", 75), ("512Mb", 105), ("1Gb", 127.5), ("2Gb", 195), ("4Gb", 327.5)):
    for gi, g in enumerate(GR):
        rows.append({"name": "tRFC(min)", "desc": "Refresh to active / refresh command time", "group": "refresh", "grade": g, "density": dens,
                     "min": {"value": rfc}, "unit": "ns", "notes": [1], "src": T40})
for gi, g in enumerate(GR):
    for hot, v in ((False, 7.8), (True, 3.9)):
        rows.append({"name": "tREFI", "desc": "Average periodic refresh interval", "group": "refresh", "grade": g, "temp": "extended" if hot else "normal",
                     "max": {"value": v}, "unit": "us", "notes": [1] + ([2] if hot else []), "src": T40})
# ---- speed-bin-derived (values live in speed_bins.toml): no rows here
# ---- initialization waits (section 3.3.1)
for gi, g in enumerate(GR):
    for nm, d, v, u in (("tINIT_CK", "Minimum time of stable power and clock before CKE HIGH", 200, "us"),
                        ("tINIT_PALL", "Minimum NOP / deselect time after CKE HIGH before the first PRECHARGE ALL", 400, "ns"),
                        ("tINIT_OCD", "Minimum clocks after the DLL reset before OCD calibration / the OCD exit", 200, "nCK")):
        rows.append({"name": nm, "desc": d, "group": "init", "grade": g, "min": {"value": v}, "unit": u, "notes": [],
                     "src": "JESD79-2F 3.3.1 steps c, d, l (pp.17-18)"})
for gi, g in enumerate(GR):
    rows.append({"name": "tRAS(max)", "desc": "ACT to PRE command period maximum", "group": "bank", "grade": g, "max": {"value": 70000}, "unit": "ns", "notes": [2, 3],
                 "src": "JESD79-2F 6 Table 41 (p.79)"})


def write_timing():
    un = [
        "Table 42 / 43 pages are rotated; rows are attributed to the table's page range, cell counts checked against the page text.",
        "DDR2-400/533 list tCK and tCH / tCL as absolute limits; DDR2-667/800 list tCK(avg) / tCH(avg) / tCL(avg) (specific notes 34-36). The row name is tCK / tCH / tCL for every grade; the unit semantics follow the grade.",
        "The jitter table (specific note 35) exists only for DDR2-667/800; the model bounds the period of every edge to tCK +- tJIT(per) for those grades and to [tCK(min), 8000 ps] for DDR2-400/533 (defined here).",
        "tDS1 / tDH1 (single-ended strobe) are printed only for DDR2-400/533; DDR2-667/800 print one tDS / tDH row (specific notes 8, 28, 31): the base values are used with either strobe form.",
        "tIS / tIH / tDS / tDH are the base values at the reference slew rate; the derating Tables 44-48 and tVAC cannot be checked on a digital pin and are not modelled (defined here: ideal step, base value).",
        "tXSNR = tRFC + 10 ns, tDAL = WR + tnRP, tXARDS = n - AL, tDelay, tAON / tAONPD / tAOF / tAOFPD are expressions; the structured expr string is authoritative.",
        "tRFC(min) has one column per density and no per-speed-bin variation; repeated for every grade. 128 Mb is not a catalogued density here.",
        "tREFI 3.9 us is the extended-temperature (85 C < TCASE <= 95 C) optional value (Table 40 note 2).",
        "tFAW is printed as two rows (1 KB and 2 KB page) with no unit-notes; the rows are recorded with a `page` key.",
        "tINIT_* rows are the section 3.3.1 sequence waits (200 us stable clock before CKE high, 400 ns before the first PRECHARGE ALL, 200 clocks after the DLL reset before OCD), repeated per grade.",
        "tDLLK is not a Table 42 / 43 row; the 200 clocks after DLL enable / reset come from 3.4.2.2 (p.20) and the 200-clock tXSRD.",
        "tAON / tAOF / tAONPD / tAOFPD are produced by the device model (ODT turn-on / off windows) and are never checked on the controller's pins.",
    ]
    with open(os.path.join(OUT, "timing.toml"), "w") as f:
        f.write(HDR)
        f.write("unresolved = [\n" + "".join(f"  {json.dumps(u)},\n" for u in un) + "]\n\n")
        f.write('[meta]\nsource = "JEDEC JESD79-2F (November 2009): section 6 Tables 40-43, section 3.3.1, 3.4"\n')
        f.write("grades = " + fmt(GR) + "\n")
        f.write('row_schema = "one [[param]] per (name, grade, variant); keys: name, desc, group, grade, [page | density | temp], min, max, unit, notes, src"\n')
        f.write('absent_min_max = "a missing min or max key means the cell printed a dash (no limit / not specified)"\n\n')
        for r in rows:
            f.write("[[param]]\n")
            for k, v in r.items():
                f.write(f"{k} = {fmt(v)}\n")
            f.write("\n")


# ---------------------------------------------------------------- speed bins, Table 41 (pp.78-79)
BINS = [
    # name, grade, cl-trcd-trp, tRCD/tRP, tRC, tRAS, {CL: tCK min ps or None = Optional}
    ("DDR2-800C", 3, "4-4-4", 10000, 55000, 45000, {2: None, 3: None, 4: 2500, 5: 2500, 6: None}),
    ("DDR2-800D", 3, "5-5-5", 12500, 57500, 45000, {2: None, 3: None, 4: 3750, 5: 2500, 6: None}),
    ("DDR2-800E", 3, "6-6-6", 15000, 60000, 45000, {2: None, 3: None, 4: 3750, 5: 3000, 6: 2500}),
    ("DDR2-667C", 2, "4-4-4", 12000, 57000, 45000, {2: None, 3: None, 4: 3000, 5: 3000, 6: None}),
    ("DDR2-667D", 2, "5-5-5", 15000, 60000, 45000, {2: None, 3: None, 4: 3750, 5: 3000, 6: None}),
    ("DDR2-533B", 1, "3-3-3", 11250, 56250, 45000, {2: None, 3: 3750, 4: 3750, 5: None, 6: None}),
    ("DDR2-533C", 1, "4-4-4", 15000, 60000, 45000, {2: None, 3: 5000, 4: 3750, 5: None, 6: None}),
    ("DDR2-400B", 0, "3-3-3", 15000, 55000, 40000, {2: None, 3: 5000, 4: 5000, 5: None, 6: None}),
    ("DDR2-400C", 0, "4-4-4", 20000, 65000, 45000, {2: None, 3: None, 4: 5000, 5: None, 6: None}),
]


def write_bins():
    with open(os.path.join(OUT, "speed_bins.toml"), "w") as f:
        f.write(HDR)
        un = [
            "Table 41 is column-shattered by the text extraction (the tRCD / tRP rows); the values were cross-checked against the printed bin names (CL-tRCD-tRP) and the 1 x tCK steps of the JEDEC grades.",
            "Cells printed 'Optional' carry no tCK limit; this model accepts an optional CL only at a tCK of at least the bin's smallest specified tCK min and records the cell with optional = true, tck_min_ps = that value (defined here).",
            "tRCD = tRP (the table prints tRCD and tRP separately with equal values); tRPall for an 8-bank device is tRP + 1 tCK (Table 41 note 1).",
            "tRAS max 70000 ns is printed in the same table; DDR2-400B tRAS min is 40 ns, every other bin 45 ns.",
            "DDR2-533B / 533C CL=5 and DDR2-667 / 800 CL=2, 3 and CL=6 where not printed numerically are 'Optional'.",
        ]
        f.write("unresolved = [\n" + "".join(f"  {json.dumps(u)},\n" for u in un) + "]\n\n")
        f.write('[meta]\nsource = "JESD79-2F section 6 Table 41 (pp.78-79)"\ntRAS_max_ns = 70000\n')
        f.write("bins_present = " + fmt([b[0] for b in BINS]) + "\n\n")
        for name, g, cl, trcd, trc, tras, cls in BINS:
            f.write(f'[[bin]]\nname = "{name}"\ngrade = "{GR[g]}"\ncl_trcd_trp = "{cl}"\ntRCD_ps = {trcd}\ntRP_ps = {trcd}\ntRC_ps = {trc}\ntRAS_ps = {tras}\nsrc = "JESD79-2F 6 Table 41 (pp.78-79)"\n\n')
            for c, v in cls.items():
                f.write(f'[[cl_cell]]\nbin = "{name}"\ncl = {c}\n')
                f.write(f"tck_min_ps = {v if v is not None else 0}\noptional = {'false' if v is not None else 'true'}\n\n")


# ---------------------------------------------------------------- commands and mode registers (hand)
CMDS = [
    ("MRS", "(Extended) Mode Register Set", "H", "H", "L", "L", "L", "L", "BA", "OP", "OP"),
    ("REF", "Refresh", "H", "H", "L", "L", "L", "H", "V", "V", "V"),
    ("SRE", "Self Refresh Entry", "H", "L", "L", "L", "L", "H", "V", "V", "V"),
    ("SRX", "Self Refresh Exit (DES form)", "L", "H", "H", "X", "X", "X", "V", "V", "V"),
    ("SRX", "Self Refresh Exit (NOP form)", "L", "H", "L", "H", "H", "H", "V", "V", "V"),
    ("PRE", "Single Bank Precharge", "H", "H", "L", "L", "H", "L", "BA", "V", "L"),
    ("PREA", "Precharge All Banks", "H", "H", "L", "L", "H", "L", "V", "V", "H"),
    ("ACT", "Bank Activate", "H", "H", "L", "L", "H", "H", "BA", "RA", "RA"),
    ("WR", "Write", "H", "H", "L", "H", "L", "L", "BA", "CA", "L"),
    ("WRA", "Write with Auto Precharge", "H", "H", "L", "H", "L", "L", "BA", "CA", "H"),
    ("RD", "Read", "H", "H", "L", "H", "L", "H", "BA", "CA", "L"),
    ("RDA", "Read with Auto Precharge", "H", "H", "L", "H", "L", "H", "BA", "CA", "H"),
    ("NOP", "No Operation", "H", "X", "L", "H", "H", "H", "V", "V", "V"),
    ("DES", "Device Deselect", "H", "X", "H", "X", "X", "X", "V", "V", "V"),
    ("PDE", "Power Down Entry (DES form)", "H", "L", "H", "X", "X", "X", "V", "V", "V"),
    ("PDE", "Power Down Entry (NOP form)", "H", "L", "L", "H", "H", "H", "V", "V", "V"),
    ("PDX", "Power Down Exit (DES form)", "L", "H", "H", "X", "X", "X", "V", "V", "V"),
    ("PDX", "Power Down Exit (NOP form)", "L", "H", "L", "H", "H", "H", "V", "V", "V"),
]


def write_cmds():
    with open(os.path.join(OUT, "commands.toml"), "w") as f:
        f.write(HDR)
        f.write("#\n# DDR2 command truth table (JESD79-2F 4.1 Table 13, pp.58-59) and CKE truth table (4.2 Table 14, pp.59-60).\n")
        f.write('unresolved = [\n  "Table 13 prints the two registered forms of SRX / PDE / PDX as stacked rows; each is recorded as its own row.",\n  "DDR2 has no burst terminate command (Table 13 lists none; note 3: BL = 4 cannot be terminated or interrupted).",\n]\n\n')
        f.write('[meta]\nsource = "JESD79-2F 4.1 Table 13, 4.2 Table 14"\n\n')
        for a, n, cp, c, cs, ras, cas, we, ba, ao, a10 in CMDS:
            f.write(f'[[command]]\nabbr = "{a}"\nname = "{n}"\ncke_prev = "{cp}"\ncke = "{c}"\ncs = "{cs}"\nras = "{ras}"\ncas = "{cas}"\nwe = "{we}"\nba = "{ba}"\na_other = "{ao}"\na10 = "{a10}"\nsrc = "JESD79-2F 4.1 Table 13 (pp.58-59)"\n\n')
        for st, pv, cu, cm, ac in (("Power Down", "L", "L", "X", "Maintain Power-Down"), ("Power Down", "L", "H", "DESELECT or NOP", "Power Down Exit"),
                                   ("Self Refresh", "L", "L", "X", "Maintain Self Refresh"), ("Self Refresh", "L", "H", "DESELECT or NOP", "Self Refresh Exit"),
                                   ("Bank(s) Active", "H", "L", "DESELECT or NOP", "Active Power Down Entry"),
                                   ("All Banks Idle", "H", "L", "DESELECT or NOP", "Precharge Power Down Entry"),
                                   ("All Banks Idle", "H", "L", "REFRESH", "Self Refresh Entry")):
            f.write(f'[[cke_row]]\nstate = "{st}"\nprev = "{pv}"\ncur = "{cu}"\ncommand = "{cm}"\naction = "{ac}"\n\n')


MRS = [
    ("MR", "00", "JESD79-2F 3.4.1 Figure 15 (p.19)", [
        ("BL", ["A2", "A1", "A0"], {"010": "BL4", "011": "BL8"}),
        ("BT", ["A3"], {"0": "sequential", "1": "interleave"}),
        ("CL", ["A6", "A5", "A4"], {"010": "2", "011": "3", "100": "4", "101": "5", "110": "6"}),
        ("TM", ["A7"], {"0": "normal", "1": "test"}),
        ("DLL_RESET", ["A8"], {"0": "no", "1": "yes"}),
        ("WR", ["A11", "A10", "A9"], {"001": "2", "010": "3", "011": "4", "100": "5", "101": "6"}),
        ("PD", ["A12"], {"0": "fast exit (tXARD)", "1": "slow exit (tXARDS)"}),
    ]),
    ("EMR1", "01", "JESD79-2F 3.4.2.3 Figure 16 (p.21)", [
        ("DLL", ["A0"], {"0": "enable", "1": "disable"}),
        ("DIC", ["A1"], {"0": "full strength", "1": "reduced strength"}),
        ("RTT", ["A6", "A2"], {"00": "disabled", "01": "75 ohm", "10": "150 ohm", "11": "50 ohm"}),
        ("AL", ["A5", "A4", "A3"], {"000": "0", "001": "1", "010": "2", "011": "3", "100": "4", "101": "5"}),
        ("OCD", ["A9", "A8", "A7"], {"000": "exit", "001": "drive(1)", "010": "drive(0)", "100": "adjust", "111": "default"}),
        ("DQS", ["A10"], {"0": "enable (differential)", "1": "disable (single-ended)"}),
        ("RDQS", ["A11"], {"0": "disable", "1": "enable"}),
        ("QOFF", ["A12"], {"0": "output buffer enabled", "1": "output buffer disabled"}),
    ]),
    ("EMR2", "10", "JESD79-2F 3.4.2.5 Figure 17 (p.25)", [
        ("SRF", ["A7"], {"0": "1x refresh rate (TCASE <= 85 C)", "1": "2x refresh rate (high temperature)"}),
    ]),
    ("EMR3", "11", "JESD79-2F 3.4.2.7 Figure 18 (p.26)", []),
]


def write_mrs():
    with open(os.path.join(OUT, "mode_registers.toml"), "w") as f:
        f.write(HDR)
        un = [
            "EMR(2) A7 (SRF) is the only defined EMR(2) field (high-temperature self-refresh, optional); every other EMR(2) bit and all of EMR(3) are RFU and must be 0 (Figure 17 / 18 notes).",
            "The default value of every register is not defined (3.4.1, 3.4.2.3): all four must be written during initialization (3.3.1, 'Users must initialize all four Mode Registers').",
            "MR CL code 010 (CL 2) is marked Optional, 011 / 101 / 110 (CL 3, 5, 6) 'speed bin determined'; WR codes follow Figure 15 (000 and 110 / 111 reserved).",
            "EMR(1) Rtt 50 ohm (A6 A2 = 11) is optional for DDR2-400/533/667 and mandatory for DDR2-800; Additive latency 5 is optional.",
        ]
        f.write("unresolved = [\n" + "".join(f"  {json.dumps(u)},\n" for u in un) + "]\n\n")
        f.write('[meta]\nsource = "JESD79-2F 3.4 Figures 15-18, Tables 8-9"\nmr_select = { MR = "00", EMR1 = "01", EMR2 = "10", EMR3 = "11" }\n\n')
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
