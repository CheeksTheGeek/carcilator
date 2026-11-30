#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generates docs/ref/hbm3/{timing,vendor_profile,commands,mode_registers}.toml and crates/hbm3/src/generated.rs.

Source: JEDEC JESD238B.01 (HBM3 DRAM, April 2025) sections 5, 6.3.1, 10 (Tables 92/93), 4.1 (Table 7); values transcribed
inline (the specification is not reproduced). Differences to the original JESD238 (2022) are recorded per row (`rev_a`).
Usage: python3 -I tools/hbm3/gen_ref.py <repo root>
"""
import json
import sys

ROOT = sys.argv[1] if len(sys.argv) > 1 else "."
SPEC = "JESD238B.01"

RATES = [4.8, 5.2, 5.6, 6.0, 6.4, 6.8, 7.2, 7.6, 8.0]
FCK = [1200, 1300, 1400, 1500, 1600, 1700, 1800, 1900, 2000]
TCK_MIN_PS = [833, 769, 714, 667, 625, 588, 556, 526, 500]
TWDQS_MIN_PS = [416, 385, 357, 333, 312, 294, 278, 263, 250]
TIS = [92, 85, 79, 73, 69, 65, 61, 58, 55]
TCIPW = [292, 269, 250, 233, 219, 206, 195, 184, 175]

# per-channel density (Gb) -> tRFCab (ns) per Table 93 (None = TBD in the printed table)
TRFCAB = {  # (die Gb, stack height) -> (Gb per channel, ns)
    (8, 4): (2, None), (8, 8): (4, 260), (8, 12): (6, 310), (8, 16): (8, 350),
    (16, 4): (4, 260), (16, 8): (8, 350), (16, 12): (12, 410), (16, 16): (16, 450),
    (24, 4): (6, 310), (24, 8): (12, 410), (24, 12): (18, 450), (24, 16): (24, None),
    (32, 4): (8, None), (32, 8): (16, None), (32, 12): (24, None), (32, 16): (32, None),
}
TRFCPB = {8: None, 16: 200, 24: 240, 32: None}  # per die Gb, ns


def fmt(x):
    if isinstance(x, bool):
        return "true" if x else "false"
    if isinstance(x, (int, float)):
        return repr(x)
    if isinstance(x, str):
        return json.dumps(x, ensure_ascii=False)
    if isinstance(x, list):
        return "[" + ", ".join(fmt(i) for i in x) + "]"
    if isinstance(x, dict):
        return "{ " + ", ".join(f"{k} = {fmt(i)}" for k, i in x.items()) + " }"
    raise TypeError(x)


HDR = "# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD238B.01 for internal use; the specification itself is not reproduced.\n"


def write_rows(path, header, tables):
    with open(path, "w") as f:
        f.write(HDR + header)
        for tname, rows in tables:
            for r in rows:
                f.write(f"\n[[{tname}]]\n")
                for k, v in r.items():
                    f.write(f"{k} = {fmt(v)}\n")


# ---------------------------------------------------------------------------------------------------- timing.toml
params = []  # one row per (name, rate)


def P(name, group, unit, src, mn=None, mx=None, rates=range(9), notes=(), rev_a=None, desc=None, vendor=False):
    for gi in rates:
        r = {"name": name, "group": group, "rate_gbps": RATES[gi]}
        if desc:
            r["desc"] = desc
        pick = lambda x: x[gi] if isinstance(x, list) else x
        m, M = pick(mn), pick(mx)
        if m is not None:
            r["min"] = m
        if M is not None:
            r["max"] = M
        if vendor:
            r["vendor_specific"] = True
        r["unit"] = unit
        r["notes"] = list(notes)
        if rev_a:
            r["rev_a"] = rev_a
        r["src"] = src
        params.append(r)


T92 = f"{SPEC} §10 Table 92 (p.160-163)"
T93 = f"{SPEC} §10 Table 93 (p.164-168)"
P("fCK", "CK", "MHz", T92, 50, FCK)
P("tCK", "CK", "ps", T92, TCK_MIN_PS, 20000, notes=[4], desc="tCK(avg) range; printed in ns")
P("tCH(abs)", "CK", "tCK", T92, 0.45, 0.55, notes=[40])
P("tCL(abs)", "CK", "tCK", T92, 0.45, 0.55, notes=[40])
P("tIS", "CA", "ps", T92, TIS, notes=[5])
P("tIH", "CA", "ps", T92, TIS, notes=[5])
P("tCIPW", "CA", "ps", T92, TCIPW, notes=[27])
P("tWDQS", "WDQS", "ps", T92, TWDQS_MIN_PS, 10000, notes=[41], desc="WDQS period; printed in ns")
P("tWQSH(avg)", "WDQS", "tWDQS", T92, 0.47, 0.53, notes=[42])
P("tWQSL(avg)", "WDQS", "tWDQS", T92, 0.47, 0.53, notes=[42])
P("tWQSH(abs)", "WDQS", "tWDQS", T92, 0.45, 0.55, notes=[43])
P("tWQSL(abs)", "WDQS", "tWDQS", T92, 0.45, 0.55, notes=[43])
P("tDIPW", "DQ", "UI", T92, 0.55, notes=[27])
P("tDIVW", "DQ", "UI", T92, 0.30, desc="Rx timing window with PSIJ")
P("tWDQS2DQ_I", "DQ", "ps", T92, 150, 900, notes=[33, 34, 45], rev_a="JESD238 (2022) prints min 300 ps")
P("tWDQS2DQ_I_VOLT", "DQ", "ps/mV", T92, None, 0.8, notes=[34, 46])
P("tWDQS2DQ_I_TEMP", "DQ", "ps/C", T92, None, 0.4, notes=[34, 46, 47])
P("tDQ2DQtra_I", "DQ", "ps", T92, None, 10)
P("tDQ2DQter_I", "DQ", "ps", T92, None, 40, rev_a="JESD238 (2022) prints 30 ps")
P("tQSH", "RDQS", "tWDQS", T92, {"expr": "tWQSH(abs) - 0.08"}, notes=[6, 38])
P("tQSL", "RDQS", "tWDQS", T92, {"expr": "tWQSL(abs) - 0.08"}, notes=[6, 39])
P("tQH", "RDQS", "tWDQS", T92, {"expr": "Min(tQSH, tQSL)"}, notes=[6])
P("tQW", "RDQS", "UI", T92, {"expr": "Min(tQSH, tQSL) - 0.07"}, notes=[6])
P("tDQSQtra", "RDQS", "ps", T92, None, 20, notes=[6])
P("tDQ2DQtra_O", "RDQS", "ps", T92, None, 10, notes=[6])
P("tDQ2DQter_O", "RDQS", "ps", T92, None, 30, notes=[6])
P("tWDQS2DQ_O", "RDQS", "ns", T92, 0.5, 2.5, notes=[6, 33, 35])
P("tWDQS2DQ_O_VOLT", "RDQS", "ps/mV", T92, None, 2.5, notes=[35, 46])
P("tWDQS2DQ_O_TEMP", "RDQS", "ps/C", T92, None, 1.0, notes=[35, 46, 47])
P("tLZ", "RDQS", "ns", T92, {"expr": "tWDQS2DQ_O(min) - tQH(min)"}, {"expr": "tWDQS2DQ_O(max) + tDQSQtra(max)"}, notes=[6])
P("tHZ", "RDQS", "ns", T92, {"expr": "tWDQS2DQ_O(min)"}, {"expr": "tWDQS2DQ_O(max) + tDQSQtra(max)"}, notes=[6])
# Table 93: all rates share one column
# row access (blank cells = vendor specific, see vendor_profile.toml)
P("tRC", "row", "ns", T93, vendor=True)
P("tRAS", "row", "ns", T93, None, {"expr": "9 x tREFI"}, notes=[7], vendor=True, desc="min blank; also programmed in nCK in MR4")
P("tRCDRD", "row", "ns", T93, vendor=True)
P("tRCDWR", "row", "ns", T93, vendor=True)
P("tRRDL", "row", "ns", T93, notes=[8], vendor=True)
P("tRRDS", "row", "ns", T93, notes=[9], vendor=True)
P("tFAW", "row", "ns", T93, notes=[10], vendor=True)
P("tRTP", "row", "nCK", T93, notes=[11, 32], vendor=True, desc="also programmed in MR5")
P("tRP", "row", "ns", T93, vendor=True)
P("tWR", "row", "ns", T93, notes=[32], vendor=True, desc="also programmed in nCK in MR3")
P("tDAL", "row", "nCK", T93, {"expr": "RU(tWR/tCK) + RU(tRP/tCK)"}, notes=[12])
P("tPPD", "row", "nCK", T93, 2)
P("RAA", "row", "-", T93, vendor=True, desc="rolling accumulated ACTIVATE count; thresholds RAAIMT/RAAMMT/RAADEC are DEVICE_ID fields (Table 120)")
P("tCCDL", "column", "nCK", T93, {"rule": "max", "nck": 4, "ns": 2.5}, notes=[13, 14])
P("tCCDS", "column", "nCK", T93, 2, notes=[15, 16])
P("tCCDR", "column", "nCK", T93, notes=[17], vendor=True, desc="vendor specific, range tCCDS+1 to 2 nCK (note 17)")
P("tWTRL", "column", "nCK", T93, notes=[13], vendor=True)
P("tWTRS", "column", "nCK", T93, notes=[15], vendor=True)
P("tRTW", "column", "ns", T93, {"expr": "(RL + BL/4 - WL + 0.5) x tCK + tWDQS2DQ_O(max) - tWDQS2DQ_I(min)"}, notes=[18], desc="not a device limit: system bus turnaround")
P("tPD", "pd", "ns", T93, {"expr": "tCPDED + 6 x tCK"}, {"expr": "9 x tREFI"})
P("tXP", "pd", "ns", T93, {"rule": "max", "nck": 10, "ns": 7.5})
P("tCKPDE", "pd", "nCK", T93, {"expr": "RU(tCPDED / tCK) + 1"})
P("tCKPDX", "pd", "nCK", T93, 5)
P("tCPDED", "pd", "ns", T93, {"rule": "max", "nck": 10, "ns": 7.5}, rev_a="JESD238 (2022) prints max(5 nCK, 7.5 ns)")
P("tACTPDE", "pd", "nCK", T93, 1, notes=[19])
P("tPRPDER", "pd", "nCK", T93, 1)
P("tPRPDEF", "pd", "nCK", T93, 1.5)
P("tREFPDE", "pd", "nCK", T93, 1, notes=[19])
P("tREFPBPDE", "pd", "nCK", T93, 1, notes=[19])
P("tMRSPDE", "pd", "nCK", T93, {"expr": "tMOD(min)"})
P("tRDPDE", "pd", "nCK", T93, {"expr": "RL + PL + 2 + RU(tDQSS(max) + tWDQS2DQ_O(max) / tCK)"})
P("tWRPDE", "pd", "nCK", T93, {"expr": "WL + PL + 3 + RU(tWR / tCK)"}, notes=[20])
P("tWRAPDE", "pd", "nCK", T93, {"expr": "WL + PL + 3 + WR"}, notes=[21])
P("tCKSR", "sr", "ns", T93, {"expr": "tCPDED + 6 x tCK"})
P("tCKSRE", "sr", "nCK", T93, {"expr": "RU(tCPDED / tCK) + 1"})
P("tCKSRX", "sr", "nCK", T93, 5)
P("tRDSRE", "sr", "nCK", T93, {"expr": "RL + PL + 3"})
P("tXS", "sr", "ns", T93, {"rule": "max", "nck": 10, "ns_expr": "tRFC(min) + 10"})
P("tXSMRS", "sr", "ns", T93, {"rule": "max", "nck": 10, "ns": 15})
P("tXSMRSF", "sr", "ns", T93, vendor=True)
P("tRAASRF", "refresh", "ns", T93, notes=[29], vendor=True)
P("tRREFD", "refresh", "ns", T93, {"rule": "max", "nck": 3, "ns": 8})
P("tREFI", "refresh", "us", T93, None, 3.9, notes=[23])
P("tDQSS", "wdqs", "ps", T93, {"rule": "max", "ps": -200, "tck_frac": -0.2}, {"rule": "min", "ps": 200, "tck_frac": 0.2}, desc="min = Max(-200 ps, -0.2 tCK); max = Min(200 ps, 0.2 tCK)")
P("tWDQS2CK", "wdqs", "tCK", T93, -0.4, 0.4)
P("tWDQS2PD", "wdqs", "ns", T93, vendor=True)
P("tMOD", "misc", "nCK", T93, vendor=True)
P("tMRD", "misc", "nCK", T93, vendor=True)
P("tRDMRS", "misc", "nCK", T93, {"expr": "RL + PL + 2 + RU(tDQSS(max) + tWDQS2DQ_O(max)/tCK)"})
P("tWRMRS", "misc", "nCK", T93, {"expr": "Max(RU((tWR + tRP)/tCK), PL + RU(tPARDQ/tCK), 6)"})
P("tVREFD", "misc", "ns", T93, vendor=True)
P("tFVREFD", "misc", "ns", T93, vendor=True)
P("tPARAC", "misc", "ns", T93, notes=[25], vendor=True)
P("tPARDQ", "misc", "ns", T93, notes=[26], vendor=True)
P("tWPRE1", "wdqs", "tWDQS", T93, 2, desc="write preamble for WDQS (write)")
P("tWPRE2", "wdqs", "tWDQS", T93, 4, desc="read preamble for WDQS (read, the controller drives it)")
P("tWPST1", "wdqs", "tWDQS", T93, 2)
P("tWPST2", "wdqs", "tWDQS", T93, 2)
P("tRPRE", "rdqs", "tWDQS", T93, 2)
P("tRPST", "rdqs", "tWDQS", T93, 2)
P("fCKDCA", "dca", "MHz", T93, 1200, notes=[36])
P("tDCMM", "dca", "us", T93, 1, notes=[37])
# Table 7 initialisation (section 4.1)
T7 = f"{SPEC} §4.1 Table 7 (p.11)"
for nm, mn, mx, u in [("tINIT0", 0.01, 200, "ms"), ("tINIT1", 200, None, "us"), ("tINIT2", 10, None, "ns"), ("tINIT3", 4, None, "ms"),
                      ("tINIT4", 10, None, "nCK"), ("tINIT5", 200, None, "ns"), ("tINIT6", None, 100, "ns"), ("tPW_RESET", 1, None, "us"), ("tINIT7", 2, None, "nCK")]:
    P(nm, "init", u, T7, mn, mx, rates=[0])

# tRFC tables
refresh_rows = []
for (die, h), (gbch, ns) in TRFCAB.items():
    r = {"name": "tRFCab", "die_gb": die, "stack_high": h, "gb_per_channel": gbch, "unit": "ns", "notes": [22], "src": f"{SPEC} §10 Table 93 (p.165)"}
    if ns is None:
        r["tbd"] = True
    else:
        r["min"] = ns
    refresh_rows.append(r)
for die, ns in TRFCPB.items():
    r = {"name": "tRFCpb", "die_gb": die, "unit": "ns", "notes": [28], "src": f"{SPEC} §10 Table 93 (p.166)"}
    if ns is None:
        r["tbd"] = True
    else:
        r["min"] = ns
    refresh_rows.append(r)
for h, d in [(4, 16), (8, 32), (12, 48), (16, 64)]:
    refresh_rows.append({"name": "tREFIpb", "stack_high": h, "max": {"expr": f"tREFI / {d}"}, "unit": "us", "notes": [22, 24], "src": f"{SPEC} §10 Table 93 (p.166)"})

notes = {
    1: "AC timing parameters apply to each channel independently.", 2: "Speed bins are examples; vendors may define others and scale.",
    4: "tCK is the average over any 1000 cycle window.", 7: "Auto precharge is held until tRAS(min) or the MR4 RAS clocks elapsed.",
    11: "READ and PRECHARGE to the same bank.", 12: "tDAL = RU(tWR/tCK) + RU(tRP/tCK).", 17: "tCCDR(min) vendor specific, range tCCDS+1 to 2 nCK.",
    18: "tRTW is a system bus turnaround, not a device limit.", 23: "At most 8 REFRESH commands postponed: 9 x tREFI maximum interval.",
    32: "PRECHARGE may be on a rising or falling edge: add 0.5 tCK to the nCK of tRTP/tWR.",
}
with open(f"{ROOT}/docs/ref/hbm3/timing.toml", "w") as f:
    f.write(HDR)
    f.write("# Generated by tools/hbm3/gen_ref.py. One [[param]] per (name, data rate); `vendor_specific = true` = the printed cell is EMPTY or '-' in the\n"
            "# specification (the value is in the vendor datasheet; the model takes it from the vendor profile, docs/ref/hbm3/vendor_profile.toml, which is DEFINED HERE).\n")
    f.write(f'\n[meta]\nsource = "{SPEC} (April 2025) §10 Tables 92/93, §4.1 Table 7; differences to JESD238 (2022) in key rev_a"\nrates_gbps = {fmt(RATES)}\n')
    f.write("rounding = \"row timings tRAS/tRTP/tWR/tRP: N = 0.5 x RU(2 x t / tCK) (§6.3.2.4); everything else RU(t / tCK)\"\n")
    f.write("\n[notes]\n")
    for k, v in notes.items():
        f.write(f"n{k} = {fmt(v)}\n")
    for r in params:
        f.write("\n[[param]]\n")
        for k, v in r.items():
            f.write(f"{k} = {fmt(v)}\n")
    for r in refresh_rows:
        f.write("\n[[density_param]]\n")
        for k, v in r.items():
            f.write(f"{k} = {fmt(v)}\n")

# ---------------------------------------------------------------------------------------------------- vendor_profile.toml
# DEFINED HERE: JESD238B.01 Table 93 leaves these cells empty; the standard says the vendor datasheet supplies them. The values below are
# chosen for the model (round numbers, legal against every printed relation: MR ranges of Tables 14-16, tCCDR note 17, tRC >= tRAS + tRP) and are
# NOT any vendor's. A user configuring a real part overrides them (`hbm3::Config::vendor`).
VP = [  # name, value, unit, relation / why
    ("tRAS", 30.0, "ns", "min; must fit MR4 RAS (4..63 nCK) at every data rate (63 x 0.5 ns = 31.5 ns at 8 Gb/s)"),
    ("tRP", 14.0, "ns", ""), ("tRC", 48.0, "ns", "> tRAS + tRP so that tRC binds on its own"), ("tRCDRD", 14.0, "ns", ""), ("tRCDWR", 10.0, "ns", ""),
    ("tRRDL", 4.0, "ns", ""), ("tRRDS", 2.0, "ns", ""), ("tFAW", 16.0, "ns", "no more than 4 ACT/REFpb in tFAW (note 10)"),
    ("tRTP", 4, "nCK", "MR5 range 2..15"), ("tWR", 14.0, "ns", "MR3 WR >= RU(tWR/tCK)"),
    ("tCCDR", 3, "nCK", "note 17: tCCDS+1 to 2 nCK supported range; vendor datasheet; 3 = tCCDS+1"),
    ("tWTRL", 8, "nCK", ""), ("tWTRS", 3, "nCK", ""),
    ("tMOD", 24, "nCK", ""), ("tMRD", 8, "nCK", ""),
    ("tVREFD", 10.0, "ns", ""), ("tFVREFD", 100.0, "ns", ""),
    ("tPARAC", 2.0, "ns", "output delay of AERR; 1 nCK nominal pulse (note 25)"), ("tPARDQ", 2.0, "ns", "output delay of DERR (note 26)"),
    ("tXSMRSF", 1000.0, "ns", "exit self refresh to MRS after a frequency change"),
    ("tRAASRF", 1000.0, "ns", "minimum self refresh time for RAA reset (RFM parts only)"),
    ("tWDQS2PD", 5.0, "ns", "CK to phase detector output delay"),
    ("tRFCab_tbd", 350.0, "ns", "used when the printed tRFCab of the configured density is TBD"),
    ("tRFCpb_tbd", 200.0, "ns", "used when the printed tRFCpb of the configured density is TBD"),
    ("RAAIMT", 32, "ACT", "DEVICE_ID RAAIMT code 000 (Table 120)"), ("RAAMMT_x", 3, "x RAAIMT", "code 00"), ("RAADEC_x", 1.0, "x RAAIMT", "code 0"),
]
with open(f"{ROOT}/docs/ref/hbm3/vendor_profile.toml", "w") as f:
    f.write(HDR)
    f.write("# DEFINED HERE (not from the specification): JESD238B.01 Table 93 prints these cells empty (vendor datasheet values). Generated by tools/hbm3/gen_ref.py.\n")
    for n, v, u, why in VP:
        f.write(f"\n[[vendor_default]]\nname = {fmt(n)}\nvalue = {fmt(v)}\nunit = {fmt(u)}\ndefined_here = true\nwhy = {fmt(why)}\n")

# ---------------------------------------------------------------------------------------------------- commands.toml
ROW = f"{SPEC} §6.3.1 Table 30 (p.35)"
COL = f"{SPEC} §6.3.1 Table 31 (p.36)"
rows = [
    ("RNOP", "Row No Operation", "R or F", "H H H H V V V V V V", ""),
    ("ACT", "Activate", "R", "L H H PC SID0 SID1 BA0 BA1 BA2 BA3", "beat 1 of 3"),
    ("ACT", "Activate", "F", "H H RA8 RA9 RA10 RA11 RA12 RA13 RA14 V", "beat 2 of 3"),
    ("ACT", "Activate", "R", "H H RA0 RA1 RA2 RA3 RA4 RA5 RA6 RA7", "beat 3 of 3 (timing reference edge)"),
    ("PREpb", "Precharge", "R or F", "H L L PC SID0 SID1 BA0 BA1 BA2 BA3", ""),
    ("PREab", "Precharge All", "R or F", "H L H PC V V V V V V", ""),
    ("REFpb", "Per-Bank Refresh", "R", "L L L PC SID0 SID1 BA0 BA1 BA2 BA3", ""),
    ("REFab", "All-Bank Refresh", "R", "H H L PC V V V V L V", ""),
    ("RFMpb", "Per-Bank Refresh Management", "R", "L L H PC SID0 SID1 BA0 BA1 BA2 BA3", "note 7"),
    ("RFMab", "All-Bank Refresh Management", "R", "H H L PC V V V V H V", "note 7"),
    ("PDE", "Power-Down Entry", "R", "L H L H V V V V V V", ""),
    ("PDE", "Power-Down Entry", "F", "L H L H V V V V V V", ""),
    ("SRE", "Self Refresh Entry", "R", "L H L L V V V V V V", ""),
    ("SRE", "Self Refresh Entry", "F", "L H L L V V V V V V", ""),
    ("PDX/SRX", "Power-Down / Self Refresh Exit", "R", "H H H H V V V V V V", "note 8; R0 registered HIGH"),
]
cols = [
    ("CNOP", "Column No Operation", "R", "H H H V V V V V"), ("CNOP", "Column No Operation", "F", "V V V V V V V V"),
    ("RD", "Read", "R", "H L H L PC SID0 SID1 BA0"), ("RD", "Read", "F", "BA1 BA2 BA3 CA0 CA1 CA2 CA3 CA4"),
    ("RDA", "Read with Auto Precharge", "R", "H L H H PC SID0 SID1 BA0"), ("RDA", "Read with Auto Precharge", "F", "BA1 BA2 BA3 CA0 CA1 CA2 CA3 CA4"),
    ("WR", "Write", "R", "H L L L PC SID0 SID1 BA0"), ("WR", "Write", "F", "BA1 BA2 BA3 CA0 CA1 CA2 CA3 CA4"),
    ("WRA", "Write with Auto Precharge", "R", "H L L H PC SID0 SID1 BA0"), ("WRA", "Write with Auto Precharge", "F", "BA1 BA2 BA3 CA0 CA1 CA2 CA3 CA4"),
    ("MRS", "Mode Register Set", "R", "L L L MA4 OP5 OP6 OP7 MA0"), ("MRS", "Mode Register Set", "F", "MA1 MA2 MA3 OP0 OP1 OP2 OP3 OP4"),
]
pre_opts = [("RNOP", "PREab, PREpb", "PREab, PREpb"), ("ACT", "PREpb", "PREab, PREpb"), ("PREab", "--", "PREab, PREpb"), ("PREpb", "PREpb", "PREab, PREpb"),
            ("REFab", "--", "PREab, PREpb"), ("REFpb", "PREpb", "PREab, PREpb"), ("RFMab", "--", "PREab, PREpb"), ("RFMpb", "PREpb", "PREab, PREpb")]
with open(f"{ROOT}/docs/ref/hbm3/commands.toml", "w") as f:
    f.write(HDR)
    f.write("# HBM3 command truth tables: SEPARATE row (R[9:0]) and column (C[7:0]) command buses; one [[row_command]] / [[column_command]] per clock beat\n"
            "# (R = rising CK edge, F = falling CK edge). Symbols: H/L levels, V valid (either, not floating), PC pseudo channel select, SID/BA bank, RA row,\n"
            "# CA column, MA/OP mode register address / opcode. ARFU and APAR are driven valid on every beat and omitted (note 2). All other encodings are RFU (note 4).\n")
    f.write(f'\n[meta]\nsrc_row = "{ROW}"\nsrc_col = "{COL}"\nsrc_pre = "{SPEC} §6.3.1 Table 32 (p.37)"\n')
    f.write('row_notes = ["R[9:0] valid on every beat", "parity over all pins when MR0 OP6", "PC selects the pseudo channel, the other one performs RNOP", '
            '"SID bits act as bank address bits for ACT/PREpb/REFpb/RFMpb", "RFM executes RNOP on parts not requiring RFM", "PDX/SRX: no parity at exit; RNOP/CNOP with valid parity through tXP/tXS", '
            '"ACT is 1.5 cycles: only RNOP, PREpb to a different bank, or PREab to the other PC may follow on the falling edge of the second cycle"]\n')
    for n, nm, ck, bits, nt in rows:
        f.write(f"\n[[row_command]]\nabbr = {fmt(n)}\nname = {fmt(nm)}\nclock = {fmt(ck)}\nr0_r9 = {fmt(bits.split())}\nnote = {fmt(nt)}\nsrc = {fmt(ROW)}\n")
    for n, nm, ck, bits in cols:
        f.write(f"\n[[column_command]]\nabbr = {fmt(n)}\nname = {fmt(nm)}\nclock = {fmt(ck)}\nc0_c7 = {fmt(bits.split())}\nsrc = {fmt(COL)}\n")
    for a, same, other in pre_opts:
        f.write(f"\n[[pre_slot]]\nrising_edge_command = {fmt(a)}\nsame_pc_different_bank = {fmt(same)}\ndifferent_pc_any_bank = {fmt(other)}\nsrc = {fmt(SPEC + ' §6.3.1 Table 32 (p.37)')}\n")

# ---------------------------------------------------------------------------------------------------- mode_registers.toml
MRS = [
    (0, "MR0", [("TM", "7", "0 normal; 1 vendor test mode"), ("CAPAR", "6", "0 off (default); 1 CA parity"), ("WPAR", "5", "write data parity"), ("RPAR", "4", "read data parity"),
                ("RFU", "3", "0"), ("TCSR", "2", "temperature compensated self refresh; 1 = enabled (default)"), ("WDBI", "1", "write DBI"), ("RDBI", "0", "read DBI")], "Table 11 (p.19)"),
    (1, "MR1", [("PL", "7:5", "0..4 nCK (000..100), others reserved"), ("WL", "4:0", "4..19 nCK (00100..10011), others reserved")], "Table 12 (p.19)"),
    (2, "MR2", [("RL", "7:0", "4..90 nCK (00000100..01011010), others reserved")], "Table 13 (p.20)"),
    (3, "MR3", [("WR", "7:0", "4..63 nCK; must be >= RU(tWR/tCK)")], "Table 14 (p.20)"),
    (4, "MR4", [("RAS", "7:0", "4..63 nCK; must be >= RU(tRAS/tCK)")], "Table 15 (p.20)"),
    (5, "MR5", [("RFU", "7:4", "0000"), ("RTP", "3:0", "2..15 nCK (0010..1111); must be >= RU(tRTP/tCK)")], "Table 16 (p.21)"),
    (6, "MR6", [("RFU", "7:6", "00"), ("PULLUP", "5:3", "000 8 mA, 001 10, 010 12 (default), 011 14"), ("PULLDOWN", "2:0", "same encoding")], "Table 17 (p.21)"),
    (7, "MR7", [("CATTRIP", "7", "1 = CATTRIP pin static HIGH"), ("RFU", "6", "0"), ("DWORD_MISR_CTRL", "5:3", "000 preset, 001 LFSR, 010 register, 011 MISR, 100 LFSR compare"),
                ("RFU", "2", "0"), ("DWORD_READ_MUX", "1", "0 MISR, 1 sticky bits"), ("DWORD_LOOPBACK", "0", "1 = enabled")], "Table 18 (p.22)"),
    (8, "MR8", [("RFU", "7:6", "00"), ("RFML", "5:4", "00 default, 01 A, 10 B, 11 C"), ("WDQS2CK", "3", "WDQS-to-CK training"), ("ECSLOG", "2", "ECS error log auto reset"),
                ("DCM", "1", "duty cycle monitor"), ("DA_LOCKOUT", "0", "channels a and e only; set only by power cycle")], "Table 20 (p.23)"),
    (9, "MR9", [("ECSRES", "7", "reset ECS log (self clearing)"), ("ECSCEM", "6", "CEm correction during ECS"), ("ECSSRF", "5", "auto ECS in self refresh"), ("ECSREF", "4", "auto ECS via REFab"),
                ("ECCVEC", "3", "error vector pattern CW0/CW1"), ("ECCTM", "2", "ECC engine test mode"), ("SEVR", "1", "severity reporting"), ("MD", "0", "meta data on ECC pins")], "Table 21 (p.24)"),
    (10, "MR10", [("VENDOR", "7:0", "vendor specific")], "Table 22 (p.24)"),
    (11, "MR11", [("DCA1", "7:4", "WDQS1 (PC1) duty cycle code: 0 none, 0001..0111 -1..-7, 1001..1111 +1..+7, 1000 reserved"), ("DCA0", "3:0", "WDQS0 (PC0), same")], "Table 23 (p.25)"),
    (12, "MR12", [("VENDOR", "7:0", "vendor specific")], "Table 24 (p.25)"),
    (13, "MR13", [("RFU", "7:0", "0")], "Table 25 (p.25)"),
    (14, "MR14", [("RFU", "7", "0"), ("VREFCA", "6:1", "0.18 x VDDQL + code x 0.01 x VDDQL (100000 = 0.50, default)"), ("RFU", "0", "0")], "Table 26 (p.26)"),
    (15, "MR15", [("RFU", "7", "0"), ("VREFD", "6:1", "same encoding as MR14"), ("RFU", "0", "0")], "Table 27 (p.26)"),
]
with open(f"{ROOT}/docs/ref/hbm3/mode_registers.toml", "w") as f:
    f.write(HDR)
    f.write("# HBM3 mode registers MR0..MR15 (eight bits each, common to both pseudo channels). MRS: MA[4:0] = {MA4,MA3..MA0} (MA4 must be 0), OP[7:0].\n"
            "# No defaults except where the field says so (§5): all registers must be written after power-up or reset.\n")
    f.write(f'\n[meta]\nsrc = "{SPEC} §5 Tables 10-27 (p.17-26)"\nmrs_encoding = "C-bus beat R: C3 = MA4, C4 = OP5, C5 = OP6, C6 = OP7, C7 = MA0; beat F: C0..C2 = MA1..MA3, C3..C7 = OP0..OP4 (Table 31)"\n')
    for n, nm, fields, tbl in MRS:
        for fn, bits, desc in fields:
            f.write(f"\n[[field]]\nregister = {fmt(nm)}\nma = {n}\nfield = {fmt(fn)}\nbits = {fmt(bits)}\ndesc = {fmt(desc)}\nsrc = {fmt(SPEC + ' §5 ' + tbl)}\n")

# ---------------------------------------------------------------------------------------------------- generated.rs
with open(f"{ROOT}/crates/hbm3/src/generated.rs", "w") as f:
    f.write("// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.\n// GENERATED by tools/hbm3/gen_ref.py from docs/ref/hbm3 (JESD238B.01 §10 Table 92/93). Do not edit.\n\n")
    f.write("/// One speed bin of JESD238B.01 Table 92 (the five-digit example bins; vendors may define others).\n#[derive(Clone, Copy, Debug, PartialEq)]\npub struct RateRow {\n")
    f.write("    /// Data rate in Gb/s per pin x 10.\n    pub gbps_x10: u32,\n    pub fck_max_mhz: u32,\n    /// tCK(min) in ps (the printed ns x 1000).\n    pub tck_min_ps: u32,\n    pub twdqs_min_ps: u32,\n    pub tis_ps: u32,\n    pub tih_ps: u32,\n    pub tcipw_ps: u32,\n}\n\n")
    f.write("pub const RATES: &[RateRow] = &[\n")
    for i, r in enumerate(RATES):
        f.write(f"    RateRow {{ gbps_x10: {int(round(r*10))}, fck_max_mhz: {FCK[i]}, tck_min_ps: {TCK_MIN_PS[i]}, twdqs_min_ps: {TWDQS_MIN_PS[i]}, tis_ps: {TIS[i]}, tih_ps: {TIS[i]}, tcipw_ps: {TCIPW[i]} }},\n")
    f.write("];\n\n/// tRFCab (ns) by (die Gb, stack height): `None` = TBD in the printed table.\npub const TRFCAB: &[(u32, u32, u32, Option<u32>)] = &[\n")
    for (die, h), (gbch, ns) in TRFCAB.items():
        f.write(f"    ({die}, {h}, {gbch}, {('Some(%d)' % ns) if ns else 'None'}),\n")
    f.write("];\n\n/// tRFCpb (ns) by die Gb.\npub const TRFCPB: &[(u32, Option<u32>)] = &[\n")
    for die, ns in TRFCPB.items():
        f.write(f"    ({die}, {('Some(%d)' % ns) if ns else 'None'}),\n")
    f.write("];\n")
print("ok", len(params), "param rows")
