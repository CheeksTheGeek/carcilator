#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Generates docs/ref/ddr3/timing.toml: JESD79-3F (July 2012) section 13 Tables 68/69 (AC timing by speed bin), Table 61 (tRFC/tREFI),
# section 3.3 (initialization waits), section 5 (ODT) and the base values of section 13.5/13.6 Tables 70/76 (numbers transcribed inline).
# Usage: python3 tools/ddr3/gen_timing.py docs/ref/ddr3/timing.toml
import json, sys

OUT = sys.argv[1]
GR = ["DDR3-800", "DDR3-1066", "DDR3-1333", "DDR3-1600", "DDR3-1866", "DDR3-2133"]

def v(x): return {"value": x}
def mx(nck, ns): return {"rule": "max", "nck": nck, "ns": ns}
def mxe(nck, e): return {"rule": "max", "nck": nck, "ns_expr": e}
def ex(s): return {"expr": s}
def sym(x): return [v(-a) for a in x], [v(a) for a in x]

T68 = "JESD79-3F 13.1 Table 68"
T69 = "JESD79-3F 13.2 Table 69"
PG68 = {"clock": "pp.167-168", "data": "p.168", "strobe": "pp.168-169", "cmd": "p.169", "ca": "pp.169-170", "cal": "p.170", "rst": "p.170",
        "sr": "pp.170-171", "pd": "pp.171-172", "odt": "p.172", "wl": "pp.172-173"}
PG69 = {"clock": "pp.174-175", "data": "pp.175-176", "strobe": "p.176", "cmd": "p.176", "ca": "pp.176-177", "cal": "p.177", "rst": "p.177",
        "sr": "pp.177-178", "pd": "pp.178", "odt": "p.178", "wl": "pp.178-179"}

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

def P(name, group, pg, unit, mn=None, mxv=None, notes=(), grades=range(6), desc=None, src=None, **extra):
    for k, gi in enumerate(grades):
        t68 = gi < 4
        r = {"name": name}
        if desc: r["desc"] = desc
        r["group"] = group
        r["grade"] = GR[gi]
        for key, val in extra.items():
            r[key] = val
        m = mn[k] if isinstance(mn, list) and len(grades) != 6 else pick(mn, gi)
        M = mxv[k] if isinstance(mxv, list) and len(grades) != 6 else pick(mxv, gi)
        if m is not None: r["min"] = m
        if M is not None: r["max"] = M
        r["unit"] = unit
        r["notes"] = list(notes)
        r["src"] = src if src else f"{T68 if t68 else T69} ({(PG68 if t68 else PG69)[pg]})"
        rows.append(r)

def raw(name, desc, group, gi, src, unit, mn=None, notes=(), **extra):
    r = {"name": name, "desc": desc, "group": group, "grade": GR[gi]}
    r.update(extra)
    if mn is not None: r["min"] = mn
    r["unit"] = unit
    r["notes"] = list(notes)
    r["src"] = src
    rows.append(r)

# ------------------------------------------------------------ clock
P("tCK(DLL_OFF)", "clock", "clock", "ns", v(8), None, [6], desc="Minimum clock cycle time, DLL off mode (no maximum besides tREFI)")
P("tCK(avg)", "clock", "clock", "ps", {"see": "speed_bins.toml"}, {"see": "speed_bins.toml"}, [], desc="Average clock period: per CL/CWL row of the speed bin tables (12.3)")
P("tCH(avg)", "clock", "clock", "tCK(avg)", v(0.47), v(0.53))
P("tCL(avg)", "clock", "clock", "tCK(avg)", v(0.47), v(0.53))
P("tCK(abs)", "clock", "clock", "ps", ex("tCK(avg)min + tJIT(per)min"), ex("tCK(avg)max + tJIT(per)max"), [], desc="Absolute clock period (rising edge to rising edge)")
P("tCH(abs)", "clock", "clock", "tCK(avg)", v(0.43), None, [25])
P("tCL(abs)", "clock", "clock", "tCK(avg)", v(0.43), None, [26])
a, b = sym((100, 90, 80, 70, 60, 50))
P("tJIT(per)", "clock", "clock", "ps", a, b, [], desc="Clock period jitter (printed JIT(per))")
a, b = sym((90, 80, 70, 60, 50, 40))
P("tJIT(per,lck)", "clock", "clock", "ps", a, b)
P("tJIT(cc)", "clock", "clock", "ps", None, [v(x) for x in (200, 180, 160, 140, 120, 100)])
P("tJIT(cc,lck)", "clock", "clock", "ps", None, [v(x) for x in (180, 160, 140, 120, 100, 80)])
TERR = {
    2: (147, 132, 118, 103, 88, 74), 3: (175, 157, 140, 122, 105, 87), 4: (194, 175, 155, 136, 117, 97),
    5: (209, 188, 168, 147, 126, 105), 6: (222, 200, 177, 155, 133, 111), 7: (232, 209, 186, 163, 139, 116),
    8: (241, 217, 193, 169, 145, 121), 9: (249, 224, 200, 175, 150, 125), 10: (257, 231, 205, 180, 154, 128),
    11: (263, 237, 210, 184, 158, 132), 12: (269, 242, 215, 188, 161, 134),
}
for n, vals in TERR.items():
    P(f"tERR({n}per)", "clock", "clock", "ps", [v(-x) for x in vals], [v(x) for x in vals])
P("tERR(nper)", "clock", "clock", "ps", ex("(1 + 0.68*ln(n)) * tJIT(per)min"), ex("(1 + 0.68*ln(n)) * tJIT(per)max"), [24],
  n_range="13..50", desc="Cumulative error across n = 13..50 cycles (formula row)")

# ------------------------------------------------------------ data timing
P("tDQSQ", "data", "data", "ps", None, [v(x) for x in (200, 150, 125, 100, 85, 75)], [13])
P("tQH", "data", "data", "tCK(avg)", v(0.38), None, [13, "g"])
P("tLZ(DQ)", "data", "data", "ps", [v(-x) for x in (800, 600, 500, 450, 390, 360)], [v(x) for x in (400, 300, 250, 225, 195, 180)], [13, 14, "f"])
P("tHZ(DQ)", "data", "data", "ps", None, [v(x) for x in (400, 300, 250, 225, 195, 180)], [13, 14, "f"])
P("tDIPW", "data", "data", "ps", [v(x) for x in (600, 490, 400, 360, 320, 280)], None, [28], desc="DQ and DM input pulse width for each input")

DS = "Data setup to DQS referenced to Vih(ac)/Vil(ac)"
for gi, x in ((0, 75), (1, 25)):
    raw("tDS(base)", DS + ", AC175 threshold", "data", gi, f"{T68} (p.168), 13.6 Table 76 (p.191)", "ps", v(x), ["d", 17], option="AC175", slew_ref="1V/ns DQ, 2V/ns DQS")
for gi, x in ((0, 125), (1, 75), (2, 30), (3, 10)):
    raw("tDS(base)", DS + ", AC150 threshold", "data", gi, f"{T68} (p.168), 13.6 Table 76 (p.191)", "ps", v(x), ["d", 17], option="AC150", slew_ref="1V/ns DQ, 2V/ns DQS")
for gi, x in ((0, 165), (1, 115), (2, 60), (3, 40)):
    raw("tDS(base)", DS + ", AC135 threshold (optional in DDR3 SDRAM)", "data", gi, "JESD79-3F 13.6 Table 76 (p.191)", "ps", v(x), ["2", 3], option="AC135", slew_ref="1V/ns DQ, 2V/ns DQS")
for gi, x in ((4, 68), (5, 53)):
    raw("tDS(base)", DS + ", AC135 threshold", "data", gi, "JESD79-3F 13.2 Table 69 (p.175), 13.6 Table 76 (p.191)", "ps", v(x), ["d", 17], option="AC135", slew_ref="2V/ns DQ, 4V/ns DQS")
for gi, x in ((0, 150), (1, 100), (2, 65), (3, 45)):
    raw("tDH(base)", "Data hold from DQS referenced to Vih(dc)/Vil(dc), DC100", "data", gi, f"{T68} (p.168), 13.6 Table 76 (p.191)", "ps", v(x), ["d", 17], option="DC100", slew_ref="1V/ns DQ, 2V/ns DQS")
for gi, x in ((4, 70), (5, 55)):
    raw("tDH(base)", "Data hold from DQS, DC100", "data", gi, "JESD79-3F 13.6 Table 76 (p.191); Table 69 (p.175) prints '-' for this cell", "ps", v(x), ["1"], option="DC100", slew_ref="2V/ns DQ, 4V/ns DQS")

# ------------------------------------------------------------ strobe timing
P("tRPRE", "strobe", "strobe", "tCK(avg)", v(0.9), {"see_note": 19}, [13, 19, "g"])
P("tRPST", "strobe", "strobe", "tCK(avg)", v(0.3), {"see_note": 11}, [11, 13, "g"])
P("tQSH", "strobe", "strobe", "tCK(avg)", [v(x) for x in (0.38, 0.38, 0.40, 0.40, 0.4, 0.4)], None, [13, "g"])
P("tQSL", "strobe", "strobe", "tCK(avg)", [v(x) for x in (0.38, 0.38, 0.40, 0.40, 0.4, 0.4)], None, [13, "g"])
P("tWPRE", "strobe", "strobe", "tCK(avg)", v(0.9), None, [1])
P("tWPST", "strobe", "strobe", "tCK(avg)", v(0.3), None, [1])
P("tDQSCK", "strobe", "strobe", "ps", [v(-x) for x in (400, 300, 255, 225, 195, 180)], [v(x) for x in (400, 300, 255, 225, 195, 180)], [13, "f"])
P("tLZ(DQS)", "strobe", "strobe", "ps", [v(-x) for x in (800, 600, 500, 450, 390, 360)], [v(x) for x in (400, 300, 250, 225, 195, 180)], [13, 14, "f"],
  desc="DQS and DQS# low-impedance time (referenced from RL - 1)")
P("tHZ(DQS)", "strobe", "strobe", "ps", None, [v(x) for x in (400, 300, 250, 225, 195, 180)], [13, 14, "f"],
  desc="DQS and DQS# high-impedance time (referenced from RL + BL/2)")
P("tDQSL", "strobe", "strobe", "tCK(avg)", v(0.45), v(0.55), [29, 31])
P("tDQSH", "strobe", "strobe", "tCK(avg)", v(0.45), v(0.55), [30, 31])
P("tDQSS", "strobe", "strobe", "tCK(avg)", [v(-x) for x in (0.25, 0.25, 0.25, 0.27, 0.27, 0.27)], [v(x) for x in (0.25, 0.25, 0.25, 0.27, 0.27, 0.27)], ["c"])
P("tDSS", "strobe", "strobe", "tCK(avg)", [v(x) for x in (0.2, 0.2, 0.2, 0.18, 0.18, 0.18)], None, ["c", 32])
P("tDSH", "strobe", "strobe", "tCK(avg)", [v(x) for x in (0.2, 0.2, 0.2, 0.18, 0.18, 0.18)], None, ["c", 32])

# ------------------------------------------------------------ command and address
P("tDLLK", "cmd", "cmd", "nCK", v(512))
P("tRTP", "cmd", "cmd", "", mx(4, 7.5), None, ["e"], desc="Internal READ to PRECHARGE delay")
P("tWTR", "cmd", "cmd", "", mx(4, 7.5), None, ["e", 18], desc="Delay from start of internal write transaction to internal read command")
P("tWR", "cmd", "cmd", "ns", v(15), None, ["e", 18], desc="Write recovery time")
P("tMRD", "cmd", "cmd", "nCK", v(4))
P("tMOD", "cmd", "cmd", "", mx(12, 15), None)
P("tCCD", "cmd", "cmd", "nCK", v(4), None, desc="CAS# to CAS# command delay")
P("tDAL(min)", "cmd", "cmd", "nCK", ex("WR + roundup(tRP / tCK(avg))"), None, desc="Auto precharge write recovery + precharge time")
P("tMPRR", "cmd", "cmd", "nCK", v(1), None, [22], desc="Multi-Purpose Register recovery time")
RRD1 = (10, 7.5, 6, 6, 5.0, 5.0)
RRD2 = (10, 10, 7.5, 7.5, 6.0, 6.0)
P("tRRD", "ca", "ca", "", [mx(4, x) for x in RRD1], None, ["e"], pagesize="1K", desc="ACTIVE to ACTIVE command period for 1KB page size")
P("tRRD", "ca", "ca", "", [mx(4, x) for x in RRD2], None, ["e"], pagesize="2K", desc="ACTIVE to ACTIVE command period for 2KB page size")
P("tFAW", "ca", "ca", "ns", [v(x) for x in (40, 37.5, 30, 30, 27, 25)], None, ["e"], pagesize="1K", desc="Four activate window for 1KB page size")
P("tFAW", "ca", "ca", "ns", [v(x) for x in (50, 50, 45, 40, 35, 35)], None, ["e"], pagesize="2K", desc="Four activate window for 2KB page size")
CA = "Command and address setup to CK referenced to Vih(ac)/Vil(ac)"
for gi, x in ((0, 200), (1, 125), (2, 65), (3, 45)):
    raw("tIS(base)", CA + ", AC175 threshold", "ca", gi, f"{T68} (p.169), 13.5 Table 70 (p.182)", "ps", v(x), ["b", 16], option="AC175", slew_ref="1V/ns CMD/ADD, 2V/ns CK")
for gi, x in ((0, 350), (1, 275), (2, 190), (3, 170)):
    raw("tIS(base)", CA + ", AC150 threshold", "ca", gi, f"{T68} (p.169), 13.5 Table 70 (p.182)", "ps", v(x), ["b", 16, 27], option="AC150", slew_ref="1V/ns CMD/ADD, 2V/ns CK")
for gi, x in ((4, 65), (5, 60)):
    raw("tIS(base)", CA + ", AC135 threshold (Table 70 only; Table 69 prints '-' for the AC150 row)", "ca", gi, "JESD79-3F 13.5 Table 70 (p.182)", "ps", v(x), ["b", 16], option="AC135", slew_ref="1V/ns CMD/ADD, 2V/ns CK")
for gi, x in ((4, 150), (5, 135)):
    raw("tIS(base)", CA + ", AC125 threshold", "ca", gi, f"{T69} (p.177), 13.5 Table 70 (p.182)", "ps", v(x), ["b", 16, 27], option="AC125", slew_ref="1V/ns CMD/ADD, 2V/ns CK")
for gi, x in enumerate((275, 200, 140, 120, 100, 95)):
    raw("tIH(base)", "Command and address hold from CK referenced to Vih(dc)/Vil(dc), DC100", "ca", gi, f"{T68 if gi < 4 else T69} ({PG68['ca'] if gi < 4 else PG69['ca']}), 13.5 Table 70 (p.182)", "ps", v(x), ["b", 16], option="DC100", slew_ref="1V/ns CMD/ADD, 2V/ns CK")
P("tIPW", "ca", "ca", "ps", [v(x) for x in (900, 780, 620, 560, 535, 470)], None, [28], desc="Control and address input pulse width for each input")

# ------------------------------------------------------------ calibration, reset, self refresh
P("tZQinit", "cal", "cal", "", mx(512, 640), None, desc="Power-up and RESET calibration time")
P("tZQoper", "cal", "cal", "", mx(256, 320), None, desc="Normal operation full calibration time")
P("tZQCS", "cal", "cal", "", mx(64, 80), None, [23], desc="Normal operation short calibration time")
P("tXPR", "rst", "rst", "", mxe(5, "tRFC(min) + 10ns"), None, desc="Exit reset from CKE HIGH to a valid command")
P("tXS", "sr", "sr", "", mxe(5, "tRFC(min) + 10ns"), None, desc="Exit self refresh to commands not requiring a locked DLL")
P("tXSDLL", "sr", "sr", "nCK", ex("tDLLK(min)"), None, desc="Exit self refresh to commands requiring a locked DLL")
P("tCKESR", "sr", "sr", "", ex("tCKE(min) + 1nCK"), None, desc="Minimum CKE low width for self refresh entry to exit timing")
P("tCKSRE", "sr", "sr", "", mx(5, 10), None, desc="Valid clock requirement after SRE or PDE")
P("tCKSRX", "sr", "sr", "", mx(5, 10), None, desc="Valid clock requirement before SRX, PDX or reset exit")

# ------------------------------------------------------------ power down
P("tXP", "pd", "pd", "", [mx(3, x) for x in (7.5, 7.5, 6, 6, 6, 6)], None,
  desc="Exit power down with DLL on to any valid command; exit precharge power down with DLL frozen to commands not requiring a locked DLL")
P("tXPDLL", "pd", "pd", "", mx(10, 24), None, [2], desc="Exit precharge power down with DLL frozen to commands requiring a locked DLL")
P("tCKE", "pd", "pd", "", [mx(3, x) for x in (7.5, 5.625, 5.625, 5, 5, 5)], None, desc="CKE minimum pulse width")
P("tCPDED", "pd", "pd", "nCK", [v(x) for x in (1, 1, 1, 1, 2, 2)], None, desc="Command pass disable delay")
P("tPD", "pd", "pd", "", ex("tCKE(min)"), ex("9 * tREFI"), [15], desc="Power down entry to exit timing")
P("tACTPDEN", "pd", "pd", "nCK", [v(x) for x in (1, 1, 1, 1, 1, 2)], None, [20], desc="Timing of ACT command to power down entry")
P("tPRPDEN", "pd", "pd", "nCK", [v(x) for x in (1, 1, 1, 1, 1, 2)], None, [20], desc="Timing of PRE or PREA command to power down entry")
P("tRDPDEN", "pd", "pd", "nCK", ex("RL + 4 + 1"), None, desc="Timing of RD/RDA command to power down entry")
P("tWRPDEN", "pd", "pd", "nCK", ex("WL + 4 + (tWR / tCK(avg))"), None, [9], variant_burst="BL8OTF,BL8MRS,BC4OTF", desc="Timing of WR command to power down entry (BL8OTF, BL8MRS, BC4OTF)")
P("tWRAPDEN", "pd", "pd", "nCK", ex("WL + 4 + WR + 1"), None, [10], variant_burst="BL8OTF,BL8MRS,BC4OTF", desc="Timing of WRA command to power down entry (BL8OTF, BL8MRS, BC4OTF)")
P("tWRPBC4DEN", "pd", "pd", "nCK", ex("WL + 2 + (tWR / tCK(avg))"), None, [9], variant_burst="BC4MRS", name_printed="tWRPDEN", desc="Timing of WR command to power down entry (BC4MRS)")
P("tWRAPBC4DEN", "pd", "pd", "nCK", ex("WL + 2 + WR + 1"), None, [10], variant_burst="BC4MRS", name_printed="tWRAPDEN", desc="Timing of WRA command to power down entry (BC4MRS)")
P("tREFPDEN", "pd", "pd", "nCK", [v(x) for x in (1, 1, 1, 1, 1, 2)], None, [20, 21], desc="Timing of REF command to power down entry")
P("tMRSPDEN", "pd", "pd", "", ex("tMOD(min)"), None, desc="Timing of MRS command to power down entry")

# ------------------------------------------------------------ ODT
P("ODTLon", "odt", "odt", "nCK", ex("WL - 2 = CWL + AL - 2"), None, desc="ODT turn on latency")
P("ODTLoff", "odt", "odt", "nCK", ex("WL - 2 = CWL + AL - 2"), None, desc="ODT turn off latency")
P("ODTH4", "odt", "odt", "nCK", v(4), None, desc="ODT high time without write command or with write command and BC4")
P("ODTH8", "odt", "odt", "nCK", v(6), None, desc="ODT high time with write command and BL8")
P("tAONPD", "odt", "odt", "ns", v(2), v(8.5), desc="Asynchronous RTT turn-on delay (power down with DLL frozen)")
P("tAOFPD", "odt", "odt", "ns", v(2), v(8.5), desc="Asynchronous RTT turn-off delay (power down with DLL frozen)")
P("tAON", "odt", "odt", "ps", [v(-x) for x in (400, 300, 250, 225, 195, 180)], [v(x) for x in (400, 300, 250, 225, 195, 180)], [7, "f"], desc="RTT turn-on")
P("tAOF", "odt", "odt", "tCK(avg)", v(0.3), v(0.7), [8, "f"], desc="RTT_Nom and RTT_WR turn-off time from ODTLoff reference")
P("tADC", "odt", "odt", "tCK(avg)", v(0.3), v(0.7), ["f"], desc="RTT dynamic change skew")
P("tANPD", "odt", "odt", "nCK", ex("WL - 1"), None, src="JESD79-3F 5.4.2 (p.100)", desc="Start of the synchronous/asynchronous ODT transition period before PD entry/exit")

# ------------------------------------------------------------ write leveling
P("tWLMRD", "wl", "wl", "nCK", v(40), None, [3], desc="First DQS/DQS# rising edge after write leveling mode is programmed")
P("tWLDQSEN", "wl", "wl", "nCK", v(25), None, [3], desc="DQS/DQS# delay after write leveling mode is programmed")
P("tWLS", "wl", "wl", "ps", [v(x) for x in (325, 245, 195, 165, 140, 125)], None, desc="Write leveling setup time from rising CK crossing to rising DQS crossing")
P("tWLH", "wl", "wl", "ps", [v(x) for x in (325, 245, 195, 165, 140, 125)], None, desc="Write leveling hold time from rising DQS crossing to rising CK crossing")
P("tWLO", "wl", "wl", "ns", v(0), [v(x) for x in (9, 9, 9, 7.5, 7.5, 7.5)], desc="Write leveling output delay")
P("tWLOE", "wl", "wl", "ns", v(0), v(2), desc="Write leveling output error")

# ------------------------------------------------------------ initialization (section 3.3) and refresh (Table 61)
S331 = "JESD79-3F 3.3.1 (p.19)"
S332 = "JESD79-3F 3.3.2 (p.21)"
def I(name, desc, mn, unit, src):
    for gi in range(6):
        raw(name, desc, "init", gi, src, unit, mn)
I("tPW_RESET", "RESET# low at power-up with stable power", v(200), "us", S331 + " step 1")
I("tPW_RESET(stable)", "RESET# low for a reset at stable power", v(100), "ns", S332 + " step 1")
I("tRESET_to_CKE", "RESET# high to CKE active", v(500), "us", S331 + " step 2")
I("tCKE_before_RESET", "CKE low before RESET# is de-asserted", v(10), "ns", S331 + " step 1")
I("tCK_stable", "Clock stable before CKE goes active", mx(5, 10), "", S331 + " step 3 (10 ns or 5 tCK, whichever is larger)")
DENS = {"512Mb": 90, "1Gb": 110, "2Gb": 160, "4Gb": 260, "8Gb": 350}
for d, ns in DENS.items():
    for gi in range(6):
        raw("tRFC(min)", "REF command to ACT or REF command time", "rfc", gi, "JESD79-3F 12.2 Table 61 (p.156)", "ns", v(ns), density=d)
for gi in range(6):
    raw("tREFI", "Average periodic refresh interval, 0 C <= TCASE <= 85 C", "rfc", gi, "JESD79-3F 12.2 Table 61 (p.156)", "us", v(7.8), temp="normal")
    raw("tREFI", "Average periodic refresh interval, 85 C < TCASE <= 95 C", "rfc", gi, "JESD79-3F 12.2 Table 61 (p.156); 6.2 Table 21 note 3a (p.109)", "us", v(3.9), [1], temp="extended")

UNRESOLVED = [
    "Table 68/69 are rotated pages: the printed page headers fall inside the row list of the text extraction, so every row is attributed to the table's page range (pp.167-173 / pp.174-179) rather than a single page; cell counts were checked against the page renderings.",
    "tCK(abs) prints min/max as tCK(avg)min + tJIT(per)min / tCK(avg)max + tJIT(per)max; recorded as an expression. tJIT(duty) prints '-' for every grade (no limit); no row emitted.",
    "tDH(base) DC100 at DDR3-1866/2133: Table 69 (p.175) prints '-' while Table 76 (p.191) gives 70 / 55 ps at the 2 V/ns DQ / 4 V/ns DQS reference; the Table 76 values are used. tDS(base) AC150 at 1866/2133 prints '-' (not defined).",
    "tIS(base) AC135 for DDR3-1866/2133 exists only in Table 70 (p.182: 65 / 60 ps); Table 69 prints '-' on the AC150 row and 150 / 135 ps on the AC125 row. Table 73 is titled 'Alternate AC135' but its banner says 'Alternate AC125 Threshold -> ... +135mV' (a misprint of AC135).",
    "Table 79 is labelled 'DQS Slew rate' on the rows and 'DQS, DQS# Differential Slew Rate' on the columns; the boxed zero cell (row 2.0, column 4.0) and 13.6.1 (2 V/ns DQ, 4 V/ns DQS reference) show rows = DQ slew, columns = DQS differential slew. Recorded that way.",
    "tWRPDEN / tWRAPDEN are printed twice (BL8OTF/BL8MRS/BC4OTF and BC4MRS); the BC4MRS variants are named tWRPBC4DEN / tWRAPBC4DEN here (the printed symbol is tWRPDEN / tWRAPDEN). WR is the MR0 value (note 10); tWR/tCK(avg) is rounded up (note 9).",
    "tPD max is 9 * tREFI (printed) while 4.17.1 says 'limited by 9 times tREFI of the device'; tREFI depends on TOPER (note 15).",
    "tCPDED is 1 nCK for 800-1600 and 2 nCK for 1866/2133; tACTPDEN / tPRPDEN / tREFPDEN are 1 nCK except 2 nCK at DDR3-2133 only.",
    "Specific Note e (13.3) defines tnPARAM = RU{tPARAM / tCK(avg)}: a plain round-up with no correction factor; the model uses exact integer arithmetic on the tCK(avg) in ps supplied by the user ('defined here').",
    "Table 68/69 note 12 ('output timing deratings ... t.b.d.') leaves the jitter derating of output timings undefined; the model produces output timings at their nominal value.",
    "tRFC(min) has one column per density (Table 61, 512Mb..8Gb) and no per-speed-bin variation; repeated for every grade. tXPR / tXS use tRFC(min) of the device density.",
]

with open(OUT, "w") as f:
    f.write("# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD79-3F for internal use; the specification itself is not reproduced.\n")
    f.write("unresolved = [\n")
    for u in UNRESOLVED:
        f.write("  " + json.dumps(u) + ",\n")
    f.write("]\n\n[meta]\n")
    f.write('source = "JEDEC JESD79-3F (July 2012; the PDF metadata title reads JESD79-3D): section 13 Tables 68 (DDR3-800..1600) and 69 (DDR3-1866/2133), 12.2 Table 61, 3.3, 5, 13.5 Table 70, 13.6 Table 76"\n')
    f.write("grades = " + fmt(GR) + "\n")
    f.write('row_schema = "one [[param]] per (name, speed grade, variant); keys: name, desc, group, grade, [pagesize | density | temp | option | variant_burst], min, max, unit, notes, src"\n')
    f.write('absent_min_max = "a missing min or max key means the cell printed a dash (no limit / not specified)"\n')
    f.write('unit_semantics = "unit is the printed units column; the structured form is authoritative"\n\n')
    for r in rows:
        f.write("[[param]]\n")
        for k, val in r.items():
            f.write(f"{k} = {fmt(val)}\n")
        f.write("\n")
print(len(rows), "rows")
