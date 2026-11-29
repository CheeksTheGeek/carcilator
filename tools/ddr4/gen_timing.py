#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Generates docs/ref/ddr4/timing.toml (JESD79-4C §13.4 Tables 169/170, transcribed inline). Usage: python3 tools/ddr4/gen_timing.py docs/ref/ddr4/timing.toml
# Generator for docs/ref/ddr4/timing.toml (transcription of JESD79-4C 13.4 etc).
import json, sys

OUT = sys.argv[1]
GR = ["DDR4-1600", "DDR4-1866", "DDR4-2133", "DDR4-2400", "DDR4-2666", "DDR4-2933", "DDR4-3200"]

def v(x): return {"value": x}
def LT(x): return {"value": x, "exclusive": True}
def mx(nck, ns): return {"rule": "max", "nck": nck, "ns": ns}
def mxe(nck, e): return {"rule": "max", "nck": nck, "ns_expr": e}
def ex(s): return {"expr": s}
NA = {"na": True}
BLANK = {"blank": True}
def note(n): return {"see_note": n}
def sym(x): return [v(-x), v(x)]

T169 = "JESD79-4C 13.4 Table 169"
T170 = "JESD79-4C 13.4 Table 170"

PG = {  # (page in table169, page in table170)
    "clock": (235, 240), "ca": (235, 241), "ca2": (236, 241), "dq": (236, 242), "dq2": (237, 242),
    "ds": (237, 242), "mpsm": (237, 242), "zq": (237, 243), "rst": (238, 243), "pd": (238, 243),
    "odt": (238, 243), "wl": (239, 244), "par": (239, 244), "crc": (239, 244), "gear": (None, 244),
    "rfc": (239, 244), "rx": (251, 251),
}

rows = []

def fmt(x):
    if isinstance(x, bool): return "true" if x else "false"
    if isinstance(x, (int, float)): return repr(x)
    if isinstance(x, str): return json.dumps(x)
    if isinstance(x, list): return "[" + ", ".join(fmt(i) for i in x) + "]"
    if isinstance(x, dict): return "{ " + ", ".join(f"{k} = {fmt(i)}" for k, i in x.items()) + " }"
    raise TypeError(x)

def pick(x, gi):
    return x[gi] if isinstance(x, list) else x

def P(name, group, pgkey, unit, mn=None, mxv=None, notes=((), ()), grades=range(7), desc=None, **extra):
    for gi in grades:
        t169 = gi < 3
        r = {"name": name}
        if desc: r["desc"] = desc
        r["group"] = group
        r["grade"] = GR[gi]
        for k, val in extra.items():
            if k in ("mn_o", "mx_o", "notes_o"): continue
            r[k] = val
        m = pick(mn, gi); M = pick(mxv, gi)
        if m is not None: r["min"] = m
        if M is not None: r["max"] = M
        u = unit[0 if t169 else 1] if isinstance(unit, tuple) else unit
        r["unit"] = u
        n = notes[0 if t169 else 1] if isinstance(notes, tuple) else notes
        n = pick(n, gi) if isinstance(n, list) and n and isinstance(n[0], list) else n
        r["notes"] = list(n)
        pg = PG[pgkey][0 if t169 else 1]
        r["src"] = f"{T169 if t169 else T170} (p.{pg})"
        rows.append(r)

NN = ((), ())
# ------------------------------------------------------------ clock
P("tCK(DLL_OFF)", "clock", "clock", "ns", v(8), v(20))
P("tCK(avg)", "clock", "clock", "ns", [v(x) for x in (1.25, 1.071, 0.937, 0.833, 0.750, 0.682, 0.625)],
  [LT(x) for x in (1.5, 1.25, 1.071, 0.937, 0.833, 0.750, 0.682)], ([35, 36], [35, 36]))
P("tCH(avg)", "clock", "clock", "tCK(avg)", v(0.48), v(0.52))
P("tCL(avg)", "clock", "clock", "tCK(avg)", v(0.48), v(0.52))
P("tCK(abs)", "clock", "clock", "tCK(avg)", ex("tCK(avg)min + tJIT(per)min_tot"), ex("tCK(avg)max + tJIT(per)max_tot"),
  unit_as_printed=True)
P("tCH(abs)", "clock", "clock", "tCK(avg)", v(0.45), None, ([23], [23]))
P("tCL(abs)", "clock", "clock", "tCK(avg)", v(0.45), None, ([24], [24]))
def symrow(vals): return [v(-x) for x in vals], [v(x) for x in vals]
a, b = symrow((63, 54, 47, 42, 38, 34, 32))
P("tJIT(per)_tot", "clock", "clock", "ps", a, b, ([23], [25]), notes_as_printed=True)
a, b = symrow((31, 27, 23, 21, 19, 17, 16))
P("tJIT(per)_dj", "clock", "clock", "ps", a, b, ([26], [26]))
a, b = symrow((50, 43, 38, 33, 30, 27, 25))
P("tJIT(per,lck)", "clock", "clock", "ps", a, b)
P("tJIT(cc)", "clock", "clock", "ps", None, [v(x) for x in (125, 107, 94, 83, 75, 68, 62)])
P("tJIT(cc,lck)", "clock", "clock", "ps", None, [v(x) for x in (100, 86, 75, 67, 60, 55, 50)])

TERR = {
    2: (92, 79, 69, 61, 55, 50, 46), 3: (109, 94, 82, 73, 66, 60, 55), 4: (121, 104, 91, 81, 73, 66, 61),
    5: (131, 112, 98, 87, 78, 71, 65), 6: (139, 119, 104, 92, 83, 75, 69), 7: (145, 124, 109, 97, 87, 79, 73),
    8: (151, 129, 113, 101, 91, 83, 76), 9: (156, 134, 117, 104, 94, 85, 78), 10: (160, 137, 120, 107, 96, 88, 80),
    11: (164, 141, 123, 110, 99, 90, 83), 12: (168, 144, 126, 112, 101, 92, 84), 13: (172, 147, 129, 114, 103, 93, 86),
    14: (175, 150, 131, 116, 104, 95, 87), 15: (178, 152, 133, 118, 106, 97, 89), 16: (180, 155, 135, 120, 108, 98, 90),
    17: (183, 157, 137, 122, 110, 100, 92), 18: (185, 159, 139, 124, 112, 101, 93),
}
for n, vals in TERR.items():
    mxl = [v(x) for x in vals]
    if n == 16:
        mxl[0] = v(189)  # printed 189 for DDR4-1600 (min printed -180); see unresolved
    P(f"tERR({n}per)", "clock", "clock", "ps", [v(-x) for x in vals], mxl)
P("tERR(nper)", "clock", "clock", "ps",
  ex("(1 + 0.68*ln(n)) * tJIT(per)_total_min"), ex("(1 + 0.68*ln(n)) * tJIT(per)_total_max"),
  n_range="13..50", desc="Cumulative error across n = 13..50 cycles (formula row)")

# ------------------------------------------------------------ command/address setup
P("tIS(base)", "ca", "clock", "ps", [v(x) for x in (115, 100, 80, 62, 55, 48, 40)], None,
  desc="Command/address setup to CK_t/CK_c referenced to Vih(ac)/Vil(ac)")
P("tIS(Vref)", "ca", "clock", "ps", [v(x) for x in (215, 200, 180, 162, 145, 138, 130)], None,
  desc="Command/address setup referenced to Vref levels")
P("tIH(base)", "ca", "clock", "ps", [v(x) for x in (140, 125, 105, 87, 80, 73, 65)], None,
  desc="Command/address hold referenced to Vih(dc)/Vil(dc)")
P("tIH(Vref)", "ca", "clock", "ps", [v(x) for x in (215, 200, 180, 162, 145, 138, 130)], None,
  desc="Command/address hold referenced to Vref levels")
P("tIPW", "ca", "clock", "ps", [v(x) for x in (600, 525, 460, 410, 385, 365, 340)], None,
  desc="Control and address input pulse width for each input")
P("tCCD_L", "ca", "ca", "nCK", [mx(5, x) for x in (6.25, 5.355, 5.355, 5, 5, 5, 5)], None, ([34], [34]),
  desc="CAS_n to CAS_n, same bank group")
P("tCCD_S", "ca", "ca", "nCK", v(4), None, ([34], [34]), desc="CAS_n to CAS_n, different bank group")

PS = {"2K": "x16", "1K": "x8", "1/2K": "x4"}
RRD = {
    ("tRRD_S", "2K"): (6, 5.3, 5.3, 5.3, 5.3, 5.3, 5.3),
    ("tRRD_S", "1K"): (5, 4.2, 3.7, 3.3, 3.0, 2.7, 2.5),
    ("tRRD_S", "1/2K"): (5, 4.2, 3.7, 3.3, 3.0, 2.7, 2.5),
    ("tRRD_L", "2K"): (7.5, 6.4, 6.4, 6.4, 6.4, 6.4, 6.4),
    ("tRRD_L", "1K"): (6, 5.3, 5.3, 4.9, 4.9, 4.9, 4.9),
    ("tRRD_L", "1/2K"): (6, 5.3, 5.3, 4.9, 4.9, 4.9, 4.9),
}
for (nm, ps), vals in RRD.items():
    P(nm, "ca", "ca2", "nCK", [mx(4, x) for x in vals], None, ([34], [34]), pagesize=ps, width=PS[ps],
      desc="ACTIVATE to ACTIVATE, " + ("different" if nm.endswith("_S") else "same") + " bank group")
FAW = {"2K": (28, (35, 30, 30, 30, 30, 30, 30)), "1K": (20, (25, 23, 21, 21, 21, 21, 21)),
       "1/2K": (16, (20, 17, 15, 13, 12, 10.875, 10))}
for ps, (nck, vals) in FAW.items():
    P("tFAW", "ca", "ca2", "ns", [mx(nck, x) for x in vals], None, ([34], [34]), pagesize=ps, width=PS[ps],
      desc="Four activate window")
P("tWTR_S", "ca", "ca2", ("", "ns"), mx(2, 2.5), None, ([1, 2, 34], [1, 2, 34]), notes_other=["e"],
  desc="Internal write to internal read, different bank group")
P("tWTR_L", "ca", "ca2", "", mx(4, 7.5), None, ([1, 34], [1, 34]),
  desc="Internal write to internal read, same bank group")
P("tRTP", "ca", "ca2", "", mx(4, 7.5), None, ([], [34]), desc="Internal READ to PRECHARGE")
P("tWR", "ca", "ca2", "ns", v(15), None, ([1], [1]), desc="Write recovery time")
P("tWR_CRC_DM", "ca", "ca2", "ns",
  [{"base": "tWR", "plus": mx(4 if i == 0 else 5, 3.75)} for i in range(7)], None, ([1, 28], [1, 28]),
  desc="Write recovery when CRC and DM both enabled (replaces tWR)")
P("tWTR_S_CRC_DM", "ca", "ca2", "ns",
  [{"base": "tWTR_S", "plus": mx(4 if i == 0 else 5, 3.75)} for i in range(7)], None, ([2, 29, 34], [2, 29, 34]),
  desc="Write to read, different bank group, CRC and DM both enabled")
P("tWTR_L_CRC_DM", "ca", "ca2", "ns",
  [{"base": "tWTR_L", "plus": mx(4 if i == 0 else 5, 3.75)} for i in range(7)], None, ([3, 30, 34], [3, 30, 34]),
  desc="Write to read, same bank group, CRC and DM both enabled")
P("tDLLK", "ca", "ca2", "nCK", [v(x) for x in (597, 597, 768, 768, 1024, 1024, 1024)], None, desc="DLL locking time")
P("tMRD", "ca", "ca2", "nCK", v(8), None, desc="MRS command cycle time")
P("tMOD", "ca", "ca2", ("", "nCK"), mx(24, 15), None, ([50], [50]), desc="MRS command update delay")
P("tMPRR", "ca", "ca2", "nCK", v(1), None, ([33], [33]), desc="Multi-purpose register recovery time")
P("tWR_MPR", "ca", "ca2", ("-", "nCK"), ex("tMOD(min) + AL + PL"), None, desc="MPR write recovery time")
P("tDAL(min)", "ca", "ca2", "nCK", ex("Programmed WR + roundup(tRP / tCK(avg))"), None, ([52], [52]),
  desc="Auto-precharge write recovery + precharge time (single value spanning min/max columns)")
P("tPDA_S", "ca", "ca2", "UI", v(0.5), None, ([45, 47], [45, 47]), desc="DQ0/DQL0 driven 0 setup to first DQS rising edge")
P("tPDA_H", "ca", "ca2", "UI", v(0.5), None, ([46, 47], [46, 47]), desc="DQ0/DQL0 driven 0 hold from last DQS falling edge")
P("tCAL", "ca", "ca2", "nCK", mx(3, 3.748), None, desc="CS_n to command/address latency")
P("tMRD_tCAL", "ca", "ca2", "nCK", ex("tMOD + tCAL"), None, desc="MRS cycle time in CAL mode")
P("tMOD_tCAL", "ca", "ca2", "nCK", ex("tMOD + tCAL"), None, desc="MRS update delay in CAL mode")

# ------------------------------------------------------------ DRAM data timing
P("tDQSQ", "dq", "dq", "tCK(avg)/2", None, [v(x) for x in (0.16, 0.16, 0.16, 0.17, 0.18, 0.19, 0.20)],
  ([13, 18, 39, 49], [13, 18, 39, 49]), desc="DQS_t/DQS_c to DQ skew per group per access")
P("tQH", "dq", "dq", "tCK(avg)/2", [v(x) for x in (0.76, 0.76, 0.76, 0.74, 0.74, 0.72, 0.70)], None,
  ([13, 17, 18, 39, 49], [13, 17, 18, 39, 49]), desc="DQ output hold per group per access from DQS")
P("tDVWd", "dq", "dq2", "UI", [v(x) for x in (0.63, 0.63, 0.64, 0.64, 0.64, 0.64, 0.64)], None,
  ([17, 18, 39, 49], [17, 18, 39, 49]), desc="Data valid window per device per UI (tQH - tDQSQ)")
P("tDVWp", "dq", "dq2", "UI", [v(x) for x in (0.66, 0.66, 0.69, 0.72, 0.72, 0.72, 0.72)], None,
  ([17, 18, 39, 49], [17, 18, 39, 49]), desc="Data valid window per pin per UI (tQH - tDQSQ)")
LZ = (-450, -390, -360, -330, -310, -280, -250)
HZ = (225, 195, 180, 175, 170, 165, 160)
P("tLZ(DQ)", "dq", "dq2", "ps", [v(x) for x in LZ], [v(x) for x in HZ], ([39], [39]), desc="DQ low-impedance time from CK")
P("tHZ(DQ)", "dq", "dq2", "ps", None, [v(x) for x in HZ], ([39], [39]), desc="DQ high-impedance time from CK")

# ------------------------------------------------------------ DQ receiver mask (13.6 Table 171; UI = tCK(avg)min / 2 of the grade, 1600-2133 share one column)
_n0 = len(rows)
P("TdIVW", "dq", "rx", "UI", None, [v(x) for x in (0.2, 0.2, 0.2, 0.2, 0.22, 0.23, 0.23)], ([1, 2, 10], [1, 2, 10]),
  desc="Rx mask timing window (total input valid window around Vcent_DQ after VrefDQ training)")
P("TdIPW", "dq", "rx", "UI", [v(0.58)] * 7, None, ([5, 10], [5, 10]), desc="DQ input pulse width at Vcent_DQ")
a, b = symrow((0.17, 0.17, 0.17, 0.17, 0.19, 0.22, 0.22))
P("tDQS2DQ", "dq", "rx", "UI", a, b, ([6, 10], [6, 10]), desc="Rx mask DQS to DQ offset (per DRAM, per bit)")
P("tDQ2DQ", "dq", "rx", "UI", None, [None] * 4 + [v(x) for x in (0.105, 0.115, 0.125)], ([7], [7]), grades=range(4, 7),
  desc="Rx mask DQ to DQ offset within a nibble / word (tbd up to DDR4-2400)")
for _r in rows[_n0:]:
    _r["src"] = "JESD79-4C 13.6 Table 171 (p.251)"

# ------------------------------------------------------------ data strobe
P("tRPRE", "ds", "dq2", "tCK", v(0.9), note(44), ([40], [39, 40]), desc="Read preamble, 1 clock (MR4:A11=0)")
P("tRPRE2", "ds", "dq2", "tCK", [NA, NA, NA] + [v(1.8)] * 4, [NA, NA, NA] + [note(44)] * 4, ([41], [39, 41]),
  desc="Read preamble, 2 clock (MR4:A11=1); valid for 2400/2666/3200 per note 41")
P("tRPST", "ds", "dq2", "tCK", v(0.33), note(45), ([], [39]), desc="Read postamble", max_note_as_printed=True)
P("tQSH", "ds", "dq2", "tCK", v(0.4), None, ([21], [21, 39]), desc="DQS differential output high time")
P("tQSL", "ds", "dq2", "tCK", v(0.4), None, ([20], [20, 39]), desc="DQS differential output low time")
P("tWPRE", "ds", "dq2", "tCK", v(0.9), None, ([42], [42]), desc="Write preamble, 1 clock (MR4:A12=0)")
P("tWPRE2", "ds", "dq2", "tCK", [NA, NA, NA] + [v(1.8)] * 4, None, ([43], [43]),
  desc="Write preamble, 2 clock (MR4:A12=1)")
P("tWPST", "ds", "dq2", "tCK", v(0.33), None, desc="Write postamble")
P("tLZ(DQS)", "ds", "dq2", "ps", [v(x) for x in LZ], [v(x) for x in HZ], ([], [39]),
  desc="DQS low-impedance time (referenced from RL-1)")
P("tHZ(DQS)", "ds", "dq2", "ps", None, [v(x) for x in HZ], ([], [39]),
  desc="DQS high-impedance time (referenced from RL+BL/2)")
P("tDQSL", "ds", "dq2", "tCK", v(0.46), v(0.54), desc="DQS differential input low pulse width")
P("tDQSH", "ds", "dq2", "tCK", v(0.46), v(0.54), desc="DQS differential input high pulse width")
P("tDQSS", "ds", "dq2", "tCK", v(-0.27), v(0.27), ([42], [42]), desc="DQS rising edge to CK rising edge (1 clock preamble)")
P("tDQSS2", "ds", "dq2", "tCK", [NA, NA, NA] + [v(-0.50)] * 4, [NA, NA, NA] + [v(0.50)] * 4, ([43], [43]),
  desc="DQS rising edge to CK rising edge (2 clock preamble)")
P("tDSS", "ds", "dq2", "tCK", v(0.18), None, desc="DQS falling edge setup to CK rising edge")
P("tDSH", "ds", "dq2", "tCK", v(0.18), None, desc="DQS falling edge hold from CK rising edge")
P("tDQSCK(DLL On)", "ds", "dq2", "ps", [v(-x) for x in (225, 195, 180, 175, 170, 165, 160)], [v(x) for x in HZ],
  ([37, 38, 39], [37, 38, 39]), desc="DQS rising edge output timing location from CK, DLL on")
P("tDQSCKI(DLL On)", "ds", "dq2", "ps", None, [v(x) for x in (370, 330, 310, 290, 270, 265, 260)],
  ([37, 38, 39], [37, 38, 39]), desc="DQS rising edge output variance window per DRAM, DLL on")

# ------------------------------------------------------------ MPSM
for nm, e, d in [
    ("tMPED", "tMOD(min) + tCPDED(min)", "Command path disable delay upon MPSM entry"),
    ("tCKMPE", "tMOD(min) + tCPDED(min)", "Valid clock requirement after MPSM entry"),
    ("tCKMPX", "tCKSRX(min)", "Valid clock requirement before MPSM exit"),
    ("tXMP", "tXS(min)", "Exit MPSM to commands not requiring a locked DLL"),
    ("tXMPDLL", "tXMP(min) + tXSDLL(min)", "Exit MPSM to commands requiring a locked DLL"),
    ("tMPX_S", "tISmin + tIHmin", "CS setup time to CKE"),
]:
    P(nm, "mpsm", "mpsm", "", ex(e), None, desc=d)

# ------------------------------------------------------------ ZQ
P("tZQinit", "zq", "zq", "nCK", v(1024), None, desc="Power-up and RESET calibration time")
P("tZQoper", "zq", "zq", "nCK", v(512), None, desc="Normal operation full calibration time")
P("tZQCS", "zq", "zq", "nCK", v(128), None, desc="Normal operation short calibration time")

# ------------------------------------------------------------ reset / self refresh
U = ("", "nCK")
P("tXPR", "rst", "rst", U, mxe(5, "tRFC(min)+10ns"), None, desc="Exit reset from CKE HIGH to a valid command")
P("tXS", "rst", "rst", U, {"ns_expr": "tRFC(min)+10ns"}, None, desc="Exit self refresh to commands not requiring locked DLL")
P("tXS_ABORT(min)", "rst", "rst", U, {"ns_expr": "tRFC4(min)+10ns"}, None,
  desc="SRX to commands not requiring locked DLL in self refresh ABORT")
P("tXS_FAST(min)", "rst", "rst", U, {"ns_expr": "tRFC4(min)+10ns"}, None,
  desc="Exit self refresh to ZQCL, ZQCS and MRS (CL, CWL, WR, RTP, gear down)")
P("tXSDLL", "rst", "rst", U, ex("tDLLK(min)"), None, desc="Exit self refresh to commands requiring locked DLL")
P("tCKESR", "rst", "rst", U, ex("tCKE(min) + 1nCK"), None, desc="Minimum CKE low width for self refresh entry to exit")
P("tCKESR_PAR", "rst", "rst", U, ex("tCKE(min) + 1nCK + PL"), None,
  desc="Minimum CKE low width for self refresh entry to exit, CA parity enabled")
P("tCKSRE", "rst", "rst", U, mx(5, 10), None, desc="Valid clock requirement after SRE or PDE")
P("tCKSRE_PAR", "rst", "rst", U, {"expr": "max(5nCK,10ns) + PL", "rule": "max", "nck": 5, "ns": 10, "plus": "PL"}, None,
  desc="Valid clock requirement after SRE or PDE, CA parity enabled")
P("tCKSRX", "rst", "rst", U, mx(5, 10), None, desc="Valid clock requirement before SRX, PDX or reset exit")

# ------------------------------------------------------------ power down
P("tXP", "pd", "pd", U, mx(4, 6), None,
  desc="Exit power down with DLL on to any valid command; exit precharge power down with DLL frozen to commands not requiring locked DLL")
P("tCKE", "pd", "pd", U, mx(3, 5), None, ([31, 32], [31, 32]), desc="CKE minimum pulse width")
P("tCPDED", "pd", "pd", "nCK", v(4), None, desc="Command pass disable delay")
P("tPD", "pd", "pd", ("", "nCK"), ex("tCKE(min)"), ex("9*tREFI"), ([6], [6]), desc="Power down entry to exit timing")
P("tACTPDEN", "pd", "pd", "nCK", [v(1), v(1)] + [v(2)] * 5, None, ([7], [7]), desc="ACT to power down entry")
P("tPRPDEN", "pd", "pd", "nCK", [v(1), v(1)] + [v(2)] * 5, None, ([7], [7]), desc="PRE or PREA to power down entry")
P("tRDPDEN", "pd", "pd", "nCK", ex("RL+4+1"), None, desc="RD/RDA to power down entry")
P("tWRPDEN", "pd", "pd", "nCK", ex("WL+4+(tWR/tCK(avg))"), None, ([4], [4]),
  desc="WR to power down entry (BL8OTF, BL8MRS, BC4OTF); tWR/tCK rounded up per 13.5")
P("tWRAPDEN", "pd", "pd", "nCK", ex("WL+4+WR+1"), None, ([5], [5]), desc="WRA to power down entry (BL8OTF, BL8MRS, BC4OTF)")
P("tWRPBC4DEN", "pd", "pd", "nCK", ex("WL+2+(tWR/tCK(avg))"), None, ([4], [4]), desc="WR to power down entry (BC4MRS)")
P("tWRAPBC4DEN", "pd", "pd", "nCK", ex("WL+2+WR+1"), None, ([5], [5]), desc="WRA to power down entry (BC4MRS)")
P("tREFPDEN", "pd", "pd", "nCK", [v(1), v(1)] + [v(2)] * 5, None, ([7], [7]), desc="REF to power down entry")
P("tMRSPDEN", "pd", "pd", ("", "nCK"), ex("tMOD(min)"), None, desc="MRS to power down entry")
P("tMRD_PDA", "pd", "pd", "nCK", mx(16, 10), None, desc="MRS command cycle time in PDA mode")
P("tMOD_PDA", "pd", "pd", ("", "nCK"), ex("tMOD"), None, desc="MRS update delay in PDA mode (single value spanning min/max columns)")

# ------------------------------------------------------------ ODT
P("tAONAS", "odt", "odt", "ns", v(1.0), v(9.0), desc="Asynchronous RTT turn-on delay (power-down with DLL frozen)")
P("tAOFAS", "odt", "odt", "ns", v(1.0), v(9.0), desc="Asynchronous RTT turn-off delay (power-down with DLL frozen)")
P("tADC", "odt", "odt", "tCK(avg)", [v(x) for x in (0.3, 0.3, 0.3, 0.3, 0.28, 0.26, 0.26)],
  [v(x) for x in (0.7, 0.7, 0.7, 0.7, 0.72, 0.74, 0.74)], desc="RTT dynamic change skew")

# ------------------------------------------------------------ write leveling
P("tWLMRD", "wl", "wl", "nCK", v(40), None, ([12], [12]), desc="First DQS rising edge after write leveling mode programmed")
P("tWLDQSEN", "wl", "wl", "nCK", v(25), None, ([12], [12]), desc="DQS delay after write leveling mode programmed")
P("tWLS", "wl", "wl", "tCK(avg)", v(0.13), None, desc="Write leveling setup, CK crossing to DQS crossing")
P("tWLH", "wl", "wl", "tCK(avg)", v(0.13), None, desc="Write leveling hold, DQS crossing to CK crossing")
P("tWLO", "wl", "wl", "ns", v(0), v(9.5), desc="Write leveling output delay")
P("tWLOE", "wl", "wl", "ns", [BLANK] * 3 + [v(0)] * 4, [BLANK] * 3 + [v(2)] * 4, desc="Write leveling output error")

# ------------------------------------------------------------ CA parity
U2 = ("", "nCK")
P("tPAR_UNKNOWN", "par", "par", U2, None, ex("PL"), desc="Commands not guaranteed executed during this time")
P("tPAR_ALERT_ON", "par", "par", U2, None, {"expr": "PL+6ns", "plus_ns": 6, "plus": "PL"},
  desc="Delay from errant command to ALERT_n assertion")
P("tPAR_ALERT_PW", "par", "par", "nCK", [v(x) for x in (48, 56, 64, 72, 80, 88, 96)],
  [v(x) for x in (96, 112, 128, 144, 160, 176, 192)], desc="ALERT_n pulse width when asserted")
P("tPAR_ALERT_RSP", "par", "par", "nCK", None, [v(x) for x in (43, 50, 57, 64, 71, 78, 85)],
  desc="Alert assertion until controller must provide DES, persistent CA parity mode")
P("PL", "par", "par", "nCK", [v(x) for x in (4, 4, 4, 5, 5, 6, 6)], None,
  desc="Parity latency (single value spanning min/max columns)", single_value=True)
P("tCRC_ALERT", "crc", "crc", "ns", v(3), v(13), desc="CRC error to ALERT_n latency")
P("tCRC_ALERT_PW", "crc", "crc", "nCK", v(6), v(10), desc="CRC ALERT_n pulse width")

# ------------------------------------------------------------ gear down (2400+ only; 2400 all dashes)
G = range(3, 7)
P("tXPR_GEAR", "gear", "gear", "", ex("tXPR"), None, grades=range(4, 7),
  desc="Exit RESET from CKE HIGH to valid MRS gear down (T2/Reset)")
P("tXS_GEAR", "gear", "gear", "", ex("tXS"), None, grades=range(4, 7), desc="CKE HIGH assert to gear down enable time (T2/CKE)")
P("tSYNC_GEAR", "gear", "gear", "", ex("tMOD+4nCK"), None, ([], [27]), grades=range(4, 7), desc="MRS command to sync pulse time (T3)")
P("tCMD_GEAR", "gear", "gear", "", ex("tMOD"), None, ([], [27]), grades=range(4, 7), desc="Sync pulse to first valid command (T4)")
P("tGEAR_setup", "gear", "gear", "nCK", [None] * 4 + [v(2), BLANK, v(2)], None, grades=range(4, 7),
  desc="Gear down setup time")
P("tGEAR_hold", "gear", "gear", "nCK", [None] * 4 + [v(2), BLANK, v(2)], None, grades=range(4, 7), desc="Gear down hold time")

# ------------------------------------------------------------ refresh cycle times
RFC = {
    "tRFC1": {"2Gb": 160, "4Gb": 260, "8Gb": 350, "16Gb": (550, 450, 350)},
    "tRFC2": {"2Gb": 110, "4Gb": 160, "8Gb": 260, "16Gb": (350, 350, 260)},
    "tRFC4": {"2Gb": 90, "4Gb": 110, "8Gb": 160, "16Gb": (260, 260, 160)},
}
for nm, d in RFC.items():
    for dens, val in d.items():
        if dens == "16Gb":
            for opt, x in zip(("default", "optional-1", "optional-2"), val):
                P(nm + "(min)", "rfc", "rfc", "ns", v(x), None, ([34, 51], [34, 51]), density=dens, option=opt)
        else:
            P(nm + "(min)", "rfc", "rfc", "ns", v(val), None, ([34], [34]), density=dens)

# ------------------------------------------------------------ tREFI (not per-grade)
def refrow(name, mode, temp, val, e, src, derived):
    r = {"name": name, "group": "refresh", "grade": "all", "refresh_mode": mode, "temp": temp,
         "density": "all", "value": val, "unit": "us", "expr": e, "notes": [6] if False else [], "src": src}
    if derived: r["derived"] = True
    rows.append(r)

S168 = "JESD79-4C 13.2 Table 168 (p.233); JESD79-4C 4.9.2 Table 43 (p.41)"
S43 = "JESD79-4C 4.9.2 Table 43 (p.41)"
refrow("tREFI(base)", "1X", "n/a", 7.8, "base", S43, False)
refrow("tREFI1", "1X", "0C<=Tcase<=85C", 7.8, "tREFI(base)", S168, False)
refrow("tREFI1", "1X", "85C<Tcase<=95C", 3.9, "tREFI(base)/2", S168, False)
refrow("tREFI2", "2X", "0C<=Tcase<=85C", 3.9, "tREFI(base)/2", S43, True)
refrow("tREFI2", "2X", "85C<Tcase<=95C", 1.95, "tREFI(base)/4", S43, True)
refrow("tREFI4", "4X", "0C<=Tcase<=85C", 1.95, "tREFI(base)/4", S43, True)
refrow("tREFI4", "4X", "85C<Tcase<=95C", 0.975, "tREFI(base)/8", S43, True)

# ------------------------------------------------------------ build ids and emit
seen = set()
for r in rows:
    parts = [r["name"]]
    for k in ("pagesize", "density", "option", "refresh_mode", "temp"):
        if k in r: parts.append(r[k])
    parts.append(r["grade"])
    i = ".".join(parts)
    assert i not in seen, i
    seen.add(i)
    r["id"] = i

HEADER = ("# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. "
          "Data extracted from JEDEC JESD79-4C for internal use; the specification itself is not reproduced.\n")

NOTES = {
 1: ("Start of internal write transaction: BL8 (fixed or on-the-fly) and BC4 on-the-fly = rising clock edge 4 clocks after WL; BC4 fixed by MRS = 2 clocks after WL.", True),
 2: ("A separate parameter covers write-to-read delay when CRC and DM are both enabled (tWTR_S_CRC_DM).", True),
 3: ("Commands requiring a locked DLL are READ (and RAP) and synchronous ODT commands.", False),
 4: ("tWR is specified in ns; for tWRPDEN/tWRPBC4DEN, tWR/tCK must be rounded up with the 13.5 algorithm.", True),
 5: ("WR is the number of clocks programmed in MR0.", False),
 6: ("tREFI depends on operating temperature range (TOPER).", True),
 7: ("CKE may be registered low while ACT/PRE/auto-precharge/refresh are in progress, but power-down IDD spec does not apply until those operations finish.", False),
 8: ("For these parameters the device supports tnPARAM[nCK] = RU{tPARAM[ns]/tCK(avg)[ns]} in clock cycles, assuming all input clock jitter specs are met.", True),
 9: ("When CRC and DM are both enabled, tWR_CRC_DM replaces tWR.", True),
 10: ("When CRC and DM are both enabled, tWTR_S_CRC_DM replaces tWTR_S.", True),
 11: ("When CRC and DM are both enabled, tWTR_L_CRC_DM replaces tWTR_L.", True),
 12: ("The max values are system dependent.", True),
 13: ("DQ to DQS total timing per group, including deterministic and random terms for a specified BER; BER spec and measurement method are tbd.", False),
 14: ("Deterministic component of the total timing; measurement method tbd.", False),
 15: ("DQ to DQ static offset relative to strobe per group; measurement method tbd.", False),
 16: ("This parameter is characterized and guaranteed by design.", False),
 17: ("With input clock jitter present, this parameter must be derated by the actual tJIT(per)_total of the input clock (output deratings relative to the SDRAM input clock); example tbd.", True),
 18: ("DRAM DBI mode is off.", True),
 19: ("DRAM DBI mode is enabled; applies to x8 and x16 only.", True),
 20: ("tQSL is the instantaneous differential output low pulse width on DQS_t - DQS_c, falling edge to next rising edge.", False),
 21: ("tQSH is the instantaneous differential output high pulse width on DQS_t - DQS_c, rising edge to next falling edge (spec text says falling to rising).", False),
 22: ("There is no maximum cycle time besides the need to satisfy tREFI.", True),
 23: ("tCH(abs) is the absolute instantaneous clock high pulse width, rising edge to following falling edge.", False),
 24: ("tCL(abs) is the absolute instantaneous clock low pulse width, falling edge to following rising edge.", False),
 25: ("Total jitter includes deterministic and random terms for a specified BER; BER target and measurement method tbd.", False),
 26: ("Deterministic component of total jitter; characterized and guaranteed by design.", False),
 27: ("This parameter must be an even number of clocks.", True),
 28: ("When CRC and DM are both enabled, tWR_CRC_DM replaces tWR.", True),
 29: ("When CRC and DM are both enabled, tWTR_S_CRC_DM replaces tWTR_S.", True),
 30: ("When CRC and DM are both enabled, tWTR_L_CRC_DM replaces tWTR_L.", True),
 31: ("After CKE is registered low, CKE must stay below VILDC for the tCKE (low pulse width) spec.", False),
 32: ("After CKE is registered high, CKE must stay above VIHDC for the tCKE (high pulse width) spec.", False),
 33: ("Defined between the end of an MPR read burst and the MRS that reloads MPR or disables MPR.", False),
 34: ("Parameters apply from tCK(avg)min to tCK(avg)max at all standard JEDEC clock period values in the speed bin tables.", True),
 35: ("tCK(avg) must stay consistent with the speed bin tables in section 10.", True),
 36: ("DDR4-1600 AC timing applies if the DRAM operates below 1600 MT/s; UI = tCK(avg).min/2.", True),
 37: ("Applies when the DRAM is in DLL on mode.", False),
 38: ("Assumes no jitter on the input clock signals.", False),
 39: ("Value is only valid for RON_NOM = 34 ohm.", True),
 40: ("1tCK toggle mode, MR4:A11 = 0.", True),
 41: ("2tCK toggle mode, MR4:A11 = 1; valid for DDR4-2400/2666/3200 speed grades (as printed; 2933 column also has values).", True),
 42: ("1tCK mode, MR4:A12 = 0.", True),
 43: ("2tCK mode, MR4:A12 = 1; valid for DDR4-2400/2666/3200 speed grades (as printed; 2933 column also has values).", True),
 44: ("Maximum read preamble is bounded by tLZ(DQS)min on the left and tDQSCK(max) on the right (see Figure 84); DQS Low-Z boundary is one cycle earlier in 2tCK toggle mode (section 4.20.2).", True),
 45: ("DQ falling mid-point (high to low) to first rising edge of DQS differential cross-point (PDA setup definition; also referenced by tRPST max as printed).", False),
 46: ("Last falling edge of DQS differential cross-point to DQ rising mid-point (low to high) (PDA hold definition).", False),
 47: ("VrefDQ must be set to its midpoint or Vcent_DQ(midpoint) to capture DQ0/DQL0 low level for entering PDA mode.", True),
 48: ("Maximum read postamble is bounded by tDQSCK(min) + tQSH(min) on the left and tHZ(DQS)max on the right (Figure 84). Not referenced by any row in Table 169/170.", False),
 49: ("DQ output reference level is a midpoint at the widest part of the eye, about 0.7*VDDQ, for 34 ohm driver and 50 ohm effective test load to VTT = VDDQ.", False),
 50: ("For MR7 commands, the minimum delay to a subsequent non-MRS command is 5nCK.", True),
 51: ("Optional-1/optional-2 tRFC settings are not mandatory; tRFC2 and tRFC4 must be set to the value matching the chosen setting (default/optional-1/optional-2); check supplier datasheet / DIMM SPD.", True),
 52: ("tDAL(min) must use the rounding algorithm of 13.5.", True),
}

UNRES = [
 "Table 169/170 tCK(abs) row: the units column prints 'tCK(avg)' although the row is a time (tCK(avg)min + tJIT(per)min_tot); recorded as printed, unit_as_printed=true.",
 "Table 169 p.235 tERR(16per) DDR4-1600: max printed 189 ps while min printed -180 ps (every other cell is symmetric); recorded as printed (likely typo for 180).",
 "tJIT(per)_tot notes: Table 169 prints note 23 (which defines tCH(abs)); Table 170 prints note 25 (total jitter definition). Recorded as printed (notes_as_printed=true).",
 "tRPST max cell prints 'NOTE 45' (note 45 defines the PDA DQ setup point); note 48 is the postamble-max bound but no row references it. Recorded as printed (see_note=45).",
 "tWLOE: min/max cells blank for DDR4-1600/1866/2133 (Table 169 p.239); recorded blank=true. DDR4-2400..3200: 0 to 2 ns.",
 "Gear down rows: only in Table 170; DDR4-2400 cells are dashes (not specified) so no 2400 rows emitted; DDR4-2933 tGEAR_setup/tGEAR_hold cells are blank (recorded blank=true); tXPR_GEAR/tXS_GEAR/tSYNC_GEAR/tCMD_GEAR 2933 present.",
 "Unit column is blank in Table 169 (DDR4-1600..2133) for tWTR_L, tRTP, tMOD, tXPR, tXS, tXS_ABORT, tXS_FAST, tXSDLL, tCKESR, tCKESR_PAR, tCKSRE, tCKSRE_PAR, tCKSRX, tXP, tCKE, tPD, tMRSPDEN, tMOD_PDA, tPAR_UNKNOWN, tPAR_ALERT_ON, MPSM rows; the same rows print nCK in Table 170 where shown. Recorded unit = printed text (empty string when blank). tWR_MPR unit prints '-' in Table 169. Table 170 prints blank unit for tWTR_L, tRTP, MPSM rows, gear down tXPR/tXS/tSYNC/tCMD rows.",
 "tWTR_S note column prints 'e' (1,2,e,34); 'e' has no corresponding NOTE; recorded in notes_other.",
 "tRRD_S(1K) and tRRD_S(1/2K) descriptions in the table both say 'for 2KB page size' / '1/2KB' wording inconsistently; the symbol column (tRRD_S(2K)/(1K)/(1/2K)) was used. Table 169 tRRD_S(1K) description reads 'for 2KB page size' (typo).",
 "Page-size to width mapping (2K=x16, 1K=x8, 1/2K=x4 i.e. 512B) comes from JESD79-4C Tables 4-7 (p.7), not from 13.4 itself; Table 169/170 only label rows by page size.",
 "Table 169/170 have a 'tREFI' sub-header with no values; the rows beneath are tRFC1/2/4(min) by density. Actual tREFI values come from 13.2 Table 168 (p.233) and 4.9.2 Table 43 (p.41); 2X/4X rows are derived from the printed tREFI(base)/n formulas (derived=true). Units of Table 168 are garbled in the text extraction (printed 's'); 7.8/3.9 us taken to be microseconds consistent with Table 43 'us'.",
 "tRCD, tRP, tRAS, tRC, tAA, tRRD speed-bin core values are NOT in 13.4; they are in section 10 speed bin tables (not transcribed here). tDS/tDH/tDIPW are not in 13.4 (DQ input uses the Rx mask, 13.6).",
 "Notes 41/43 say 2tCK modes are valid for DDR4-2400/2666/3200 but Table 170 also prints values for DDR4-2933; values recorded as printed.",
 "tMOD_PDA, tDAL(min), PL cells span both MIN and MAX columns (single value); recorded in min (PL: min) with single_value/desc.",
 "Table 169 tWTR_S note 'e' and several 'tbd' notes (13-15, 17, 25) leave measurement methods undefined in the source.",
 "Section 13.3.4 tERR definition and 13.3.1 tCK(abs) are labelled 'not subject to production test' in the source; the formulas for tCK(abs) min/max are in terms of tCK(avg)min/max and tJIT(per)min/max_tot as printed (garbled layout reconstructed from the Table 169/170 text).",
]

def emit():
    out = [HEADER]
    out.append("unresolved = [\n" + "".join(f"  {json.dumps(u)},\n" for u in UNRES) + "]\n")
    out.append('''
[meta]
source = "JEDEC JESD79-4C, section 13.4 Tables 169 (DDR4-1600/1866/2133) and 170 (DDR4-2400/2666/2933/3200), plus 13.2, 13.3, 13.5, 4.9.2 Table 43"
grades = ["DDR4-1600", "DDR4-1866", "DDR4-2133", "DDR4-2400", "DDR4-2666", "DDR4-2933", "DDR4-3200"]
row_schema = "one [[param]] per (name, speed grade, variant); keys: id, name, desc, group, grade, [pagesize,width | density,option | refresh_mode,temp], min, max, unit, notes, src"
absent_min_max = "a missing min or max key means the cell printed a dash (no limit / not specified)"
value_forms = [
  "{ value = N }  plain number in unit",
  "{ value = N, exclusive = true }  printed with a leading '<' (tCK(avg) max)",
  "{ rule = 'max', nck = A, ns = B }  printed max(A nCK, B ns)",
  "{ rule = 'max', nck = A, ns_expr = 'expr' }  max(A nCK, <ns expression>)",
  "{ base = 'tX', plus = { ... } }  tX plus a max(nCK, ns) term",
  "{ expr = 'text' }  symbolic expression as printed",
  "{ na = true }  printed NA",
  "{ blank = true }  cell empty in the source",
  "{ see_note = N }  cell printed 'NOTE N' instead of a number",
]
unit_semantics = "unit is the printed units column; tRRD/tCCD/tFAW/tWTR/tRTP print nCK or ns as listed even though the value is max(nCK, ns); the structured form is authoritative"
tCK_avg_note = "min/max is the allowed range of the application clock period for that grade (Table 169/170 + notes 34-36)"
''')
    # clock definitions and rounding
    out.append('''
[clock_definitions.tCK_abs]
text = "Absolute clock period measured between consecutive rising edges; not subject to production test."
src = "JESD79-4C 13.3.1 (p.234)"

[clock_definitions.tCK_avg]
text = "Average of the absolute clock periods over any 200 consecutive cycles."
formula = "tCK(avg) = (sum_{j=1..N} tCK(abs)_j) / N, N = 200"
window_cycles = 200
src = "JESD79-4C 13.3.2 (p.234)"

[clock_definitions.tCH_avg_tCL_avg]
text = "tCH(avg)/tCL(avg) are the average high/low pulse widths over any 200 consecutive pulses, expressed as a fraction of tCK(avg)."
formula = "tCH(avg) = (sum_{j=1..N} tCH_j) / (N * tCK(avg)); same for tCL(avg); N = 200"
window_cycles = 200
src = "JESD79-4C 13.3.3 (p.234)"

[clock_definitions.tERR_nper]
text = "Cumulative error across n consecutive cycles relative to n x tCK(avg); not subject to production test."
src = "JESD79-4C 13.3.4 (p.234)"

[clock_definitions.general]
text = "Specified jitter is random jitter with Gaussian distribution; input clocks violating the min/max values may cause malfunction."
src = "JESD79-4C 13.3 (p.233)"

[rounding]
src = "JESD79-4C 13.5 (p.246-247)"
purpose = "Convert ns parameters to integer nCK without losing a clock to representation error of tCK."
tck_granularity = "Clock periods such as tCKAVGmin are defined to 1 ps accuracy (0.9375... ns is 937 ps; 1.0714... ns is 1071 ps)."
correction_factor = 0.025
real_math = "nCK = ceiling( (parameter_ns / application_tCK_ns) - 0.025 )"
integer_math = "nCK = truncate( ( (parameter_ps * 1000) / application_tCK_ps + 974 ) / 1000 )"
integer_math_scale = 1000
integer_math_offset = 974
equivalence = "The two algorithms are stated to give identical results; if they conflict the integer-math algorithm is preferred."
applies_to = "All timing parameters documented in a Serial Presence Detect (SPD) when converting ns to nCK."
simple_alternative = "Other (non-SPD) timing parameters may use the simpler nCK = ceiling(parameter_ns / application_tCK_ns)."
tolerance_error_rate = "Not stated as a rate in 13.5; the 2.5% correction factor is the only tolerance. Note 8 of Table 170: tnPARAM[nCK] = RU{tPARAM[ns]/tCK(avg)[ns]} assuming all input clock jitter specs are satisfied. Note: this document's correction is 0.025 (integer offset 974), not 0.027."
rounding_note_tWR = "Note 4: tWR/tCK(avg) for tWRPDEN is rounded up using this algorithm; note 52: tDAL(min) refers to this algorithm."
example_param = "tAAmin = 15.0 ns (DDR4-2666W device operated at standard application rates, full and downbinned)"

[[rounding.example_real]]
application_grade = 2666
application_tck_ns = 0.750
ratio = 20.0
after_correction = 19.975
nck = 20
[[rounding.example_real]]
application_grade = 2400
application_tck_ns = 0.833
ratio = 18.0072
after_correction = 17.9822
nck = 18
[[rounding.example_real]]
application_grade = 2133
application_tck_ns = 0.937
ratio = 16.00854
after_correction = 15.9835
nck = 16
[[rounding.example_real]]
application_grade = 1866
application_tck_ns = 1.071
ratio = 14.0056
after_correction = 13.9806
nck = 14
[[rounding.example_real]]
application_grade = 1600
application_tck_ns = 1.250
ratio = 12.0
after_correction = 11.975
nck = 12

[[rounding.example_int]]
application_grade = 2666
application_tck_ps = 750
scaled_ratio = 20000
plus_974 = 20974
nck = 20
note = "table prints 220974 for the add-correction column (apparent typo; 20000+974 = 20974)"
[[rounding.example_int]]
application_grade = 2400
application_tck_ps = 833
scaled_ratio = 18007
plus_974 = 18981
nck = 18
[[rounding.example_int]]
application_grade = 2133
application_tck_ps = 937
scaled_ratio = 16008
plus_974 = 16982
nck = 16
[[rounding.example_int]]
application_grade = 1866
application_tck_ps = 1071
scaled_ratio = 14005
plus_974 = 14979
nck = 14
[[rounding.example_int]]
application_grade = 1600
application_tck_ps = 1250
scaled_ratio = 12000
plus_974 = 12974
nck = 12
''')
    for n, (t, c) in NOTES.items():
        out.append(f'\n[notes."{n}"]\ntext = {json.dumps(t)}\nchanges_value = {fmt(c)}\nsrc = "JESD79-4C 13.4 Table 170 notes (p.245)"\n')
    for r in rows:
        order = ["id", "name", "desc", "group", "grade", "pagesize", "width", "density", "option", "refresh_mode", "temp",
                 "n_range", "min", "max", "value", "expr", "unit", "unit_as_printed", "notes", "notes_other",
                 "notes_as_printed", "max_note_as_printed", "single_value", "derived", "src"]
        out.append("\n[[param]]\n")
        for k in order:
            if k in r: out.append(f"{k} = {fmt(r[k])}\n")
        for k in r:
            assert k in order, k
    open(OUT, "w").write("".join(out))
    print("rows", len(rows))

emit()
