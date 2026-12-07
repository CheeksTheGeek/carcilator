#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generates docs/ref/lpddr2/timing.toml and crates/lpddr2/src/generated.rs from the parameter tables of JESD209-2F
(Table 15 init, Tables 101/102 refresh, Table 103 AC timing), transcribed below as numbers (the specification text is not
reproduced). The merged cells of Table 103 were read from the rendered pages (printed p.196-204), not from the text layer.

Usage: python3 -I tools/lpddr2/gen_timing.py docs/ref/lpddr2/timing.toml crates/lpddr2/src/generated.rs

Value forms (one per bin cell): None = not specified for the bin; ("ps", n) a time in ps; ("max", nck, ps) max(nCK, ps) as
printed "min tCK" + ns; ("nck", n) clocks; ("tck", ppm) a fraction of tCK(avg) in millionths; ("expr", text) a symbolic
expression the checker evaluates itself. Resolution to clocks (rule "RU", JESD209-2F 12.2.1: tnPARAM = RU{tPARAM/tCK(avg)}):
nCK = ceil(ps / tCK(avg) in ps), floored at the printed minimum nCK.
"""
import sys

BINS = [1066, 933, 800, 667, 533, 466, 400, 333, 266, 200]
TCK = [1875, 2150, 2500, 3000, 3750, 4300, 5000, 6000, 7500, 10000]
SD = [0, 1, 2, 3, 4, 6, 7]          # SDRAM bins (466, 266, 200 are NVM only, Table 103 note 5)
NV = list(range(10))
S2, S4, N = 1, 2, 4                  # kind mask
SX = S2 | S4
ALL = S2 | S4 | N

P_CLK, P_READ, P_WRITE, P_CKE = 197, 199, 200, 201
P_CORE, P_NVM, P_DER, P_REF, P_INIT = 202, 203, 204, 196, 31

rows = []


def per_bin(vals, bins):
    out = [None] * 10
    for b, v in zip(bins, vals):
        out[b] = v
    return out


def R(name, kinds, group, unit, mn=None, mx=None, bins=None, src="", note="", derived=False):
    """mn / mx: a form (all bins in `bins`) or a list of forms aligned with `bins`."""
    bins = bins if bins is not None else (SD if kinds & SX and not kinds & N else NV)

    def spread(x):
        if x is None:
            return [None] * 10
        if isinstance(x, list):
            return per_bin(x, bins)
        return per_bin([x] * len(bins), bins)

    rows.append(dict(name=name, kinds=kinds, group=group, unit=unit, min=spread(mn), max=spread(mx), src=src, note=note,
                     derived=derived))


def ps(x): return ("ps", int(round(x)))
def mxf(nck, nsv): return ("max", nck, int(round(nsv * 1000)))
def nck(n): return ("nck", n)
def tck(f): return ("tck", int(round(f * 1_000_000)))


T103 = "JESD209-2F Table 103"
# ---- initialization, Table 15 (p.31)
src = "JESD209-2F 3.4.1 Table 15 (p.31)"
R("tINIT0", ALL, "init", "ps", mx=ps(20_000_000_000), bins=NV, src=src, note="max power ramp 20 ms (supplies are not pins: not checked)")
R("tINIT1", ALL, "init", "ps", mn=ps(100_000), bins=NV, src=src, note="min CKE low time after the power ramp")
R("tINIT2", ALL, "init", "nck", mn=nck(5), bins=NV, src=src, note="min stable clock before the first CKE high")
R("tINIT3", ALL, "init", "ps", mn=ps(200_000_000), bins=NV, src=src, note="min NOP time after the first CKE assertion (200 us; the text layer lost the mu glyph, Fig 6 and the rendered Table 15 say us)")
R("tINIT4", ALL, "init", "ps", mn=ps(1_000_000), bins=NV, src=src, note="min idle time after the MRW Reset (1 us)")
R("tINIT5", ALL, "init", "ps", mx=ps(10_000_000), bins=NV, src=src, note="max duration of Device Auto-Initialization: 10 us for SDRAM; NVM: vendor (config, defined here)")
R("tPOFF", ALL, "init", "ps", mx=ps(2_000_000_000_000), bins=NV, src="JESD209-2F 3.4.3 Table 16", note="max power-off ramp 2 s (supplies are not pins)")
# ---- clock, Table 103 (p.197-198)
R("tCK(avg)", ALL, "clock", "ps", mn=[ps(t) for t in TCK], mx=ps(100_000), bins=NV, src=f"{T103} (p.197)")
R("tCH(avg)", ALL, "clock", "tCK", mn=tck(0.45), mx=tck(0.55), bins=NV, src=f"{T103} (p.197)")
R("tCL(avg)", ALL, "clock", "tCK", mn=tck(0.45), mx=tck(0.55), bins=NV, src=f"{T103} (p.197)")
JIT = [90, 95, 100, 110, 120, 130, 140, 150, 180, 250]
R("tCK(abs)", ALL, "clock", "ps", mn=[ps(TCK[i] - JIT[i]) for i in range(10)], bins=NV, src=f"{T103} (p.197), 12.1.8 Table 100: tCK(avg)min + tJIT(per)min", derived=True)
R("tCH(abs)", ALL, "clock", "tCK", mn=tck(0.43), mx=tck(0.57), bins=NV, src=f"{T103} (p.197)")
R("tCL(abs)", ALL, "clock", "tCK", mn=tck(0.43), mx=tck(0.57), bins=NV, src=f"{T103} (p.197)")
R("tJIT(per)", ALL, "clock", "ps", mn=[ps(-j) for j in JIT], mx=[ps(j) for j in JIT], bins=NV, src=f"{T103} (p.197)")
R("tJIT(cc)", ALL, "clock", "ps", mx=[ps(x) for x in [180, 190, 200, 220, 240, 260, 280, 300, 360, 500]], bins=NV, src=f"{T103} (p.197)")
R("tJIT(duty)", ALL, "clock", "tCK", mn=tck(-0.02), mx=tck(0.02), bins=NV, src=f"{T103} (p.197)", derived=True)
ERR = {2: [132, 140, 147, 162, 177, 191, 206, 221, 265, 368], 3: [157, 166, 175, 192, 210, 227, 245, 262, 314, 437],
       4: [175, 185, 194, 214, 233, 253, 272, 291, 350, 486], 5: [188, 199, 209, 230, 251, 272, 293, 314, 377, 524],
       6: [200, 211, 222, 244, 266, 288, 311, 333, 399, 555], 7: [209, 221, 232, 256, 279, 302, 325, 348, 418, 581],
       8: [217, 229, 241, 266, 290, 314, 338, 362, 435, 604], 9: [224, 237, 249, 274, 299, 324, 349, 374, 449, 624],
       10: [231, 244, 257, 282, 308, 334, 359, 385, 462, 641], 11: [237, 250, 263, 289, 316, 342, 368, 395, 474, 658],
       12: [242, 256, 269, 296, 323, 350, 377, 403, 484, 672]}
for n, v in ERR.items():
    R(f"tERR({n}per)", ALL, "clock", "ps", mn=[ps(-x) for x in v], mx=[ps(x) for x in v], bins=NV, src=f"{T103} (p.198)")
R("tERR(nper)", ALL, "clock", "ps", mn=("expr", "(1 + 0.68 ln n) x tJIT(per)min, n = 13..50"), mx=("expr", "(1 + 0.68 ln n) x tJIT(per)max, n = 13..50"), bins=NV, src=f"{T103} (p.198)")
# ---- read, Table 103 (p.199)
R("tDQSCK", ALL, "read", "ps", mn=ps(2500), mx=ps(5500), bins=NV, src=f"{T103} (p.199)")
R("tDQSCKDS", ALL, "read", "ps", mx=[ps(x) for x in [330, 380, 450, 540, 670, 770, 900, 1080, 1350, 1800]], bins=NV, src=f"{T103} (p.199)", note="not tested, guaranteed by design (note 18)")
R("tDQSCKDM", ALL, "read", "ps", mx=[ps(x) for x in [680, 780, 900, 1050, 1350, 1550, 1800, 1900, 2000, 2100]], bins=NV, src=f"{T103} (p.199)", note="note 19")
R("tDQSCKDL", ALL, "read", "ps", mx=[ps(x) for x in [920, 1050, 1200, 1400, 1800, 2100, 2400]] + [None] * 3, bins=NV, src=f"{T103} (p.199)", note="note 20; dash for 333/266/200")
R("tDQSQ", ALL, "read", "ps", mx=[ps(x) for x in [200, 220, 240, 280, 340, 370, 400, 500, 600, 700]], bins=NV, src=f"{T103} (p.199)")
R("tQHS", ALL, "read", "ps", mx=[ps(x) for x in [230, 260, 280, 340, 400, 450, 480, 600, 750, 1000]], bins=NV, src=f"{T103} (p.199)")
R("tQSH", ALL, "read", "tCK", mn=tck(0.38), bins=NV, src=f"{T103} (p.199): tCH(abs) - 0.05", derived=True)
R("tQSL", ALL, "read", "tCK", mn=tck(0.38), bins=NV, src=f"{T103} (p.199): tCL(abs) - 0.05", derived=True)
R("tQHP", ALL, "read", "tCK", mn=tck(0.38), bins=NV, src=f"{T103} (p.199): min(tQSH, tQSL)", derived=True)
R("tQH", ALL, "read", "ps", mn=("expr", "tQHP - tQHS"), bins=NV, src=f"{T103} (p.199)")
R("tRPRE", ALL, "read", "tCK", mn=tck(0.9), bins=NV, src=f"{T103} (p.199)")
R("tRPST", ALL, "read", "tCK", mn=tck(0.38), bins=NV, src=f"{T103} (p.199): tCL(abs) - 0.05", derived=True)
R("tLZ(DQS)", ALL, "read", "ps", mn=ps(2200), bins=NV, src=f"{T103} (p.199): tDQSCK(min) - 300", derived=True)
R("tLZ(DQ)", ALL, "read", "ps", mn=[ps(2500 - 1.4 * q) for q in [230, 260, 280, 340, 400, 450, 480, 600, 750, 1000]], bins=NV, src=f"{T103} (p.199): tDQSCK(min) - 1.4 x tQHS(max)", derived=True)
R("tHZ(DQS)", ALL, "read", "ps", mx=ps(5400), bins=NV, src=f"{T103} (p.199): tDQSCK(max) - 100", derived=True)
R("tHZ(DQ)", ALL, "read", "ps", mx=[ps(5500 + 1.4 * q) for q in [200, 220, 240, 280, 340, 370, 400, 500, 600, 700]], bins=NV, src=f"{T103} (p.199): tDQSCK(max) + 1.4 x tDQSQ(max)", derived=True)
# ---- ZQ (p.199)
R("tZQINIT", S4 | N, "zq", "ps", mn=ps(1_000_000), bins=NV, src=f"{T103} (p.199)")
R("tZQCL", S4 | N, "zq", "ps", mn=mxf(6, 360), bins=NV, src=f"{T103} (p.199)")
R("tZQCS", S4 | N, "zq", "ps", mn=mxf(6, 90), bins=NV, src=f"{T103} (p.199)")
R("tZQRESET", S4 | N, "zq", "ps", mn=mxf(3, 50), bins=NV, src=f"{T103} (p.199)")
# ---- write (p.200)
DSDH = [210, 235, 270, 350, 430, 450, 480, 600, 750, 1000]
R("tDH", ALL, "write", "ps", mn=[ps(x) for x in DSDH], bins=NV, src=f"{T103} (p.200)")
R("tDS", ALL, "write", "ps", mn=[ps(x) for x in DSDH], bins=NV, src=f"{T103} (p.200)")
R("tDIPW", ALL, "write", "tCK", mn=tck(0.35), bins=NV, src=f"{T103} (p.200)")
R("tDQSS", ALL, "write", "tCK", mn=tck(0.75), mx=tck(1.25), bins=NV, src=f"{T103} (p.200)")
R("tDQSH", ALL, "write", "tCK", mn=tck(0.4), bins=NV, src=f"{T103} (p.200)")
R("tDQSL", ALL, "write", "tCK", mn=tck(0.4), bins=NV, src=f"{T103} (p.200)")
R("tDSS", ALL, "write", "tCK", mn=tck(0.2), bins=NV, src=f"{T103} (p.200)")
R("tDSH", ALL, "write", "tCK", mn=tck(0.2), bins=NV, src=f"{T103} (p.200)")
R("tWPST", ALL, "write", "tCK", mn=tck(0.4), bins=NV, src=f"{T103} (p.200)")
R("tWPRE", ALL, "write", "tCK", mn=tck(0.35), bins=NV, src=f"{T103} (p.200)")
# ---- CKE / CA / boot / MR (p.201)
R("tCKE", ALL, "cke", "nck", mn=nck(3), bins=NV, src=f"{T103} (p.201)")
R("tISCKE", ALL, "cke", "tCK", mn=tck(0.25), bins=NV, src=f"{T103} (p.201)")
R("tIHCKE", ALL, "cke", "tCK", mn=tck(0.25), bins=NV, src=f"{T103} (p.201)")
R("tIS", ALL, "ca", "ps", mn=[ps(x) for x in [220, 250, 290, 370, 460, 520, 600, 740, 900, 1150]], bins=NV, src=f"{T103} (p.201)")
R("tIH", ALL, "ca", "ps", mn=[ps(x) for x in [220, 250, 290, 370, 460, 520, 600, 740, 900, 1150]], bins=NV, src=f"{T103} (p.201)")
R("tIPW", ALL, "ca", "tCK", mn=tck(0.40), bins=NV, src=f"{T103} (p.201)")
R("tCKb", ALL, "boot", "ps", mn=ps(18_000), mx=ps(100_000), bins=NV, src=f"{T103} (p.201), Table 15 (p.31)")
R("tISCKEb", ALL, "boot", "ps", mn=ps(2500), bins=NV, src=f"{T103} (p.201)")
R("tIHCKEb", ALL, "boot", "ps", mn=ps(2500), bins=NV, src=f"{T103} (p.201)")
R("tISb", ALL, "boot", "ps", mn=ps(1150), bins=NV, src=f"{T103} (p.201)")
R("tIHb", ALL, "boot", "ps", mn=ps(1150), bins=NV, src=f"{T103} (p.201)")
R("tDQSCKb", ALL, "boot", "ps", mn=ps(2000), mx=ps(10000), bins=NV, src=f"{T103} (p.201)")
R("tDQSQb", ALL, "boot", "ps", mx=ps(1200), bins=NV, src=f"{T103} (p.201)")
R("tQHSb", ALL, "boot", "ps", mx=ps(1200), bins=NV, src=f"{T103} (p.201)")
R("tMRW", ALL, "mr", "nck", mn=nck(5), bins=NV, src=f"{T103} (p.201)")
R("tMRR", ALL, "mr", "nck", mn=nck(2), bins=NV, src=f"{T103} (p.201)")
# ---- SDRAM core (p.202). RL/WL columns: 1066 933 800 667 533 400 333 (466/266/200 are NVM only)
sdc = f"{T103} (p.202)"
R("RL(SDRAM)", SX, "core", "nck", mn=[nck(x) for x in [8, 7, 6, 5, 4, 3, 3]], bins=SD, src=sdc)
R("WL(SDRAM)", SX, "core", "nck", mn=[nck(x) for x in [4, 4, 3, 2, 2, 1, 1]], bins=SD, src=sdc)
R("tRC", SX, "core", "ps", mn=("expr", "tRAS + tRPab (all-bank precharge) / tRAS + tRPpb (per-bank precharge)"), bins=SD, src=sdc, derived=True)
R("tCKESR", SX, "core", "ps", mn=mxf(3, 15), bins=SD, src=sdc)
R("tXSR", SX, "core", "ps", mn=("expr", "tRFCab + 10 ns"), bins=SD, src=sdc)
R("tXP", SX, "core", "ps", mn=mxf(2, 7.5), bins=SD, src=sdc)
R("tCCD(S4)", S4, "core", "nck", mn=nck(2), bins=SD, src=sdc)
R("tCCD(S2)", S2, "core", "nck", mn=nck(1), bins=SD, src=sdc)
R("tRTP", SX, "core", "ps", mn=mxf(2, 7.5), bins=SD, src=sdc)
for g, a, b, c in (("Fast", 15, 15, 18), ("Typ", 18, 18, 21), ("Slow", 24, 24, 27)):
    R(f"tRCD({g})", SX, "core", "ps", mn=mxf(3, a), bins=SD, src=sdc)
    R(f"tRPpb({g})", SX, "core", "ps", mn=mxf(3, b), bins=SD, src=sdc)
    R(f"tRPab4({g})", SX, "core", "ps", mn=mxf(3, b), bins=SD, src=sdc, note="4-bank devices")
    R(f"tRPab8({g})", SX, "core", "ps", mn=mxf(3, c), bins=SD, src=sdc, note="8-bank devices")
R("tRAS", SX, "core", "ps", mn=mxf(3, 42), mx=ps(70_000_000), bins=SD, src=sdc, note="max 70 us")
R("tWR", SX, "core", "ps", mn=mxf(3, 15), bins=SD, src=sdc)
R("tWTR", SX, "core", "ps", mn=[mxf(2, 7.5)] * 5 + [mxf(2, 10)] * 2, bins=SD, src=sdc, note="7.5 ns for 1066-533, 10 ns for 400/333 (merged cells read from the rendered page)")
R("tRRD", SX, "core", "ps", mn=mxf(2, 10), bins=SD, src=sdc)
R("tFAW", SX, "core", "ps", mn=[mxf(8, 50)] * 6 + [mxf(8, 60)], bins=SD, src=sdc, note="50 ns for 1066-400, 60 ns for 333")
R("tDPD", SX, "core", "ps", mn=ps(500_000_000), bins=SD, src=sdc, note="500 us")
# ---- NVM core (p.203)
nvc = f"{T103} (p.203)"
R("RL(NVM)", N, "core", "nck", mn=[nck(x) for x in [8, 7, 6, 5, 4, 4, 3, 3, 3, 3]], bins=NV, src=nvc, note="the merged '4' covers 533+466, the merged '3' covers 400..200")
R("WL(NVM)", N, "core", "nck", mn=[nck(x) for x in [4, 4, 3, 2, 2, 2, 1, 1, 1, 1]], bins=NV, src=nvc, note="the merged '4' covers 1066+933, '2' covers 667/533/466, '1' covers 400..200")
R("tRCDMIN", N, "core", "ps", mn=ps(15_000), mx=ps(255_000), bins=NV, src=nvc, note="range the vendor chooses tRCD in (MR21); the value used is a config field, defined here")
R("tRCD(NVM)", N, "core", "ps", mn=("expr", "max(5 nCK, tRCDMIN)"), bins=NV, src=nvc)
R("tRRD(NVM)", N, "core", "ps", mn=("expr", "max(5 nCK, tRCD) (vendor may choose <= tRCD, note 7; defined here: = tRCD)"), bins=NV, src=nvc)
R("tRC(NVM)", N, "core", "ps", mn=("expr", "max(5 nCK, tRCDMIN) as printed"), bins=NV, src=nvc)
R("tCCD(NVM)", N, "core", "nck", mn=nck(2), bins=NV, src=nvc)
R("tWRA", N, "core", "ps", mn=mxf(3, 15), bins=NV, src=nvc)
R("tWTR(NVM)", N, "core", "ps", mn=[mxf(2, 7.5)] * 5 + [mxf(2, 10)] * 5, bins=NV, src=nvc, note="7.5 ns for 1066-533, 10 ns for 466-200 (merged cells)")
R("tRP(NVM)", N, "core", "nck", mn=nck(3), bins=NV, src=nvc, note="Preactive to Activate, 3 nCK")
R("tRAS(NVM)", N, "core", "ps", mn=("expr", "max(5 nCK, tRCDMIN) as printed"), bins=NV, src=nvc)
R("tXP(NVM)", N, "core", "ps", mn=mxf(2, 10), bins=NV, src=nvc)
# ---- temperature de-rating (p.204)
R("tDQSCK(derated)", ALL, "derating", "ps", mx=[ps(5620)] + [ps(6000)] * 9, bins=NV, src=f"{T103} (p.204)")
R("tDERATE(SDRAM)", SX, "derating", "ps", mn=ps(1875), bins=SD, src=f"{T103} (p.204)", note="added to tRCD, tRC, tRAS, tRP, tRRD when MR4[2:0] = 110")
R("tNVMDERATING", N, "derating", "ps", mn=("expr", "MR20 OP5:OP4: 0 / 1.875 / 3.75 / 7.5 ns, added to tRCD, tRC, tRAS, tRRD"), bins=NV, src=f"{T103} (p.204) note 22; 3.5.1 MR20")

# ---- refresh tables 101 (S2) and 102 (S4), p.196
DENS = ["64Mb", "128Mb", "256Mb", "512Mb", "1Gb", "2Gb", "4Gb", "6Gb", "8Gb"]
REF = {
    "S2": dict(banks=[4, 4, 4, 4, 4, 4, 8, 8, 8], R=[2048, 2048, 4096, 4096, 4096, 8192, 8192, 8192, 8192],
               trefi=[15600, 15600, 7800, 7800, 7800, 3900, 3900, 3900, 3900], trefipb=[None] * 6 + [487.5, 487.5, 487.5],
               trfcab=[90, 90, 90, 90, 130, 130, 130, 210, 210], trfcpb=[None] * 6 + [60, 90, 90]),
    "S4": dict(banks=[4, 4, 4, 4, 8, 8, 8, 8, 8], R=[2048, 2048, 4096, 4096, 4096, 8192, 8192, 8192, 8192],
               trefi=[15600, 15600, 7800, 7800, 7800, 3900, 3900, 3900, 3900], trefipb=[None] * 4 + [975, 487.5, 487.5, 487.5, 487.5],
               trfcab=[90, 90, 90, 90, 130, 130, 130, 210, 210], trfcpb=[None] * 4 + [60, 60, 60, 90, 90]),
}


def fmt(x):
    if isinstance(x, bool): return "true" if x else "false"
    if isinstance(x, (int, float)): return repr(x)
    if isinstance(x, str): return '"' + x.replace("\\", "\\\\").replace('"', '\\"') + '"'
    if isinstance(x, (list, tuple)): return "[" + ", ".join(fmt(i) for i in x) + "]"
    if isinstance(x, dict): return "{ " + ", ".join(f"{k} = {fmt(i)}" for k, i in x.items()) + " }"
    raise TypeError(x)


def cell(v):
    if v is None: return None
    if v[0] == "ps": return {"ps": v[1]}
    if v[0] == "max": return {"nck": v[1], "ps": v[2]}
    if v[0] == "nck": return {"nck": v[1]}
    if v[0] == "tck": return {"tck_ppm": v[1]}
    return {"expr": v[1]}


def kinds_str(k):
    return [n for m, n in ((S2, "S2"), (S4, "S4"), (N, "NVM")) if k & m]


def toml(path):
    o = ["# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD209-2F for internal use; the specification itself is not reproduced.",
         "# GENERATED by tools/lpddr2/gen_timing.py: do not edit.", "",
         "[meta]", 'source = "JEDEC JESD209-2F (June 2013): 3.4.1 Table 15, 12.3 Tables 101/102, 12.4 Table 103; printed page numbers"',
         'bins = ' + fmt([f"LPDDR2-{b}" for b in BINS]),
         'tck_avg_min_ps = ' + fmt(TCK),
         'sdram_bins = ' + fmt([f"LPDDR2-{BINS[i]}" for i in SD]),
         'nvm_only_bins = ["LPDDR2-466", "LPDDR2-266", "LPDDR2-200"]',
         'rounding = "nCK = max(printed min nCK, ceil(ps / tCK(avg)))  (12.2.1 tnPARAM = RU{tPARAM/tCK(avg)}); no 1 % tolerance exists in JESD209-2"',
         'row_schema = "one [[param]] per (name, speed bin); keys: name, kinds, group, bin, unit, min, max (cells: ps | nck + ps (= max(nCK, ps)) | nck | tck_ppm (millionths of tCK(avg)) | expr), derived, note, src; an absent min/max key = a dash / not specified"',
         ""]
    for r in rows:
        for b in range(10):
            if r["min"][b] is None and r["max"][b] is None:
                continue
            e = {"name": r["name"], "kinds": kinds_str(r["kinds"]), "group": r["group"], "bin": f"LPDDR2-{BINS[b]}", "unit": r["unit"]}
            if r["min"][b] is not None: e["min"] = cell(r["min"][b])
            if r["max"][b] is not None: e["max"] = cell(r["max"][b])
            if r["derived"]: e["derived"] = True
            if r["note"]: e["note"] = r["note"]
            e["src"] = r["src"]
            o.append("[[param]]")
            for k, v in e.items():
                o.append(f"{k} = {fmt(v)}")
            o.append("")
    o.append("# refresh requirements per density (Tables 101 S2 / 102 S4); tREFW = 32 ms (Tcase <= 85 C) or 8 ms (85 C < Tcase <= 105 C)")
    for k, t in REF.items():
        for i, d in enumerate(DENS):
            o += ["[[refresh]]", f'kind = "{k}"', f'density = "{d}"', f"banks = {t['banks'][i]}", f"R = {t['R'][i]}",
                  f"tREFI_ns = {t['trefi'][i] / 1000}", f"tRFCab_ns = {t['trfcab'][i]}", f"tREFBW_ns = {t['trfcab'][i] * 32}"]
            if t["trefipb"][i] is not None:
                o.append(f"tREFIpb_ns = {t['trefipb'][i] / 1000}")
            if t["trfcpb"][i] is not None:
                o.append(f"tRFCpb_ns = {t['trfcpb'][i]}")
            o += [f'src = "JESD209-2F 12.3 Table {101 if k == "S2" else 102} (p.196)"', ""]
    open(path, "w").write("\n".join(o))


def rs(path):
    o = ["// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.",
         "// GENERATED by tools/lpddr2/gen_timing.py from JESD209-2F Tables 15, 101, 102, 103: do not edit.",
         "use crate::spec::{Cell, Refresh, Row};", "",
         "pub const BIN_RATES: [u32; 10] = " + fmt(BINS).replace("[", "[").replace("]", "]") + ";",
         "pub const TCK_AVG_MIN_PS: [u32; 10] = " + fmt(TCK) + ";", "", "#[rustfmt::skip]", "pub static ROWS: &[Row] = &["]

    def c(v):
        if v is None: return "Cell::None"
        if v[0] == "ps": return f"Cell::Ps({v[1]})"
        if v[0] == "max": return f"Cell::Max({v[1]}, {v[2]})"
        if v[0] == "nck": return f"Cell::Nck({v[1]})"
        if v[0] == "tck": return f"Cell::Tck({v[1]})"
        return "Cell::Expr"

    for r in rows:
        o.append(f'    Row {{ name: {fmt(r["name"])}, kinds: {r["kinds"]}, group: {fmt(r["group"])}, unit: {fmt(r["unit"])}, src: {fmt(r["src"])},')
        o.append("        min: [" + ", ".join(c(v) for v in r["min"]) + "],")
        o.append("        max: [" + ", ".join(c(v) for v in r["max"]) + "] },")
    o += ["];", "", "#[rustfmt::skip]", "pub static REFRESH: &[Refresh] = &["]
    for k, t in REF.items():
        for i, d in enumerate(DENS):
            o.append(f'    Refresh {{ kind: {fmt(k)}, density: {fmt(d)}, banks: {t["banks"][i]}, r: {t["R"][i]}, trefi_ps: {t["trefi"][i] * 1000}, '
                     f'trefipb_ps: {int(round((t["trefipb"][i] or 0) * 1000))}, trfcab_ps: {t["trfcab"][i] * 1000}, trfcpb_ps: {(t["trfcpb"][i] or 0) * 1000} }},')
    o += ["];", ""]
    open(path, "w").write("\n".join(o))


if __name__ == "__main__":
    toml(sys.argv[1])
    rs(sys.argv[2])
    print(f"{len(rows)} parameters, {sum(1 for r in rows for b in range(10) if r['min'][b] or r['max'][b])} (name, bin) rows, "
          f"{sum(len(v['R']) for v in REF.values())} refresh rows")
