#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generator of the HBM2/HBM2E/HBM1 machine-readable references and of the Rust tables of crates/hbm2.

Source: JEDEC JESD235D (HBM1, HBM2; Feb 2021) and JESD235 (HBM1, Oct 2013), licensed, kept outside git. Only short cited facts
(numbers, formulas, names) are transcribed here; no specification text is reproduced.

Outputs (all deterministic):
  docs/ref/hbm2/timing.toml      every timing parameter per speed bin, with provenance (cited | defined-here) and the nCK resolved at tCK(min)
  docs/ref/hbm2/speed_bins.toml  the seven JESD235D Table 67 bins and the defined-here latency defaults
  docs/ref/hbm2/rules.toml       the rule registry (one list driving crates/hbm2 rules, the CHK tests, the controller NEG ids, mutation targets)
  crates/hbm2/src/generated.rs   the same tables as Rust statics (+ rule registry macro call)
  --check                        regenerate in memory and compare with the files on disk

Provenance: "cited" = the value is printed in the specification (the cite names table and note); "defined-here" = the specification leaves
the cell blank (vendor specific; JESD235D Table 68 prints no MIN value for most row/column timings) and this model fixes a value, overridable
through Config::overrides.
"""
import os, sys, hashlib

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
HDR = "Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential."

# ---------------------------------------------------------------- speed bins (JESD235D Table 67, printed p.107-108)
BINS = [  # id, Gbps, tCK min ps (printed ns), fCK max MHz
    ("1.0G", 1.0, 2000, 500), ("1.6G", 1.6, 1250, 800), ("2.0G", 2.0, 1000, 1000), ("2.4G", 2.4, 833, 1200),
    ("2.8G", 2.8, 714, 1400), ("3.2G", 3.2, 625, 1600), ("3.6G", 3.6, 555, 1800),
]
NB = len(BINS)
T67 = "JESD235D §10 Table 67 (p.107-108)"
T68 = "JESD235D §10 Table 68 (p.109-112)"
T7 = "JESD235D §4.1 Table 7 (p.11)"
T105 = "JESD235D §13.2.5 Table 105 (p.193)"
T58 = "JESD235D §9.1 Table 58 (p.102)"

# value constructors: ("ps", n) | ("ns", x) | ("nck", n) | ("tck", ppm) | ("max", nck, ps) | ("us", x) | ("sym", name) | None
def ps(n): return ("ps", n)
def ns(x): return ("ns", round(x * 1000))      # stored as ps
def us(x): return ("ns", round(x * 1000000))
def nck(n): return ("nck", n)
def tck(f): return ("tck", round(f * 1000000))  # millionths of tCK
def mxn(n, x): return ("max", n, round(x * 1000))
def sym(s): return ("sym", s)

PARAMS = []  # dicts

def P(name, group, mn=None, mx=None, bins=None, prov="cited", src="", note="", key="", var="both"):
    """mn / mx: a value, or a list of NB values (per bin)."""
    PARAMS.append(dict(name=name, group=group, min=mn, max=mx, prov=prov, src=src, note=note, key=key, var=var))

def per(vals): return list(vals)

# ---- CK timings
P("tCK", "clock", per([ps(b[2]) for b in BINS]), ps(20000), src=T67, note="min = 1/fCK(max) of the bin as printed; max 20 ns")
P("tCH", "clock", tck(0.47), tck(0.53), src=T67)
P("tCL", "clock", tck(0.47), tck(0.53), src=T67)
P("fCK(min)", "clock", ps(0), None, src=T67, note="50 MHz printed as the minimum clock frequency (a period of 20 ns); informational")
P("fCKBG(max)", "clock", None, ps(2000), src=T67 + " note 4", note="bank groups may be disabled only up to min(500 MHz, fCK max): tCK >= 2 ns")
# ---- command / address input timings
IS = [200, 125, 100, 84, 72, 63, 56]
P("tIS", "input", per([ps(x) for x in IS]), src=T67 + " note 7")
P("tIH", "input", per([ps(x) for x in IS]), src=T67 + " note 7")
P("tIS2", "input", per([ps(x) for x in [204, 129, 104, 88, 80, 71, 63]]), src=T67 + " note 8", note="VIHD/VILD based; documented, the model checks tIS/tIH")
P("tIH2", "input", per([ps(x) for x in [204, 129, 104, 88, 80, 71, 63]]), src=T67 + " note 8", note="VIHD/VILD based; documented, the model checks tIS/tIH")
P("tIPW", "input", per([ps(x) for x in [600, 375, 300, 250, 228, 200, 178]]), src=T67 + " note 33")
# ---- data input timings
P("tDQSS", "data-in", tck(-0.2), tck(0.2), src=T67, note="HBM1 (JESD235 Table 48): -0.25 / +0.25 tCK", var="hbm2")
P("tDQSS", "data-in", tck(-0.25), tck(0.25), src="JESD235 §10 Table 48", var="hbm1")
P("tDQSH", "data-in", tck(0.45), None, src=T67)
P("tDQSL", "data-in", tck(0.45), None, src=T67)
P("tDSS", "data-in", tck(0.2), None, src=T67)
P("tDSH", "data-in", tck(0.2), None, src=T67)
P("tDS", "data-in", per([ps(x) for x in IS]), src=T67 + " note 7")
P("tDH", "data-in", per([ps(x) for x in IS]), src=T67 + " note 7")
P("tDS2", "data-in", per([ps(x) for x in [204, 129, 104, 88, 80, 71, 63]]), src=T67 + " note 8")
P("tDH2", "data-in", per([ps(x) for x in [204, 129, 104, 88, 80, 71, 63]]), src=T67 + " note 8")
P("tDPW", "data-in", per([ps(x) for x in [600, 500, 400, 250, 228, 200, 178]]), src=T67 + " note 33")
# ---- data output timings (device guarantees; the model produces them)
P("tDQSCK", "data-out", per([ns(0.6)] * NB), per([ns(3.5)] * NB), src=T67 + " note 9", note="the 1.0 Gbps cell is blank in the specification: defined here equal to the other bins for that bin", prov="cited")
P("tQSH", "data-out", tck(0.38), None, src=T67 + " note 9")
P("tQSL", "data-out", tck(0.38), None, src=T67 + " note 9")
P("tDQSQ", "data-out", None, per([ps(x) for x in [170, 106, 85, 71, 61, 53, 47]]), src=T67 + " note 9")
P("tQH", "data-out", tck(0.38), None, src=T67 + " note 9")
P("tLZ", "data-out", sym("tDQSCK(min)-tQH(min)"), sym("tDQSCK(max)+tDQSQ(max)"), src=T67 + " note 9")
P("tHZ", "data-out", sym("tDQSCK(min)"), sym("tDQSCK(max)+tDQSQ(max)"), src=T67 + " note 9")

# ---- row access timings (Table 68: the MIN cells are blank = vendor specific; values below are "defined here" unless a Table 58 IDD value or a formula is cited)
DH = "defined here: JESD235D Table 68 leaves this cell blank (vendor specific); typical HBM2 datasheet magnitude"
P("tRC", "row", ns(48), None, prov="defined-here", src=T68, note="equals the Table 58 IDD-loop value (48 ns); " + DH)
P("tRAS", "row", ns(33), None, prov="defined-here", src=T68, note="min equals the Table 58 IDD-loop value (33 ns); the max is 9 x tREFI (rule tRAS_max)")
P("tRP", "row", ns(15), None, prov="defined-here", src=T68, note="equals the Table 58 IDD-loop value (15 ns); " + DH)
P("tRCDRD", "row", ns(14), None, prov="defined-here", src=T68, note=DH)
P("tRCDWR", "row", ns(10), None, prov="defined-here", src=T68, note=DH)
P("tRRDL", "row", ns(6), None, prov="defined-here", src=T68 + " note 11", note=DH)
P("tRRDS", "row", ns(4), None, prov="defined-here", src=T68 + " note 12", note=DH)
P("tFAW", "row", ns(16), None, prov="defined-here", src=T68 + " note 13", note=DH + "; >= 4 x tRRDS")
P("tRTPL.BL2", "row", nck(2), None, prov="defined-here", src=T68 + " notes 14,15", note=DH)
P("tRTPL.BL4", "row", nck(4), None, prov="defined-here", src=T68 + " notes 14,15", note=DH)
P("tRTPS.BL2", "row", nck(2), None, prov="defined-here", src=T68 + " note 16", note=DH)
P("tRTPS.BL4", "row", nck(2), None, prov="defined-here", src=T68 + " note 16", note=DH)
P("tWR", "row", ns(16), None, prov="defined-here", src=T68, note=DH)
P("tDAL", "row", sym("RU(tWR/tCK)+RU(tRP/tCK)"), None, src=T68 + " note 17")
# ---- column access timings
P("tCCDL.BL2", "column", nck(2), None, src=T68 + " notes 15,18,19")
P("tCCDL.BL4", "column", mxn(4, 2.8), None, src=T68 + " notes 15,18,19", note="MAX(4 nCK, 2.8 ns)")
P("tCCDS.BL2", "column", nck(1), None, src=T68 + " notes 20,21")
P("tCCDS.BL4", "column", nck(2), None, src=T68 + " notes 20,21")
P("tCCDR.BL4", "column", nck(3), None, prov="defined-here", src=T68 + " note 22", note="vendor specific, a range of 2 to 4 nCK is supported (note 22); 3 chosen")
P("tWTRL", "column", mxn(4, 8), None, prov="defined-here", src=T68 + " notes 15,18", note=DH)
P("tWTRS", "column", mxn(2, 3), None, prov="defined-here", src=T68 + " note 20", note=DH)
P("tRTW", "column", sym("(RL+BL/2-WL+tDQSS(min)+0.5)*tCK+tDQSCK(max)+tDQSQ(max)"), None, src=T68 + " note 23", note="not a device limit (note 23): the model reports it as the bus-contention rule")
# ---- power-down timings
P("tPD", "power", sym("tCKE(min)"), sym("9*tREFI"), src=T68)
P("tXP", "power", mxn(4, 6), None, prov="defined-here", src=T68, note=DH)
P("tCKE", "power", mxn(5, 7.5), None, src=T68, note="MAX(7.5 ns, 5 x tCK)")
P("tCPDED", "power", nck(2), None, src=T68)
P("tACTPDE", "power", nck(1), None, src=T68 + " note 24")
P("tIMPREPDE", "power", sym("RU(tRP/tCK)+1"), None, src=T68 + " note 24")
P("tPRPDE", "power", nck(1), None, src=T68)
P("tREFPDE", "power", nck(1), None, src=T68 + " note 24")
P("tREFSBPDE", "power", nck(1), None, src=T68 + " note 24")
P("tMRSPDE", "power", sym("tMOD(min)"), None, src=T68)
P("tRDPDE", "power", sym("RL+PL+BL/2+1"), None, src=T68)
P("tWRPDE", "power", sym("WL+PL+BL/2+1+RU(tWR/tCK)"), None, src=T68 + " note 25")
P("tWRAPDE", "power", sym("WL+PL+BL/2+1+WR"), None, src=T68 + " note 26")
# ---- self refresh timings
P("tCKESR", "selfref", sym("tCKE(min)+1nCK"), None, src=T68)
P("tCKSRE", "selfref", mxn(5, 10), None, src=T68, note="MAX(5 nCK, 10 ns)")
P("tCKSRX", "selfref", mxn(5, 10), None, src=T68, note="MAX(5 nCK, 10 ns)")
P("tRDSRE", "selfref", sym("RL+PL+BL/2+1"), None, src=T68)
P("tXS", "selfref", sym("MAX(5*tCK, tRFC(min)+10ns)"), None, src=T68)
P("tXSMRS", "selfref", sym("tXP(min)"), None, src=T68)
# ---- refresh timings (per channel density in Gb; Table 68)
for gb, v in [(1, 110), (2, 160), (4, 260), (8, 350), (16, 450)]:
    P("tRFC", "refresh", ns(v), None, src=T68 + " note 27", key=f"{gb}Gb")
for gb, v in [(6, 350), (12, 450), (18, 450), (24, 450)]:
    P("tRFC", "refresh", ns(v), None, prov="defined-here", src=T68 + " note 27", key=f"{gb}Gb", note="density not in the table: the next listed density up (cap 450 ns)")
for gb, v in [(1, 160), (2, 160), (4, 160), (8, 160), (12, 200), (16, 200)]:
    P("tRFCSB", "refresh", ns(v), None, src=T68 + " note 34", key=f"{gb}Gb-die")
P("tRREFD", "refresh", ns(8), None, src=T68, var="hbm2", note="REFSB to REFSB (different bank) and REFSB to ACT (different bank, no imPRE)")
P("tREFI", "refresh", None, us(3.9), src=T68 + " note 28", note="average periodic refresh interval; max 8 REF postponed (9 x tREFI)")
P("tREFISB", "refresh", None, sym("tREFI/N"), src=T68 + " note 29", note="N = number of banks")
# ---- miscellaneous
P("tMOD", "misc", nck(8), None, prov="defined-here", src=T68, note=DH)
P("tMRD", "misc", nck(4), None, prov="defined-here", src=T68, note=DH)
P("tPARAC", "misc", nck(2), None, prov="defined-here", src=T68 + " note 31", note="AERR output delay after the error cycle; the specification gives no value (Figure 69 shows 2 tCK)")
P("tPARDQ", "misc", nck(2), None, prov="defined-here", src=T68 + " note 32", note="DERR output delay; no value in the specification (Figure 78 shows 2 tCK)")
# ---- initialization (Table 7; JESD235 Table 4 has the same values)
P("tINIT0", "init", ns(10000), ns(200000000), src=T7)
P("tINIT1", "init", us(200), None, src=T7)
P("tINIT2", "init", ns(10), None, src=T7)
P("tINIT3", "init", us(500), None, src=T7)
P("tINIT4", "init", nck(10), None, src=T7)
P("tINIT5", "init", ns(200), None, src=T7)
P("tINIT6", "init", None, ns(100), src=T7)
P("tPW_RESET", "init", us(1), None, src=T7)
# ---- IEEE 1500 port (Table 105; blank cells are defined here)
P("tCKTP", "ieee1500", ns(20), None, src=T105)
P("tCKTPH", "ieee1500", tck(0.45), None, src=T105)
P("tCKTPL", "ieee1500", tck(0.45), None, src=T105)
P("tWRSTL", "ieee1500", ns(100), None, src=T105)
P("tWINIT1", "ieee1500", ns(60), None, src=T105, note="3 x tCKTP(min)")
P("tRES", "ieee1500", sym("tPW_RESET"), None, src=T105 + " note 8")
P("tMRSS", "ieee1500", sym("tMOD"), None, src=T105 + " note 15")
P("tUPDMRS", "ieee1500", ns(100), None, prov="defined-here", src=T105 + " note 14", note="blank in the specification")
P("tSLREP", "ieee1500", us(1), None, prov="defined-here", src=T105 + " note 17", note="blank in the specification")
P("tHLREP", "ieee1500", us(100), None, prov="defined-here", src=T105 + " note 18", note="blank in the specification")
P("tCMISR", "ieee1500", ns(100), None, prov="defined-here", src=T105 + " note 16", note="blank in the specification")
P("tSMISR", "ieee1500", ns(100), None, prov="defined-here", src=T105 + " note 11", note="blank in the specification")

# ---------------------------------------------------------------- defined-here per-bin latency defaults
def ceil_div(a, b): return -(-a // b)

def defaults(binrow):
    tc = binrow[2]
    rl = max(3, min(33, ceil_div(15000, tc)))
    wl = max(1, min(16, ceil_div(5000, tc)))
    wr = max(3, min(31, ceil_div(16000, tc)))
    ras = max(3, min(63, ceil_div(33000, tc)))
    trp = max(2, min(33, ceil_div(15000, tc)))
    return dict(rl=rl, wl=wl, wr=wr, ras=ras, imprp=trp)

# ---------------------------------------------------------------- rule registry
# id, name, group, provenance, citation
J = "JESD235D"
RULES = [
    # --- clock / input / data-in timing (checked at the pins)
    ("tCK", "tCK", "clock", "cited", f"{J} §10 Table 67 (tCK min 1/fCK max of the bin; max 20 ns)"),
    ("tCH", "tCH", "clock", "cited", f"{J} §10 Table 67 (tCH 0.47-0.53 tCK)"),
    ("tCL", "tCL", "clock", "cited", f"{J} §10 Table 67 (tCL 0.47-0.53 tCK)"),
    ("tIS", "tIS", "input", "cited", f"{J} §10 Table 67 note 7; §4.1 (tIS to CK for CKE and commands)"),
    ("tIH", "tIH", "input", "cited", f"{J} §10 Table 67 note 7"),
    ("tIPW", "tIPW", "input", "cited", f"{J} §10 Table 67 note 33"),
    ("tDQSS", "tDQSS", "data-in", "cited", f"{J} §10 Table 67 (WDQS rising edge to CK rising edge, +-0.2 tCK; JESD235 Table 48 +-0.25 tCK)"),
    ("tDQSH", "tDQSH", "data-in", "cited", f"{J} §10 Table 67 (>= 0.45 tCK)"),
    ("tDQSL", "tDQSL", "data-in", "cited", f"{J} §10 Table 67 (>= 0.45 tCK)"),
    ("tDSS", "tDSS", "data-in", "cited", f"{J} §10 Table 67 (WDQS falling edge to CK rising edge setup, >= 0.2 tCK)"),
    ("tDSH", "tDSH", "data-in", "cited", f"{J} §10 Table 67 (WDQS falling edge from CK rising edge hold, >= 0.2 tCK)"),
    ("tDS", "tDS", "data-in", "cited", f"{J} §10 Table 67 note 7"),
    ("tDH", "tDH", "data-in", "cited", f"{J} §10 Table 67 note 7"),
    ("tDPW", "tDPW", "data-in", "cited", f"{J} §10 Table 67 note 33"),
    ("wdqs_missing", "WDQS(missing)", "data-in", "cited", f"{J} §6.3.3.3 (WDQS preamble and edges at (WL-1) x tCK + tDQSS after a WRITE)"),
    ("dq_unknown", "DQ(unknown)", "data-in", "defined-here", f"{J} §6.3.3.3: a burst beat with an unknown unmasked DQ/DM/DBI is stored as X (four-state, defined here)"),
    # --- row access
    ("tRC", "tRC", "row", "defined-here", f"{J} §6.3.2.2 Fig 18, §10 Table 68 (value blank; Table 58: 48 ns)"),
    ("tRAS", "tRAS", "row", "defined-here", f"{J} §6.3.2.2, §10 Table 68; MR3 RAS field (§5 Table 12)"),
    ("tRAS_max", "tRAS(max)", "row", "cited", f"{J} §10 Table 68 (tRAS max = 9 x tREFI)"),
    ("tRP", "tRP", "row", "defined-here", f"{J} §6.3.2.4, §10 Table 68; Table 33"),
    ("tRCDRD", "tRCDRD", "row", "defined-here", f"{J} §6.3.2.2, §6.3.3.2, §10 Table 68"),
    ("tRCDWR", "tRCDWR", "row", "defined-here", f"{J} §6.3.2.2, §6.3.3.3, §10 Table 68"),
    ("tRRDS", "tRRDS", "row", "defined-here", f"{J} §6.3.2.2, §10 Table 68 note 12; §3.2.1 Table 6; Table 35 (ACT to REFSB different bank)"),
    ("tRRDL", "tRRDL", "row", "defined-here", f"{J} §6.3.2.2, §10 Table 68 note 11; §3.2.1 Table 6"),
    ("tFAW", "tFAW", "row", "defined-here", f"{J} §6.3.2.2.1 Fig 19, §10 Table 68 note 13 (ACT and REFSB count)"),
    ("tRTPS", "tRTPS", "row", "defined-here", f"{J} §10 Table 68 notes 14-16; Table 33; §3.2.1 Table 6"),
    ("tRTPL", "tRTPL", "row", "defined-here", f"{J} §10 Table 68 notes 14-16; Table 33; §3.2.1 Table 6"),
    ("tWR", "tWR", "row", "defined-here", f"{J} §6.3.3.3.3 Fig 53; Table 33 (WL + BL/2 + RU(tWR/tCK))"),
    ("tAPRP", "tAP+tRP", "row", "cited", f"{J} §6.3.2.4.1 Table 33 (ACT/REFSB same bank after RDA: tRTP + RU(tRP/tCK); after WRA: WL + BL/2 + WR + RU(tRP/tCK)); §10 Table 68 note 17 (tDAL)"),
    ("tRP_imPRE", "tRP(imPRE)", "row", "cited", f"{J} §6.3.2.3 Fig 20 (imPRE: tRP from MR6, then tRCD)"),
    ("tRRD_imPRE", "tRRD+tRP(imPRE)", "row", "cited", f"{J} §6.3.2.3 Fig 22 (ACT with imPRE then ACT to another bank: tRRD + tRP)"),
    ("tRRD_toImPRE", "MAX(tRRD-tRP,4)", "row", "cited", f"{J} §6.3.2.3 Fig 23 (ACT then ACT with imPRE: MAX(tRRD - tRP, 4 tCK))"),
    ("imPRE_conc", "imPRE(concurrent)", "row", "cited", f"{J} §6.3.2.3 Fig 24 (at most four concurrent imPRE: 1st to 5th >= tRP + tRRD)"),
    # --- column access
    ("tCCDS", "tCCDS", "column", "cited", f"{J} §10 Table 68 notes 20,21; Table 6; Table 33 note 6"),
    ("tCCDL", "tCCDL", "column", "cited", f"{J} §10 Table 68 notes 15,18,19; Table 6"),
    ("tCCDR", "tCCDR", "column", "defined-here", f"{J} §10 Table 68 note 22 (READ to READ, different SID; vendor specific 2-4 nCK)"),
    ("tWTRS", "tWTRS", "column", "defined-here", f"{J} §10 Table 68 note 20; Table 33 (WL + BL/2 + tWTR)"),
    ("tWTRL", "tWTRL", "column", "defined-here", f"{J} §10 Table 68 notes 15,18; Table 33"),
    ("tRTW", "tRTW", "column", "cited", f"{J} §10 Table 68 note 23 (bus turnaround: (RL + BL/2 - WL + tDQSS(min) + 0.5) x tCK + tDQSCK(max) + tDQSQ(max))"),
    # --- refresh
    ("tRFC", "tRFC", "refresh", "cited", f"{J} §6.3.2.5 Fig 27; §10 Table 68 note 27; Table 35"),
    ("tRFCSB", "tRFCSB", "refresh", "cited", f"{J} §6.3.2.6 Fig 31; §10 Table 68 note 34; Table 35"),
    ("tRREFD", "tRREFD", "refresh", "cited", f"{J} §6.3.2.6; §10 Table 68; Table 35 (REFSB to REFSB / ACT different bank); JESD235 §6.3.2.5 uses tRC"),
    ("tREFI_postpone", "tREFI(postpone)", "refresh", "cited", f"{J} §6.3.2.5 Figs 27-29 (at most 8 REF postponed: 9 x tREFI between REF; 8 pulled in)"),
    ("tREFI_burst", "tREFI(burst)", "refresh", "cited", f"{J} §6.3.2.5 (at most 16 REF within 2 x tREFI)"),
    ("tREFI_temp", "tREFI(temp)", "refresh", "defined-here", f"{J} §6.7.1 Table 38 (TEMP[2:0] states the refresh rate expected); the model checks the REF interval against it, trip points defined here"),
    ("refsb_cycle", "REFSB(cycle)", "refresh", "cited", f"{J} §6.3.2.6 Table 34 (no REFSB to a bank again before all banks were refreshed)"),
    ("ref_not_idle", "REF(banks active)", "refresh", "cited", f"{J} §6.3.2.5 (all banks must be precharged with tRP satisfied before REF)"),
    ("refsb_not_idle", "REFSB(bank active)", "refresh", "cited", f"{J} §6.3.2.6 (the selected bank must be precharged with tRP satisfied before REFSB)"),
    # --- mode register set
    ("tMRD", "tMRD", "mrs", "defined-here", f"{J} §6.3.3.4 Fig 55; §10 Table 68"),
    ("tMOD", "tMOD", "mrs", "defined-here", f"{J} §5; §6.3.3.4 Fig 55; §10 Table 68"),
    ("mrs_state", "MRS(state)", "mrs", "cited", f"{J} §6.3.3.4 (MRS only with all banks idle and no burst in progress)"),
    ("mrs_reserved", "MRS(reserved)", "mrs", "cited", f"{J} §5 Tables 8-26 (reserved mode registers, reserved encodings and bits must be 0)"),
    ("dm_ecc_combo", "MR4(DM+ECC)", "mrs", "cited", f"{J} §5 Table 15; §6.2.3 Table 29 (DM and ECC cannot both be enabled: OP[1:0] = 01)"),
    ("pc_bl4", "MR3(BL, PC)", "mrs", "cited", f"{J} §3.1.2.2; §3.2 Table 4 note 3 (pseudo channel mode requires BL4)"),
    ("bg_bl2_legacy", "BG+BL4(legacy)", "mrs", "cited", f"{J} §10 Table 68 note 15 (legacy mode with bank groups enabled requires BL2)"),
    ("fckbg", "fCKBG", "mrs", "cited", f"{J} §10 Table 67 notes 4,5 (bank groups may be disabled only up to fCKBG(max) = 500 MHz)"),
    # --- power-down / self refresh
    ("tXP", "tXP", "power", "defined-here", f"{J} §6.3.4.1 Fig 57; §10 Table 68"),
    ("tCKE", "tCKE", "power", "cited", f"{J} §6.3.4.1 Figs 58-59; §10 Table 68 (MAX(7.5 ns, 5 tCK))"),
    ("tCPDED", "tCPDED", "power", "cited", f"{J} §6.3.4.1 Fig 57; §10 Table 68 (RNOP/CNOP only for 2 nCK after PDE/SRE)"),
    ("tPD", "tPD", "power", "cited", f"{J} §10 Table 68 (power-down entry to exit >= tCKE(min))"),
    ("tPD_max", "tPD(max)", "power", "cited", f"{J} §10 Table 68 (<= 9 x tREFI)"),
    ("tACTPDE", "tACTPDE", "power", "cited", f"{J} §6.3.4.1 Fig 63; §10 Table 68"),
    ("tIMPREPDE", "tIMPREPDE", "power", "cited", f"{J} §6.3.4.1 Fig 64; §10 Table 68"),
    ("tPRPDE", "tPRPDE", "power", "cited", f"{J} §6.3.4.1 Fig 66; §10 Table 68"),
    ("tREFPDE", "tREFPDE", "power", "cited", f"{J} §6.3.4.1 Fig 65; §10 Table 68"),
    ("tREFSBPDE", "tREFSBPDE", "power", "cited", f"{J} §6.3.4.1 Fig 65; §10 Table 68"),
    ("tMRSPDE", "tMRSPDE", "power", "cited", f"{J} §6.3.4.1 Fig 62; §10 Table 68"),
    ("tRDPDE", "tRDPDE", "power", "cited", f"{J} §6.3.4.1 Fig 60; §10 Table 68"),
    ("tWRPDE", "tWRPDE", "power", "cited", f"{J} §6.3.4.1 Fig 61; §10 Table 68 note 25"),
    ("tWRAPDE", "tWRAPDE", "power", "cited", f"{J} §6.3.4.1 Fig 61; §10 Table 68 note 26"),
    ("tCKESR", "tCKESR", "selfref", "cited", f"{J} §6.3.4.2; §10 Table 68"),
    ("tCKSRE", "tCKSRE", "selfref", "cited", f"{J} §6.3.4.1, §6.3.4.2; §10 Table 68 (clock valid after entry)"),
    ("tCKSRX", "tCKSRX", "selfref", "cited", f"{J} §6.3.4.1, §6.3.4.2; §10 Table 68 (clock valid before exit)"),
    ("tRDSRE", "tRDSRE", "selfref", "cited", f"{J} §6.3.4.2 Fig 68; §10 Table 68"),
    ("tXS", "tXS", "selfref", "cited", f"{J} §6.3.4.2 Fig 68; §10 Table 68 (MAX(5 tCK, tRFC(min) + 10 ns))"),
    ("tXSMRS", "tXSMRS", "selfref", "cited", f"{J} §6.3.4.2 Fig 68; §10 Table 68 (tXP(min))"),
    ("cke_cnop", "CKE(CNOP)", "power", "cited", f"{J} §6.3.1 Table 31 note 5, Table 32 note 3 (a CKE transition must be accompanied by CNOP; PDE/SRE need RNOP/CNOP)"),
    ("sre_not_idle", "SRE(not idle)", "selfref", "cited", f"{J} §6.3.4.2; Table 32 note 5 (self refresh only from all banks idle with tRP satisfied)"),
    ("srx_extra_ref", "SRX(extra REF)", "selfref", "cited", f"{J} §6.3.4.2 (after SRX wait tXS and issue one extra REFRESH before the next SRE)"),
    # --- command / bus protocol
    ("act_open", "ACT(open bank)", "protocol", "cited", f"{J} §6.3.2.2 (ACT only to a closed bank; legacy mode has no imPRE, §6.3.2.3)"),
    ("rdwr_idle", "RD/WR(idle bank)", "protocol", "cited", f"{J} §6.3.2.2 (a row must be open before READ or WRITE)"),
    ("prea_impre", "PREA(imPRE)", "protocol", "cited", f"{J} §6.3.2.3 (PREALL cannot be issued with ongoing imPRE commands)"),
    ("bus_pairing", "RNOP/CNOP(pairing)", "protocol", "cited", f"{J} §6.3.2.5, §6.3.2.6, §6.3.3.4, §6.3.4 (REF, SRE, PDE need CNOP on the column bus; MRS needs RNOP on the row bus)"),
    ("reserved_cmd", "reserved(command)", "protocol", "cited", f"{J} §6.3.1 Tables 30-31 notes 7/6 (all other encodings of R[4,2:0]/C[3:0] are reserved)"),
    ("x_pin", "unknown(pin)", "protocol", "defined-here", f"{J} §6.3.1 (command pins are V = H or L, never floating); four-state check defined here"),
    ("trr_seq", "TRR(sequence)", "protocol", "cited", f"{J} §6.6.1 steps 1-9 (TRR mode: ACT/PRE sequence on the target bank, no other commands)"),
    ("trr_ref", "TRR(refresh)", "protocol", "cited", f"{J} §6.6.1 step 9, Fig 81 note 9 (REFRESH and self refresh not allowed in TRR mode)"),
    # --- initialization
    ("tINIT1", "tINIT1", "init", "cited", f"{J} §4.1 Table 7 (RESET_n LOW >= 200 us at power-up)"),
    ("tPW_RESET", "tPW_RESET", "init", "cited", f"{J} §4.2 Table 7 (RESET_n LOW >= 1 us with stable power)"),
    ("tINIT2", "tINIT2", "init", "cited", f"{J} §4.1 Table 7 (CKE LOW >= 10 ns before RESET_n HIGH)"),
    ("tINIT3", "tINIT3", "init", "cited", f"{J} §4.1 Table 7 (CKE LOW >= 500 us after RESET_n HIGH)"),
    ("tINIT4", "tINIT4", "init", "cited", f"{J} §4.1 Table 7 (stable clock >= 10 nCK before CKE HIGH)"),
    ("tINIT5", "tINIT5", "init", "cited", f"{J} §4.1 Table 7 (>= 200 ns after CKE HIGH before the first MRS)"),
    # --- IEEE 1500 port
    ("tCKTP", "tCKTP", "ieee1500", "cited", f"{J} §13.2.5 Table 105 (WRCK period >= 20 ns)"),
    ("tCKTPH", "tCKTPH", "ieee1500", "cited", f"{J} §13.2.5 Table 105 (WRCK high >= 0.45 tCKTP)"),
    ("tCKTPL", "tCKTPL", "ieee1500", "cited", f"{J} §13.2.5 Table 105 (WRCK low >= 0.45 tCKTP)"),
    ("tWRSTL", "tWRSTL", "ieee1500", "cited", f"{J} §13.2.5 Table 105 (WRST_n LOW >= 100 ns)"),
    ("tWINIT1", "tWINIT1", "ieee1500", "cited", f"{J} §13.2.5 Table 105 (port operation >= 3 tCKTP after WRST_n deassertion)"),
    ("tRES", "tRES", "ieee1500", "cited", f"{J} §13.2.5 Table 105 note 8; §13.2.3.6 (HBM_RESET active >= tPW_RESET)"),
    ("tMRSS", "tMRSS", "ieee1500", "cited", f"{J} §13.2.5 Table 105 note 15 (last MRS to MODE_REGISTER_DUMP_SET capture >= tMOD)"),
    ("tUPDMRS", "tUPDMRS", "ieee1500", "defined-here", f"{J} §13.2.5 Table 105 note 14 (blank value)"),
    ("tSLREP", "tSLREP", "ieee1500", "defined-here", f"{J} §13.2.5 Table 105 note 17 (blank value)"),
    ("tSMISR", "tSMISR", "ieee1500", "defined-here", f"{J} §13.2.5 Table 105 note 11 (DWORD / AWORD MISR data capture to WDR capture delay, blank value: 100 ns)"),
    ("tCMISR", "tCMISR", "ieee1500", "defined-here", f"{J} §13.2.5 Table 105 note 16 (AWORD MISR configuration to MISR operation delay, blank value: 100 ns)"),
    ("lb_cmd", "LB(command)", "ieee1500", "cited", f"{J} §6.9.2 c (in the DWORD MISR modes only RD, WR, CNOP and the MR7 MRS are issued, RNOP on the row bus)"),
    ("lb_both", "LB(both)", "ieee1500", "cited", f"{J} §6.9.2 a (AWORD and DWORD MISR modes cannot be used simultaneously)"),
    ("aword_entry", "AWORD(entry)", "ieee1500", "cited", f"{J} §6.9.2 b (the AWORD MISR modes are entered in precharge power-down / self refresh with CK stopped)"),
    ("lb_pl", "LB(PL)", "ieee1500", "cited", f"{J} §6.9.4.2 (in DWORD Write Register mode only PL = 0 is allowed)"),
    ("wsp_protocol", "WSP(protocol)", "ieee1500", "cited", f"{J} §13.2.1 Fig 95 (SelectWIR stable; capture/shift/update strobes not simultaneous); §13.2.2.1 (reserved WIR channel codes)"),
    # --- detections (not violations: the device reports them on AERR / DERR)
    ("ca_parity_error", "CA parity error (detected)", "detect", "cited", f"{J} §6.4.1 Table 36 (AERR high for 1 tCK, tPARAC after the cycle)"),
    ("dq_parity_error", "DQ parity error (detected)", "detect", "cited", f"{J} §6.4.2 Table 37 (DERR high for 1 tCK, tPARDQ after the cycle)"),
]

# negative-run ids driven by the testbenches (tb_hbm2.sv port build: 201-207, tb_hbm2_lb.sv loopback build: 301-306)
NEG_TB = {"tCKTP": 201, "tCKTPH": 202, "tCKTPL": 203, "tWRSTL": 204, "tWINIT1": 205, "tSLREP": 206, "wsp_protocol": 207,
          "tSMISR": 301, "tCMISR": 302, "lb_cmd": 303, "lb_both": 304, "aword_entry": 305, "lb_pl": 306}

# negative-run ids of the SV reference controller (rtl/hbm2_ref_ctrl): rule -> NEG id (1-based)
NEG_RULES = ["tRCDRD", "tRCDWR", "tRP", "tRAS", "tRC", "tRRDL", "tRRDS", "tFAW", "tCCDL", "tWTRL", "tWR", "tRTPL", "tRFC", "tRFCSB", "tRREFD",
             "tXP", "tXS", "tMOD", "tCCDS", "tWTRS", "tRTW", "tRP_imPRE", "tRTPS", "tCPDED", "tCKE", "tREFI_postpone"]

# ---------------------------------------------------------------- emitters
def fmt_val(v):
    if v is None: return None
    k = v[0]
    if k == "ps": return f'"ps:{v[1]}"'
    if k == "ns": return f'"ps:{v[1]}"'
    if k == "nck": return f'"nck:{v[1]}"'
    if k == "tck": return f'"tck:{v[1] / 1e6:g}"'
    if k == "max": return f'"max(nck:{v[1]},ps:{v[2]})"'
    if k == "sym": return '"= ' + v[1] + '"'
    raise ValueError(v)

def bin_val(v, i):
    return v[i] if isinstance(v, list) else v

def nck_at(v, tc):
    """nCK at tCK = tc ps for a time/nck value (plain round up, JESD235D §6.3.2.2.1)."""
    if v is None: return None
    k = v[0]
    if k in ("ps", "ns"): return ceil_div(v[1], tc) if v[1] > 0 else 0
    if k == "nck": return v[1]
    if k == "max": return max(v[1], ceil_div(v[2], tc))
    if k == "tck": return None
    return None

def timing_toml():
    o = [f"# {HDR} Data transcribed from JEDEC JESD235D / JESD235 for internal use; the specification itself is not reproduced.", "#",
         "# HBM2/HBM2E timing parameters per speed bin. Generated by tools/hbm2/gen_ref.py: do not edit.",
         "# value forms: ps:N picoseconds | nck:N clocks | tck:F fraction of tCK (min limits round up to a whole ps, max limits round down) |",
         "#   max(nck:A,ps:B) | = formula (evaluated by crates/hbm2/src/timing.rs from the mode registers / other rows)",
         "# provenance: cited = printed in the specification at `src`; defined-here = the cell is blank/vendor specific there and this model fixes it",
         "# (overridable with Config::overrides). `nck_at_tck_min` is the clock count at the bin's tCK(min) with plain round-up.",
         "[meta]", 'source = "JEDEC JESD235D (Feb 2021) sections 4, 10, 13; JESD235 (Oct 2013) Table 48 for the HBM1 differences"',
         'rounding = "RU: nCK = ceil(t / tCK) in integer ps (JESD235D §6.3.2.2.1 tFAW, Table 33 RU, Table 68 notes 17,25); fractional-tCK minimums round up, maximums round down, in ps"',
         f'bins = [{", ".join(chr(34) + b[0] + chr(34) for b in BINS)}]', ""]
    for p in PARAMS:
        for bi, b in enumerate(BINS):
            mn, mx = bin_val(p["min"], bi), bin_val(p["max"], bi)
            if p["name"] == "tDQSCK" and False: pass
            o.append("[[param]]")
            ident = p["name"] + ("." + p["key"] if p["key"] else "") + "." + b[0] + ("" if p["var"] == "both" else "." + p["var"])
            o.append(f'id = "{ident}"')
            o.append(f'name = "{p["name"]}"')
            o.append(f'group = "{p["group"]}"')
            o.append(f'bin = "{b[0]}"')
            if p["key"]: o.append(f'key = "{p["key"]}"')
            o.append(f'variant = "{p["var"]}"')
            if mn is not None: o.append(f"min = {fmt_val(mn)}")
            if mx is not None: o.append(f"max = {fmt_val(mx)}")
            tc = b[2]
            for lab, vv in (("min", mn), ("max", mx)):
                n = nck_at(vv, tc) if vv else None
                if n is not None and vv[0] != "tck": o.append(f"nck_at_tck_{lab} = {n}")
            o.append(f'provenance = "{p["prov"]}"')
            o.append(f'src = "{p["src"]}"')
            if p["note"]: o.append(f'note = "{p["note"]}"')
            o.append("")
    return "\n".join(o)

def bins_toml():
    o = [f"# {HDR} Data transcribed from JEDEC JESD235D for internal use; the specification itself is not reproduced.", "#",
         "# Speed bins (JESD235D §10 Table 67: seven example bins; note 2 says vendors may define others) and the latency / MR defaults this model",
         "# uses per bin. JESD235D gives no RL/WL/WR/RAS value per bin (vendor specific): the defaults are defined here and are overridable.",
         "[meta]", 'src = "JESD235D §10 Table 67 (p.107-108), note 2"', ""]
    for b in BINS:
        d = defaults(b)
        o += ["[[bin]]", f'id = "{b[0]}"', f"gbps = {b[1]}", f"tck_min_ps = {b[2]}", "tck_max_ps = 20000", f"fck_max_mhz = {b[3]}",
              f'src = "{T67}"', "# defined here (vendor specific in the specification):",
              f"rl = {d['rl']}", f"wl = {d['wl']}", f"wr = {d['wr']}", f"ras = {d['ras']}", f"imprp = {d['imprp']}",
              'defaults_provenance = "defined-here"', ""]
    return "\n".join(o)

def rules_toml():
    o = [f"# {HDR}", "#", "# The rule registry: one list driving crates/hbm2/src/rules (generated.rs), the CHK tests (crates/hbm2/tests/chk.rs), the reference-controller",
         "# negative runs (neg = the +NEG id of rtl/hbm2_ref_ctrl, 0 = checked only by the Rust CHK/feature tests) and the mutation targets.",
         "# provenance: cited | defined-here (see timing.toml). Generated by tools/hbm2/gen_ref.py: do not edit.", ""]
    for i, (rid, name, grp, prov, cite) in enumerate(RULES):
        neg = NEG_TB.get(rid, NEG_RULES.index(rid) + 1 if rid in NEG_RULES else 0)
        o += ["[[rule]]", f'id = "{rid}"', f'name = "{name}"', f'group = "{grp}"', f'provenance = "{prov}"', f'cite = "{cite}"', f"neg = {neg}", ""]
    return "\n".join(o)

def lim_rs(v):
    if v is None: return "L::None"
    k = v[0]
    if k in ("ps", "ns"): return f"L::Ps({v[1]})"
    if k == "nck": return f"L::Nck({v[1]})"
    if k == "tck": return f"L::Tck({v[1]})"
    if k == "max": return f"L::MaxNckPs({v[1]}, {v[2]})"
    if k == "sym": return f'L::Sym("{v[1]}")'
    raise ValueError(v)

def generated_rs(hashes):
    o = [f"// {HDR}", "// @generated by tools/hbm2/gen_ref.py from the JESD235D transcription. Do not edit.",
         "// Regenerate: python3 tools/hbm2/gen_ref.py ; check: python3 tools/hbm2/gen_ref.py --check",
         "#![allow(clippy::all)]", "use crate::spec::*;", "",
         "/// FNV-1a 64 of each generated reference file (checked by the `generated_tables_match_docs` test).",
         "pub const SOURCE_HASHES: &[(&str, u64)] = &[" + ", ".join(f'("{n}", 0x{h:016x})' for n, h in hashes) + "];", "",
         "pub static BINS: &[BinRow] = &["]
    for b in BINS:
        d = defaults(b)
        o.append(f'    BinRow {{ id: "{b[0]}", gbps_x10: {int(b[1] * 10)}, tck_min_ps: {b[2]}, tck_max_ps: 20000, fck_max_mhz: {b[3]}, rl: {d["rl"]}, wl: {d["wl"]}, wr: {d["wr"]}, ras: {d["ras"]}, imprp: {d["imprp"]} }},')
    o += ["];", "", "pub static TIMING_ROWS: &[TimingRow] = &["]
    for p in PARAMS:
        for bi, b in enumerate(BINS):
            mn, mx = bin_val(p["min"], bi), bin_val(p["max"], bi)
            o.append(f'    TimingRow {{ name: "{p["name"]}", key: "{p["key"]}", group: "{p["group"]}", bin: {bi}, var: V::{ {"both": "Both", "hbm1": "Hbm1", "hbm2": "Hbm2"}[p["var"]] }, min: {lim_rs(mn)}, max: {lim_rs(mx)}, defined_here: {str(p["prov"] == "defined-here").lower()}, src: "{p["src"]}" }},')
    o += ["];", "", "pub static RULE_ROWS: &[RuleRow] = &["]
    for rid, name, grp, prov, cite in RULES:
        o.append(f'    RuleRow {{ id: "{rid}", name: "{name}", group: "{grp}", defined_here: {str(prov == "defined-here").lower()}, src: "{cite}" }},')
    o.append("];")
    o += ["", "/// A named check (index = position in `RULE_ROWS`).", "#[allow(non_camel_case_types)]",
          "#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]", "pub enum Rule {"]
    o += [f"    {r[0]}," for r in RULES]
    o += ["}", "", "impl Rule {", "    pub const ALL: &'static [Rule] = &["]
    o += [f"        Rule::{r[0]}," for r in RULES]
    o += ["    ];", "}"]
    return "\n".join(o) + "\n"

def fnv(data):
    h = 0xcbf29ce484222325
    for c in data:
        h ^= c
        h = (h * 0x100000001b3) & 0xFFFFFFFFFFFFFFFF
    return h

def main():
    check = "--check" in sys.argv
    files = {"docs/ref/hbm2/timing.toml": timing_toml(), "docs/ref/hbm2/speed_bins.toml": bins_toml(), "docs/ref/hbm2/rules.toml": rules_toml()}
    hashes = [(os.path.basename(k), fnv(v.encode())) for k, v in files.items()]
    files["crates/hbm2/src/generated.rs"] = generated_rs(hashes)
    bad = 0
    for rel, text in files.items():
        path = os.path.join(ROOT, rel)
        if check:
            cur = open(path).read() if os.path.exists(path) else None
            if cur != text:
                print(f"STALE {rel}"); bad += 1
        else:
            os.makedirs(os.path.dirname(path), exist_ok=True)
            with open(path, "w") as f: f.write(text if text.endswith("\n") else text + "\n")
            print(f"wrote {rel} ({len(text.splitlines())} lines)")
    if check:
        print("OK: generated files are current" if not bad else f"{bad} stale"); sys.exit(1 if bad else 0)
    print(f"{len(PARAMS)} parameters x {NB} bins, {len(RULES)} rules")

if __name__ == "__main__":
    main()
