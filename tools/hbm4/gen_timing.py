#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generates docs/ref/hbm4/timing.toml and crates/hbm4/src/generated.rs from the transcription below of
JEDEC JESD270-4A (HBM4, Nov 2025) section 10 Tables 107 and 108 and section 4.1 Table 7.

Usage: python3 -I tools/hbm4/gen_timing.py docs/ref/hbm4/timing.toml crates/hbm4/src/generated.rs

Every row: name, group, grade ("*" = every data rate), unit, status, cite, min/max (numbers) or min_expr/max_expr (the printed formula).
status = "spec"    : a value printed in the standard;
         "formula" : printed as an expression of other parameters / the mode registers;
         "vendor"  : printed as "-" (left to the vendor datasheet). The model needs a number: `[[profile]]` rows give the one
                     DEFINED HERE (docs/design/hbm4.md HD5), selectable and overridable by the user; they are not spec text.
Only short parameter names and numbers are reproduced from the specification, never its prose."""
import sys

T107 = "JESD270-4A §10 Table 107 (pp.190-193)"
T108 = "JESD270-4A §10 Table 108 (pp.194-199)"
T7 = "JESD270-4A §4.1 Table 7 (p.12)"

BINS = [4800, 5200, 5600, 6000, 6400, 6800, 7200, 7600, 8000]
G = [f"HBM4-{b}" for b in BINS]
FCK = [1200, 1300, 1400, 1500, 1600, 1700, 1800, 1900, 2000]
TCK_NS = [0.833, 0.769, 0.714, 0.667, 0.625, 0.588, 0.556, 0.526, 0.500]
TIS = [92, 85, 79, 73, 69, 65, 61, 58, 55]
TCIPW = [292, 269, 250, 233, 219, 206, 195, 184, 175]
TWDQS = [0.416, 0.385, 0.357, 0.333, 0.312, 0.295, 0.278, 0.263, 0.250]

rows = []


def R(name, group, unit, cite, grade="*", status="spec", mn=None, mx=None, mne=None, mxe=None, notes=(), desc=None):
    r = {"name": name, "group": group, "grade": grade, "unit": unit, "status": status, "cite": cite}
    if mn is not None: r["min"] = mn
    if mx is not None: r["max"] = mx
    if mne is not None: r["min_expr"] = mne
    if mxe is not None: r["max_expr"] = mxe
    r["notes"] = list(notes)
    if desc: r["desc"] = desc
    rows.append(r)


def per_bin(name, group, unit, vals_min=None, vals_max=None, notes=(), cite=T107, status="spec", mne=None, mxe=None):
    for i, g in enumerate(G):
        mn = vals_min[i] if isinstance(vals_min, list) else vals_min
        mx = vals_max[i] if isinstance(vals_max, list) else vals_max
        R(name, group, unit, cite, grade=g, status=status, mn=mn, mx=mx, mne=mne, mxe=mxe, notes=notes)


# ---------------------------------------------------------------- Table 107 (per speed bin)
per_bin("fCK", "clock", "MHz", 50, FCK)
per_bin("tCK", "clock", "ns", TCK_NS, 20.0, notes=[4])
per_bin("tCH", "clock", "tCK", 0.45, 0.55, notes=[40])
per_bin("tCL", "clock", "tCK", 0.45, 0.55, notes=[40])
per_bin("tIS", "ca", "ps", TIS, notes=[5])
per_bin("tIH", "ca", "ps", TIS, notes=[5])
per_bin("tCIPW", "ca", "ps", TCIPW, notes=[27])
per_bin("tWDQS", "wdqs", "ns", TWDQS, 10.0, notes=[41])
per_bin("tWQSH(avg)", "wdqs", "tWDQS", 0.47, 0.53, notes=[42])
per_bin("tWQSL(avg)", "wdqs", "tWDQS", 0.47, 0.53, notes=[42])
per_bin("tWQSH(abs)", "wdqs", "tWDQS", 0.45, 0.55, notes=[43])
per_bin("tWQSL(abs)", "wdqs", "tWDQS", 0.45, 0.55, notes=[43])
per_bin("tDIPW", "dq", "UI", 0.55, None, notes=[27])
per_bin("tDIVW", "dq", "UI", 0.30, None)
per_bin("tWDQS2DQ_I", "dq", "ps", 100, 650, notes=[33, 34, 45])
per_bin("tWDQS2DQ_I_VOLT", "dq", "ps/mV", None, 0.8, notes=[34, 46])
per_bin("tWDQS2DQ_I_TEMP", "dq", "ps/C", None, 0.4, notes=[34, 46, 47])
per_bin("tDQ2DQtra_I", "dq", "ps", None, 10)
per_bin("tDQ2DQter_I", "dq", "ps", None, 40)
per_bin("tQSH", "out", "tWDQS", mne="tWQSH(abs) - 0.08", notes=[6, 38], status="formula")
per_bin("tQSL", "out", "tWDQS", mne="tWQSL(abs) - 0.08", notes=[6, 39], status="formula")
per_bin("tQH", "out", "tWDQS", mne="min(tQSH, tQSL)", notes=[6], status="formula")
per_bin("tQW", "out", "UI", mne="min(tQSH, tQSL) - 0.07", notes=[6], status="formula")
per_bin("tDQSQtra", "out", "ps", None, 20, notes=[6])
per_bin("tDQ2DQtra_O", "out", "ps", None, 10, notes=[6])
per_bin("tDQ2DQter_O", "out", "ps", None, 30, notes=[6])
per_bin("tWDQS2DQ_O", "out", "ns", 0.2, 2.5, notes=[6, 33, 35])
per_bin("tWDQS2DQ_O_VOLT", "out", "ps/mV", None, 2.5, notes=[35, 46])
per_bin("tWDQS2DQ_O_TEMP", "out", "ps/C", None, 1.0, notes=[35, 46, 47])
per_bin("tLZ", "out", "ns", mne="tWDQS2DQ_O(min) - tQH(min)", mxe="tWDQS2DQ_O(max) + tDQSQtra(max)", notes=[6], status="formula")
per_bin("tHZ", "out", "ns", mne="tWDQS2DQ_O(min)", mxe="tWDQS2DQ_O(max) + tDQSQtra(max)", notes=[6], status="formula")

# ---------------------------------------------------------------- Table 108 (not per bin)
def S(name, group, unit, status="spec", mn=None, mx=None, mne=None, mxe=None, notes=(), cite=T108):
    R(name, group, unit, cite, status=status, mn=mn, mx=mx, mne=mne, mxe=mxe, notes=notes)


V = "vendor"
F = "formula"
# row access
S("tRC", "row", "ns", V)
S("tRAS", "row", "ns", V, mx=None, mxe="9 x tREFI", notes=[7])
S("tRCDRD", "row", "ns", V)
S("tRCDWR", "row", "ns", V)
S("tRRDL", "row", "ns", V, notes=[8])
S("tRRDS", "row", "ns", V, notes=[9])
S("tFAW", "row", "ns", V, notes=[10])
S("tRTP", "row", "nCK", V, notes=[11, 32])
S("tRP", "row", "ns", V)
S("tWR", "row", "ns", V, notes=[32])
S("tDAL", "row", "nCK", F, mne="RU(tWR/tCK) + RU(tRP/tCK)", notes=[12])
S("tPPD", "row", "nCK", mn=2)
S("RAA", "row", "count", V)
# column access
S("tCCDL", "col", "nCK", F, mne="max(4, 2.5 ns / tCK)", notes=[13, 14])
S("tCCDS", "col", "nCK", mn=2, notes=[15, 16])
S("tCCDR", "col", "nCK", V, mne="tCCDS + 1 .. 2 nCK range supported (vendor value)", notes=[17])
S("tWTRL", "col", "nCK", V, notes=[13])
S("tWTRS", "col", "nCK", V, notes=[15])
S("tRTW", "col", "ns", F, mne="(RL + BL/4 - WL + 0.5) x tCK + tWDQS2DQ_O(max) - tWDQS2DQ_I(min)", notes=[18])
# power down
S("tPD", "pd", "ns", F, mne="tCPDED + 6 x tCK", mxe="9 x tREFI")
S("tXP", "pd", "ns", F, mne="max(10 x tCK, 7.5)")
S("tCKPDE", "pd", "nCK", F, mne="RU(tCPDED / tCK) + 1")
S("tCKPDX", "pd", "nCK", mn=5)
S("tCPDED", "pd", "ns", F, mne="max(10 x tCK, 7.5)")
S("tACTPDE", "pd", "nCK", mn=1, notes=[19])
S("tPRPDER", "pd", "nCK", mn=1)
S("tPRPDEF", "pd", "nCK", mn=1.5)
S("tREFPDE", "pd", "nCK", mn=1, notes=[19])
S("tREFPBPDE", "pd", "nCK", mn=1, notes=[19])
S("tMRSPDE", "pd", "nCK", F, mne="tMOD(min)")
S("tRDPDE", "pd", "nCK", F, mne="RL + PL + 2 + RU(tDQSS(max) + tWDQS2DQ_O(max) / tCK)")
S("tWRPDE", "pd", "nCK", F, mne="WL + PL + 3 + RU(tWR / tCK)", notes=[20])
S("tWRAPDE", "pd", "nCK", F, mne="WL + PL + 3 + WR", notes=[21])
# self refresh
S("tCKSR", "sr", "ns", F, mne="tCPDED + 6 x tCK")
S("tCKSRE", "sr", "nCK", F, mne="RU(tCPDED / tCK) + 1")
S("tCKSRX", "sr", "nCK", mn=5)
S("tRDSRE", "sr", "nCK", F, mne="RL + PL + 3")
S("tXS", "sr", "ns", F, mne="max(10 x tCK, tRFC(min) + 10)")
S("tXSMRS", "sr", "ns", F, mne="max(10 x tCK, 15)")
S("tXSMRSF", "sr", "ns", V)
S("tWRSRE", "sr", "nCK", F, mne="WL + PL + 3 + RU(tWR / tCK) + RU(tRP / tCK)", notes=[20])
S("tWRASRE", "sr", "nCK", F, mne="WL + PL + 3 + WR + RU(tRP / tCK)", notes=[21])
# refresh
S("tRAASRF", "ref", "ns", V, notes=[29])
for dens, ch, v in [("24Gb/die 4-High 3Gb/channel", "3", 360), ("24Gb/die 8-High 6Gb/channel", "6", 410),
                    ("24Gb/die 12-High 9Gb/channel", "9", 450), ("24Gb/die 16-High 12Gb/channel", "12", 490),
                    ("32Gb/die 4-High 4Gb/channel", "4", 400), ("32Gb/die 8-High 8Gb/channel", "8", 450),
                    ("32Gb/die 12-High 12Gb/channel", "12b", 490), ("32Gb/die 16-High 16Gb/channel", "16", 530)]:
    R(f"tRFCab[{ch}Gb]", "ref", "ns", T108, status="spec", mn=v, notes=[22], desc=dens)
R("tRFCpb[24Gb/die]", "ref", "ns", T108, mn=240, notes=[28])
R("tRFCpb[32Gb/die]", "ref", "ns", T108, mn=280, notes=[28])
S("tRREFD", "ref", "ns", F, mne="max(3 x tCK, 8)")
S("tREFI", "ref", "us", mx=3.9, notes=[23])
S("tREFI(half)", "ref", "us", mx=1.95, notes=[23])
S("tREFI(quarter)", "ref", "us", mx=0.975, notes=[23])
S("tREFIpb[8-High]", "ref", "us", F, mxe="tREFI / 32", notes=[22, 24])
S("tREFIpb[12-High]", "ref", "us", F, mxe="tREFI / 48")
S("tREFIpb[16-High]", "ref", "us", F, mxe="tREFI / 64")
S("tDRFM2PRE", "ref", "ns", V, mxe="tRAS(max) - tRRDL")
S("tDRFMI", "ref", "us", mxe="2 x tREFI")
S("tRRF", "ref", "ns", mn=60, cite="JESD270-4A §6.3.2.5.5.1 (p.70)")
S("tDRFM", "ref", "ns", F, mne="2 x tRRF x BRC (BRC 2/3/4: 4/6/8 x tRRF)", cite="JESD270-4A §6.3.2.5.5.1 Table 42 (p.70)")
# wdqs to ck
S("tDQSS", "wdqs", "ps/tCK", mne="max(-200 ps, -0.2 tCK)", mxe="min(200 ps, 0.2 tCK)")
S("tWDQS2CK", "wdqs", "tCK", mn=-0.4, mx=0.4)
S("tWDQS2PD", "wdqs", "ns", V)
# misc
S("tMOD", "misc", "nCK", V)
S("tMRD", "misc", "nCK", V)
S("tRDMRS", "misc", "nCK", F, mne="RL + PL + 2 + RU(tDQSS(max) + tWDQS2DQ_O(max) / tCK)")
S("tWRMRS", "misc", "nCK", F, mne="max(RU((tWR + tRP) / tCK), PL + RU(tPARDQ / tCK), 6)")
S("tVREFD", "misc", "ns", V)
S("tFVREFD", "misc", "ns", V)
S("tPARAC", "misc", "ns", V, notes=[25])
S("tPARDQ", "misc", "ns", V, notes=[26])
S("tWPRE1", "wdqs", "tWDQS", mn=4)
S("tWPRE2", "wdqs", "tWDQS", mn=16)
S("tWPST1", "wdqs", "tWDQS", mn=2)
S("tWPST2", "wdqs", "tWDQS", mn=4)
S("tRPRE", "wdqs", "tWDQS", mn=2)
S("tRPST[MR7.OP6=0]", "wdqs", "tWDQS", mn=2, notes=[48])
S("tRPST[MR7.OP6=1]", "wdqs", "tWDQS", mn=4, notes=[48])
S("fCKDCA", "misc", "MHz", mn=1200, notes=[36])
S("tDCMM", "misc", "us", mn=1, notes=[37])
# initialization (Table 7)
for n, u, a, b in [("tINIT0", "ms", 0.01, 200), ("tINIT1", "us", 200, None), ("tINIT2", "ns", 10, None), ("tINIT3", "ms", 4, None),
                   ("tINIT4", "nCK", 10, None), ("tINIT5", "ns", 200, None), ("tINIT6", "ns", None, 100), ("tPW_RESET", "us", 1, None),
                   ("tINIT7", "nCK", 2, None)]:
    R(n, "init", u, T7, mn=a, mx=b)

# clock tCK(abs) etc. need no more rows; DEFINED HERE vendor profile (HD5). Two profiles: "ref" (default) and "slow".
PROFILE = {  # name: (value, unit)
    "tRC": (46.0, "ns"), "tRAS": (30.0, "ns"), "tRCDRD": (14.0, "ns"), "tRCDWR": (10.0, "ns"), "tRRDL": (5.0, "ns"), "tRRDS": (2.5, "ns"),
    "tFAW": (14.0, "ns"), "tRTP": (4.0, "ns"), "tRP": (14.0, "ns"), "tWR": (16.0, "ns"), "tWTRL": (8.0, "ns"), "tWTRS": (3.0, "ns"),
    "tCCDR": (3.0, "nCK"), "tMOD": (24.0, "nCK"), "tMRD": (8.0, "nCK"), "tXSMRSF": (100.0, "ns"), "tRAASRF": (7800.0, "ns"),
    "tDRFM2PRE": (28.0, "ns"), "tWDQS2PD": (4.0, "ns"), "tVREFD": (100.0, "ns"), "tFVREFD": (500.0, "ns"),
    "tPARAC": (2.0, "nCK"), "tPARDQ": (2.0, "nCK"), "RAA": (0.0, "count"),
}
# ordering sanity: tRC >= tRAS + tRP, tRAS >= tRCDRD
assert PROFILE["tRC"][0] >= PROFILE["tRAS"][0] + PROFILE["tRP"][0]


def fmt(v):
    if isinstance(v, bool): return "true" if v else "false"
    if isinstance(v, (int, float)): return repr(v)
    if isinstance(v, list): return "[" + ", ".join(fmt(x) for x in v) + "]"
    return '"' + str(v).replace("\\", "\\\\").replace('"', '\\"') + '"'


def toml(path):
    out = ["# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.",
           "# GENERATED by tools/hbm4/gen_timing.py from a transcription of JEDEC JESD270-4A (HBM4, November 2025) section 10 Tables 107/108 and",
           "# section 4.1 Table 7. Numbers and short parameter names only. status=vendor rows are printed as \"-\" in the standard; the",
           "# [[profile]] rows are values DEFINED HERE (docs/design/hbm4.md HD5), not specification text.",
           f"# {sum(1 for r in rows)} [[param]] rows, {len(PROFILE)} [[profile]] rows.", ""]
    for r in rows:
        out.append("[[param]]")
        for k, v in r.items():
            out.append(f"{k} = {fmt(v)}")
        out.append("")
    for n, (v, u) in PROFILE.items():
        out += ["[[profile]]", f'name = "{n}"', 'profile = "ref"', f"value = {fmt(v)}", f'unit = "{u}"', 'cite = "defined here (HD5)"', ""]
    open(path, "w").write("\n".join(out))


def rust(path):
    o = ["// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.",
         "// GENERATED by tools/hbm4/gen_timing.py (JESD270-4A section 10 Tables 107/108). Do not edit.",
         "//! Per-data-rate constants of the HBM4 AC tables (Table 107) and the values defined here for the vendor-specific rows.", "",
         f"pub const RATES_MBPS: [u32; {len(BINS)}] = {BINS};",
         f"pub const FCK_MHZ_MAX: [u32; {len(BINS)}] = {FCK};",
         f"/// tCK(min) as printed (ns), in ps: {', '.join(str(round(x*1000)) for x in TCK_NS)}.",
         f"pub const TCK_MIN_PS: [u32; {len(BINS)}] = {[round(x*1000) for x in TCK_NS]};",
         f"pub const TIS_PS: [u32; {len(BINS)}] = {TIS};",
         f"pub const TCIPW_PS: [u32; {len(BINS)}] = {TCIPW};",
         f"/// tWDQS(min) in fs (printed ns x 1e6).",
         f"pub const TWDQS_MIN_FS: [u32; {len(BINS)}] = {[round(x*1e6) for x in TWDQS]};",
         "pub const TCH_MIN_X1000: u32 = 450;", "pub const TCH_MAX_X1000: u32 = 550;",
         "pub const TWQS_AVG_MIN_X1000: u32 = 470;", "pub const TWQS_AVG_MAX_X1000: u32 = 530;",
         "pub const TWQS_ABS_MIN_X1000: u32 = 450;", "pub const TWQS_ABS_MAX_X1000: u32 = 550;",
         "pub const TDIPW_X1000: u32 = 550;", "pub const TDIVW_X1000: u32 = 300;",
         "pub const TWDQS2DQ_I_MIN_PS: u32 = 100;", "pub const TWDQS2DQ_I_MAX_PS: u32 = 650;",
         "pub const TWDQS2DQ_O_MIN_PS: u32 = 200;", "pub const TWDQS2DQ_O_MAX_PS: u32 = 2500;",
         "pub const TDQSQTRA_PS: u32 = 20;", "pub const TDQ2DQTRA_I_PS: u32 = 10;", "pub const TDQ2DQTER_I_PS: u32 = 40;",
         "pub const TDQSS_ABS_PS: i32 = 200;", "pub const TDQSS_REL_X1000: i32 = 200;",
         "pub const TPPD_NCK: u32 = 2;", "pub const TCCDS_NCK: u32 = 2;", "pub const TCKPDX_NCK: u32 = 5;", "pub const TCKSRX_NCK: u32 = 5;",
         "pub const TWPRE1: u32 = 4;", "pub const TWPRE2: u32 = 16;", "pub const TWPST1: u32 = 2;", "pub const TWPST2: u32 = 4;",
         "pub const TRPRE: u32 = 2;", "pub const TRPST0: u32 = 2;", "pub const TRPST1: u32 = 4;",
         "pub const TREFI_NS: u32 = 3900;", "pub const TRRF_NS: u32 = 60;",
         "/// (channel density Gb, tRFCab ns) Table 108: 3/360 6/410 9/450 12/490 (24 Gb die), 4/400 8/450 12/490 16/530 (32 Gb die).",
         "pub const TRFCAB_24: [(u32, u32); 4] = [(3, 360), (6, 410), (9, 450), (12, 490)];",
         "pub const TRFCAB_32: [(u32, u32); 4] = [(4, 400), (8, 450), (12, 490), (16, 530)];",
         "pub const TRFCPB_24_NS: u32 = 240;", "pub const TRFCPB_32_NS: u32 = 280;",
         "pub const TINIT0_MIN_MS_X100: u32 = 1;", "pub const TINIT1_US: u32 = 200;", "pub const TINIT2_NS: u32 = 10;",
         "pub const TINIT3_MS: u32 = 4;", "pub const TINIT4_NCK: u32 = 10;", "pub const TINIT5_NS: u32 = 200;",
         "pub const TINIT6_NS: u32 = 100;", "pub const TPW_RESET_US: u32 = 1;", "pub const TINIT7_NCK: u32 = 2;",
         "/// Values DEFINED HERE for the rows the standard leaves to the vendor (\"-\"): (name, value, unit).",
         f"pub const PROFILE_REF: [(&str, f64, &str); {len(PROFILE)}] = ["]
    for n, (v, u) in PROFILE.items():
        o.append(f'    ("{n}", {v!r}, "{u}"),')
    o.append("];")
    open(path, "w").write("\n".join(o) + "\n")


if __name__ == "__main__":
    toml(sys.argv[1])
    if len(sys.argv) > 2:
        rust(sys.argv[2])
    print(f"{len(rows)} param rows, {len(PROFILE)} profile rows")
