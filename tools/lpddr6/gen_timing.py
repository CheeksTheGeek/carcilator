#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Generates docs/ref/lpddr6/timing.toml and crates/lpddr6/src/generated.rs from JEDEC JESD209-6 (July 2025).
# Large band tables (MR1 latency tables 49-72, WCK sync tables 256-260, tCCD table 382, nACU tables 415/420) are read from
# tools/lpddr6/spec_data.json (machine-extracted from the licensed spec, spot-checked against page renders); the scalar AC tables
# are transcribed inline below. The generator runs without the specification. Usage: python3 tools/lpddr6/gen_timing.py
# Citation convention: "JESD209-6 Table n (p.N)" with N the printed page number (PDF page - 32).
import json, os, sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.normpath(os.path.join(HERE, "..", ".."))
D = json.load(open(os.path.join(HERE, "spec_data.json")))

# ---- the 17 operating bands (MR1 OP[4:0] 0..16), Table 289/415 axes. rate = Mbps upper limit, ck = MHz upper limit (CK lower limit is the previous upper)
RATE_HI = [1067, 1600, 2133, 2750, 3200, 3750, 4267, 4800, 5500, 6400, 7500, 8533, 9600, 10667, 11733, 12800, 14400]
CK_HI = [267, 400, 533, 688, 800, 938, 1067, 1200, 1375, 1600, 1875, 2133, 2400, 2667, 2933, 3200, 3600]
CK_LO = [20] + CK_HI[:-1]
RATE_LO = [80] + RATE_HI[:-1]
# tCK(avg) minimum printed per CK frequency point (Tables 465-471, ps); jitter per (ps), cycle-to-cycle (ps); None = TBD in the spec
CLK = {  # ck_mhz: (tck_min_ps, tjit_per, tjit_cc)
    20: (50000, 2800, 5600), 267: (3750, 210, 420), 400: (2500, 140, 280), 533: (1875, 110, 220), 688: (1453, 85, 170),
    800: (1250, 70, 140), 938: (1066.7, 60, 120), 1067: (937.6, 55, 110), 1200: (833, 50, 100), 1375: (727, 46, 92),
    1600: (625, 40, 80), 1875: (533, 34, 68), 2133: (469, 30, 60), 2400: (417, 28, 56), 2667: (375, None, None),
    2933: (341, None, None), 3200: (313, None, None), 3600: (278, None, None),
}
# WCK cycle-to-cycle jitter (Tables 472-476, ps) per WCK frequency point MHz; period jitter is half of it in the printed columns
WCKJ = {40: 2800, 533: 220, 800: 140, 1067: 110, 1375: 92, 1600: 80, 1875: 68, 2133: 60, 2400: 56, 2750: 50, 3200: 42, 3750: 36, 4267: 32, 4800: 28, 5334: 26}

UNRESOLVED = []
def U(s):
    UNRESOLVED.append(s)

# ---------------------------------------------------------------- scalar parameters
# value forms: { ns = x } | { nck = n } | { max_ns_nck = [ns, nck] } | { expr = "..." } | { tbd = true } | { ms = x } | { us = x }
PARAMS = []
def P(name, group, src, mn=None, mx=None, unit="", variant=None, notes="", kind="core", desc=None):
    r = {"name": name, "group": group, "src": src}
    if desc: r["desc"] = desc
    if variant: r["variant"] = variant
    if mn is not None: r["min"] = mn
    if mx is not None: r["max"] = mx
    r["unit"] = unit
    if notes: r["notes"] = notes
    r["kind"] = kind
    PARAMS.append(r)

def ns(x): return {"ns": x}
def nck(n): return {"nck": n}
def mxn(a, b): return {"max_ns_nck": [a, b]}
def ex(s): return {"expr": s}
TBD = {"tbd": True}

# core AC (Tables 414, 416-423): CK up to 2667 MHz only (the tables print one column "Up to 2667")
CORE_NUM = {}
def core_tbl(dvfsl, lp, eff, tbl):
    if not dvfsl:
        base = dict(tRCDw=mxn(8, 2), tRCDr=mxn(18, 2), tACU=ns(22), tRPab=ex("nACU + Max(21ns, 4nCK)"), tRPpb=ex("nACU + Max(18ns, 4nCK)"), tRTP=ex("BL/n + 1.25ns"))
        wtp = {(0, 0): (12, 6.25, 12.0), (0, 1): (14, 8.25, 14), (1, 0): (16, 10.25, 16), (1, 1): (18, 12.25, 18)}[(lp, eff)]
        wtr_s = wtp[1]; wtr_l = wtp[2]; wtpv = wtp[0]
    else:
        base = dict(tRCDw=mxn(9.2, 2), tRCDr=mxn(20.7, 2), tACU=ns(25.3), tRPab=ex("nACU + Max(24.2ns, 4nCK)"), tRPpb=ex("nACU + Max(20.7ns, 4nCK)"), tRTP=ex("BL/n + 1.5ns"))
        wtp = {(0, 0): (13.8, 7.2, 13.8), (0, 1): (16.1, 9.5, 16.1), (1, 0): (18.4, 11.8, 18.4), (1, 1): (20.7, 14.1, 20.7)}[(lp, eff)]
        wtpv, wtr_s, wtr_l = wtp
    var = {"dvfsl": bool(dvfsl), "link_prot": bool(lp), "eff": bool(eff)}
    # ns values in the order tRCDw tRCDr tACU tRPab(non-nACU part) tRPpb(non-nACU part) tRTP(extra over BL/n) tWTP tWTR_S tWTR_L
    CORE_NUM[(dvfsl, lp, eff)] = ([9.2, 20.7, 25.3, 24.2, 20.7, 1.5] if dvfsl else [8, 18, 22, 21, 18, 1.25]) + [wtpv, wtr_s, wtr_l]
    s = f"JESD209-6 Table {tbl} (CK up to 2667 MHz)"
    P("tRC", "core", s, mn=ex("tRAS + tRPab (all-bank precharge) | tRAS + tRPpb (per-bank precharge)"), unit="-", variant=var)
    P("tRCDw", "core", s, mn=base["tRCDw"], unit="-", variant=var)
    P("tRCDr", "core", s, mn=base["tRCDr"], unit="-", variant=var)
    P("tACU", "core", s, mn=base["tACU"], unit="ns", variant=var)
    P("tRPab", "core", s, mn=base["tRPab"], unit="-", variant=var, notes="nACU is band specific (Table 415/420)")
    P("tRPpb", "core", s, mn=base["tRPpb"], unit="-", variant=var)
    P("tRAS", "core", s, mn=mxn(20, 4), mx=ex("Min((9 * tREFI * Refresh Multiplier) - tACU, 70.2us - tACU)"), unit="-", variant=var,
      notes="minimum analog delay ACT to PRE is 42 ns - tACU (note 2)")
    P("tWTP", "core", s, mn=mxn(wtpv, 6), unit="-", variant=var)
    P("tRRD", "core", s, mn=mxn(3.75, 4), unit="-", variant=var)
    P("tFAW", "core", s, mn=ex("4 * tRRD"), unit="-", variant=var)
    P("tRTP", "core", s, mn=base["tRTP"], unit="-", variant=var)
    P("tWTR_S", "core", s, mn=mxn(wtr_s, 6), unit="-", variant=var)
    P("tWTR_L", "core", s, mn=mxn(wtr_l, 6), unit="-", variant=var)
    P("tPPD", "core", s, mn=nck(4), unit="nCK", variant=var)
TABLE_OF = {(0, 0, 0): 414, (0, 0, 1): 416, (0, 1, 0): 417, (0, 1, 1): 418, (1, 0, 0): 419, (1, 0, 1): 421, (1, 1, 0): 422, (1, 1, 1): 423}
for (dv, lp, ef), tb in TABLE_OF.items():
    core_tbl(dv, lp, ef, tb)
U("Core AC tables 414-423 print values for 'Up to 2667' MHz CK only; CK above 2667 MHz (bands 14-16, 10667-14400 Mbps) are not specified (TBD bands). Table 416-418 print only the rows that differ from Table 414 (tWTP, tWTR_S, tWTR_L); the rest is taken from Table 414 (note 1) and tables 421-423 repeat every row.")
U("Table 414 tRAS max prints Min(...) in the maximum column; interpreted as the maximum row-active time = Min((9 x tREFI x multiplier) - tACU, 70.2 us - tACU).")
U("Table 424 (temperature derating of tWCK2DQ, tRCD, tRC, tRAS, tRPab, tRPpb) is entirely TBD; Table 9.3 (rank-to-rank AC parameter) is entirely TBD.")

# refresh (Table 302)
RFC_AB = {"4Gb": None, "6Gb": 210, "8Gb": 210, "12Gb": 280, "16Gb": 280, "24Gb": 380, "32Gb": 380, "48Gb": None, "64Gb": None}
RFC_DB = {"4Gb": None, "6Gb": 140, "8Gb": 140, "12Gb": 160, "16Gb": 160, "24Gb": 210, "32Gb": 210, "48Gb": None, "64Gb": None}
for d in RFC_AB:
    P("tRFCab", "refresh", "JESD209-6 Table 302 (p.282)", mn=ns(RFC_AB[d]) if RFC_AB[d] else TBD, unit="ns", variant={"density": d})
    P("tRFCdb", "refresh", "JESD209-6 Table 302 (p.282)", mn=ns(RFC_DB[d]) if RFC_DB[d] else TBD, unit="ns", variant={"density": d})
P("tREFW", "refresh", "JESD209-6 Table 302 (p.282)", mx={"ms": 32}, unit="ms", notes="1x refresh, all temperatures at or below 85 C; extended by MR4 multiplier")
P("tREFI", "refresh", "JESD209-6 Table 302 (p.282)", mx={"us": 3.906}, unit="us", notes="average REFab interval at 1x; 8192 refresh commands per tREFW")
P("tREFIdb", "refresh", "JESD209-6 Table 302 (p.282)", mx=ns(488), unit="ns", notes="average REFdb interval at 1x")
P("tdbR2dbR_S", "refresh", "JESD209-6 Table 302 (p.282)", mn=ns(47), unit="ns", notes="REFdb to REFdb, different bank pair of the same refresh counter (7.6.2)")
P("tdbR2dbR_L", "refresh", "JESD209-6 Table 302 (p.282)", mn=ns(90), unit="ns", notes="REFdb to REFdb, bank pair of a different refresh counter value (7.6.2)")
P("tdbR2act", "refresh", "JESD209-6 Table 302 (p.282)", mn=ns(7.5), unit="ns", notes="REFdb to ACTIVATE of a different bank pair")
P("REF(postpone)", "refresh", "JESD209-6 7.6.1 Table 301", mx=ex("8 REFab postponed; 9 x tREFIe between two REFab; 16 REF per 2 x tREFIe"), unit="-", kind="core")
U("Table 302: tRFCab/tRFCdb are TBD for 4 Gb, 48 Gb and 64 Gb; the density header row prints per 2 sub-channels (note 1 of Table 2 says die density is twice the sub-channel density).")
U("Table 301 prints '6 x tRFFI' for MR4 OP[4:0]=00010B (typo for tREFI); refresh rows 00001B-00100B list a pulled-in/postponed count of 1-2 although the text allows 8; recorded as printed in the refresh multiplier table.")
U("Table 301 label '0.25x no de-rating / with de-rating' and '0.125x' rows (01100B-01111B) imply the multiplier applies without and with temperature de-rating; de-rating values are TBD (Table 424).")

# self refresh (Table 303/304), power down (Table 306), MR (310), FSP (314), CK sync (255), WCK (262)
S = "JESD209-6 Table"
P("tESPD", "selfref", f"{S} 303 (p.304)", mn=nck(2), unit="nCK", desc="SRE command to PDE")
P("tSR", "selfref", f"{S} 303 (p.304)", mn=mxn(15, 4), unit="ns", desc="minimum self refresh time entry to exit")
P("tXSR", "selfref", f"{S} 303 (p.304)", mn=ex("tRFCab + Max(7.5ns, 4nCK)"), unit="ns", desc="exit self refresh to valid commands")
P("tSRECK", "selfref", f"{S} 303 (p.304)", mn=mxn(5, 3), unit="ns", desc="valid clock after SRE")
P("tCKSSR", "selfref", f"{S} 303 (p.304)", mn=ex("2 x tCK + tXP"), unit="ns", desc="valid clock before valid command after SRX")
P("tSRX_MR", "selfref", f"{S} 304 (p.305)", mn=nck(2), unit="nCK", desc="SRX to MRR/MRW-1/WFF/RFF/RDC/MPC; MRW-2 is illegal")
P("tCSPD", "powerdown", f"{S} 306 (p.308)", mn=ex("10.0ns + 1tCK"), unit="ns", desc="PDE to CS high")
P("tCMDPD", "powerdown", f"{S} 306 (p.308)", mn=mxn(1.75, 4), unit="ns", desc="valid command to PDE")
P("tCSLCK", "powerdown", f"{S} 306 (p.308)", mn=mxn(5, 4), unit="ns", desc="valid clock after PDE")
P("tCKCSH", "powerdown", f"{S} 306 (p.308)", mn=mxn(1.75, 4), unit="ns", desc="valid clock before CS high")
P("tCACSH", "powerdown", f"{S} 306 (p.308)", mn=ns(1.75), unit="ns", desc="CA low before PD exit")
P("tXP", "powerdown", f"{S} 306 (p.308)", mn=mxn(7, 4), unit="ns", desc="exit power-down to next NOP")
P("tCSH", "powerdown", f"{S} 306 (p.308)", mn=ns(3), unit="ns", desc="minimum CS high pulse at PDX")
P("tCSL", "powerdown", f"{S} 306 (p.308)", mn=ns(4), unit="ns", desc="minimum CS low duration at PDX")
P("tCSCAL", "powerdown", f"{S} 306 (p.308)", mn=ns(1.75), unit="ns", desc="minimum CA low duration at PDX")
P("tMRWPD", "powerdown", f"{S} 306 (p.308)", mn=mxn(14, 6), unit="ns", desc="MRW to PDE")
P("tZQPD", "powerdown", f"{S} 306 (p.308)", mn=nck(4), unit="nCK", desc="ZQ latch to PDE")
P("tOSCPD", "powerdown", f"{S} 306 (p.308)", mn=mxn(40, 8), unit="ns", desc="MPC OSC start/stop to PDE")
P("tPDECSODTOFF", "powerdown", f"{S} 306 (p.308)", mx=ex("10ns + 1tCK"), unit="ns", desc="PD entry to CS ODT off", kind="output")
P("tPDXCSODTON", "powerdown", f"{S} 306 (p.308)", mx=mxn(6, 2), unit="-", desc="PD exit to CS ODT on", kind="output")
P("tXPNT", "powerdown", f"{S} 306 (p.308)", mn=mxn(10, 4), unit="ns", desc="PDX-NT to next valid command")
P("PDE(read)", "powerdown", f"{S} 307 (p.310)", mn=ex("RL + RU(tWCK2DQO(max)/tCK) + BL/n_max + RU(tWCKPST/tCK)"), unit="nCK", desc="read to PDE")
P("PDE(write)", "powerdown", f"{S} 307 (p.310)", mn=ex("WL + RU(tWCK2DQI(max)/tCK) + BL/n_max + nWTP + nACU"), unit="nCK", desc="write to PDE")
P("PDE(pre)", "powerdown", f"{S} 307 (p.310)", mn=ex("nACU + tCMDPD"), unit="nCK", desc="PRE to PDE")
P("tMRRI", "mode_register", f"{S} 310 (p.351)", mn=TBD, unit="ns")
P("tMRR", "mode_register", f"{S} 310 (p.351)", mn=nck(12), unit="nCK")
P("tMRW", "mode_register", f"{S} 310 (p.351)", mn=mxn(10, 4), unit="ns")
P("tMRD", "mode_register", f"{S} 310 (p.351)", mn=mxn(14, 4), unit="ns")
P("tFC_Short", "fsp", f"{S} 314 (p.355)", mn=ns(200), unit="ns", desc="FSP switching, single VREF step")
P("tFC_Long", "fsp", f"{S} 314 (p.355)", mn=ns(250), unit="ns", desc="FSP switching, two or more VREF steps")
P("tCKFSPE", "fsp", f"{S} 314 (p.355)", mn=mxn(7.5, 4), unit="-")
P("tCKFSPX", "fsp", f"{S} 314 (p.355)", mn=mxn(7.5, 4), unit="-")
P("tCKSNCPRE", "cksync", f"{S} 255 (p.189)", mn=mxn(7, 4), unit="ns")
P("tCKSNC", "cksync", f"{S} 255 (p.189)", mn=ex("1 + EVEN(3ns/tCK)"), unit="nCK", notes="EVEN rounds up to the next even integer")
P("tCKSNOFF", "cksync", f"{S} 255 (p.189)", mn=nck(4), unit="nCK", notes="printed unit 'ns' with value 4nCK")
P("tCKRESNC", "cksync", f"{S} 255 (p.189)", mn=mxn(8, 8), unit="ns")
P("tWCKSTOP", "wck", f"{S} 262 (p.200)", mn=mxn(6, 2), unit="-", desc="valid WCK after CAS(WS_OFF)")
P("tCASOFF2WS", "wck", f"{S} 262 (p.200)", mn=nck(4), unit="nCK", desc="CAS(WS_OFF) to CAS(WS)")
U("Table 255 prints tCKSNOFF unit 'ns' with value '4nCK'; recorded as 4 nCK.")
P("tVRCG_ENABLE", "vref", f"{S} 337 (p.352)", mx=ns(150), unit="ns")
P("tVRCG_DISABLE", "vref", f"{S} 337 (p.352)", mx=ns(100), unit="ns")
for x in ("CS", "CA", "DQ"):
    t = {"CS": 338, "CA": 339, "DQ": 340}[x]
    P(f"tVREF{x}_Short", "vref", f"{S} {t}", mn=ex("200ns + 0.5tCK"), unit="ns")
    P(f"tVREF{x}_Long", "vref", f"{S} {t}", mn=ex("250ns + 0.5tCK"), unit="ns")
    P(f"tVREF{x}_Weak", "vref", f"{S} {t}", mn={"ms": 1}, unit="ms")
U("VRCG is cited as MR13 OP[3] in Table 43/337/338 and as MR16 OP[6] in the text of 7.8.9/7.8.10 and Tables 339/340.")
P("tODTUP", "odt", f"{S} 318", mx=ns(250), unit="ns", desc="ODT CA value update time")
P("tODTon", "odt", f"{S} 320", mn=ns(1.5), mx=ns(3.5), unit="ns", desc="asynchronous ODT turn-on", kind="output")
P("tODToff", "odt", f"{S} 320", mn=ns(1.5), mx=ns(3.5), unit="ns", desc="asynchronous ODT turn-off", kind="output")
P("ODTLoff", "odt", f"{S} 319", mn=TBD, unit="nCK", desc="ODTLon = WL - n per band; ODTLoff values are TBD")
P("tINIT0", "init", f"{S} 18 (p.30)", mx={"ms": 20}, unit="ms")
P("tINIT1", "init", f"{S} 18 (p.30)", mn={"us": 200}, unit="us")
P("tINIT2", "init", f"{S} 18 (p.30)", mn=ns(10), unit="ns")
P("tINIT3", "init", f"{S} 18 (p.30)", mn={"ms": 4}, unit="ms")
P("tINIT4", "init", f"{S} 18 (p.30)", mn=nck(5), unit="nCK")
P("tINIT5", "init", f"{S} 18 (p.30)", mn={"us": 2}, unit="us")
P("tZQLAT", "init", f"{S} 18 (p.30)", mn=mxn(30, 4), unit="ns")
P("tCKb", "init", f"{S} 18 (p.30)", mn=ns(18), unit="ns", notes="minimum tCKb guaranteed by DRAM test is 18 ns (note 1)")
P("tPW_RESET", "init", f"{S} 19 (p.31)", mn=ns(100), unit="ns")
U("Table 16 (MRS default setting) is marked TBD and contradicts Tables 43/47 (WL in MR1 OP[7:4], RL in MR2); the per-MR '(default)' entries of Tables 45-49 are used instead. Table 19 prints tPW_RESET 100 ns while the narrative refers to tPW_RESET.")
P("tCKPGM", "ppr", f"{S} 349", mn=ns(1.25), mx=ns(50), unit="ns")
P("tPGM", "ppr", f"{S} 349", mn={"ms": 2000}, unit="ms")
P("tPGM_Exit", "ppr", f"{S} 349", mn=ns(15), unit="ns")
P("tPGMPST", "ppr", f"{S} 349", mn={"us": 500}, unit="us")
P("tPGM_sPPR", "ppr", f"{S} 350", mn=ex("tRAS"), unit="ns")
P("tPGM_EXT", "ppr", f"{S} 350", mn=ex("tRP"), unit="ns")
P("tPGMPST_sPPR", "ppr", f"{S} 350", mn=ex("tMRD"), unit="ns")
P("tOSCODQI", "oscillator", f"{S} 346", mn=TBD, unit="ns")
P("tOSCODQO", "oscillator", f"{S} 346", mn=TBD, unit="ns")
P("tOSCINT", "oscillator", f"{S} 346", mn=TBD, unit="ns")
# ---- training: CS training (Table 23, p.43), CBT (training-sequence table, p.67), WCK2CK leveling (Table 29, p.71)
def train(name, src, mn=None, mx=None, mode=None, unit="ns", notes=""):
    P(name, "training", src, mn=mn, mx=mx, unit=unit, variant=({"mode": mode} if mode else None), notes=notes, desc=None)
CBTS = f"{S} CBT table (p.67)"
CSTS = f"{S} 23 (p.43)"
M512 = ex("Max(5ns, 12nWCK)")
for mode, src in (("cbt", CBTS), ("cst", CSTS)):
    train("tWCK2DQ11H", src, mn=M512, mode=mode)
    train("tDQ11HWCK", src, mn=M512, mode=mode)
    if mode == "cbt":
        train("tDQ11HCK", src, mn=ex("Max(5ns, 4nCK)"), mode=mode)
    train("tCBTWCKPRE_static", src, mn=ex("Max(20ns, 2nCK)"), mode=mode)
    train("tDQ112DQ", src, mn=ns(250), mode=mode)
    train("tADR", src, mx=ex("2nCK + 18ns"), mode=mode)
    train("tDStrain", src, mn=M512, mode=mode)
    train("tDHtrain", src, mn=M512, mode=mode)
    train("tDHtrain_max", src, mx=ex("Max(20ns, 24nWCK)"), mode=mode, notes="switching from DQ input to output margin (note 3): the host stops driving VREF on DQ[6:0] in this time")
    train("tCBTRTW", src, mn=ex("Max(20ns, 24nWCK)"), mode=mode)
    train("tRST2CBT", src, mn=ex("Max(20ns, 24nWCK)"), mode=mode)
    train("tDQ9PW", src, mn=ex("Max(10ns, 12nWCK)"), mode=mode)
    train("tMRZ", src, mn=TBD, mode=mode)
    train("tDQ11FSP", src, mn=ns(20), mode=mode)
U("Table 23 (CS training) prints tDQ11HCK (clock and command valid after DQ[11] high) Min TBD, tCKSNC / tCKSNOFF TBD and tMRZ TBD: no CST rule is derived from them (tDQ11HCK is checked for CBT only, where the table gives Max(5 ns, 4 nCK)).")
train("tCA2DQ10L", CBTS, mn=ex("Max(tADR, 4nCK)"), mode="cbt")
LVS = f"{S} 29 (p.71)"
train("tWLVWCKON", LVS, mn=ex("2tCK"))
train("tWLVPEN", LVS, mx=ns(15))
train("tWLV_Pulse_Width", LVS, mn=ex("2tCK"), mx=ex("2tCK"))
train("tWLVO", LVS, mn=ns(0), mx=ex("Max(2tCK, 20ns)"))
train("tWLVWCKOFF", LVS, mn=ex("Max(14ns, 5tCK)"))
train("tWLVDQOFF", LVS, mx=ex("Max(14ns, 5tCK)"))
train("tWLV_Write", LVS, mn=ex("WL + tWLV_Pulse_Width + tWLVO(Max) + 2nCK"))
train("tWCK2CK", LVS, mn=TBD, mx=TBD, unit="ps", notes="WCK to CK phase offset: Min Max(-0.5 tWCK, TBD), Max Min(0.5 tWCK, TBD)")
P("BAT", "prac", f"{S} 365", mn=TBD, unit="activations", desc="Bank Activation Threshold")
P("tRRFab", "prac", f"{S} 366", mn=ns(80), unit="ns")
P("tRRFpb", "prac", f"{S} 366", mn=ns(70), unit="ns")
P("tRFMab", "prac", f"{S} 367", mn=ex("(4+1) * tRRFab"), unit="ns")
P("tRFMpb", "prac", f"{S} 367", mn=ex("(4+1) * tRRFpb"), unit="ns")
P("tABO_ACT", "prac", f"{S} 368", mx=ns(180), unit="ns", desc="ACT commands allowed after ALERT asserts")
P("tABO_PW", "prac", f"{S} 368", mn=TBD, unit="ns", desc="typ tABO_ACT + tABO_Recovery; value TBD")
P("ABO_Delay", "prac", f"{S} 369", mn=TBD, unit="activations")
P("PRAC(limit alert)", "prac", f"{S} 363", mx=ex("Max(85nCK, 10nCK+500ns)"), unit="-", desc="fault to ALERT (MR97 OP[0])", kind="output")
P("tPAR_Alert_ON", "fault", f"{S} 364", mn=TBD, mx=TBD, unit="ns")
P("tSELF_TEST", "mbist", f"{S} 377", mx={"s": 5.4}, unit="s", variant={"density": "4Gb"})
for d, v in (("8Gb", 8.7), ("12Gb", 12.0), ("16Gb", 15.4), ("24Gb", 22), ("32Gb", 28.7), ("48Gb", 42), ("64Gb", 55.4)):
    P("tSELF_TEST", "mbist", f"{S} 377", mx={"s": v}, unit="s", variant={"density": d})
P("tSELF_REPAIR", "mbist", f"{S} 377", mx={"s": 5.6}, unit="s")
P("tLBDLY", "loopback", f"{S} 380", mx=ns(10), unit="ns", kind="output")
U("Table 377 lists no 6 Gb column although Tables 2/3 define 6 Gb; tSELF_TEST for 6 Gb is not given.")
P("tWCK2DQI_HF", "wck2dq", f"{S} 477", mn={"ps": 250}, mx={"ps": 600}, unit="ps", desc="DQ to WCK input offset, HF mode, up to 10667 Mbps", kind="eye")
P("tWCK2DQI_LF", "wck2dq", f"{S} 477", mn={"ps": 300}, mx={"ps": 900}, unit="ps", desc="up to 4800 Mbps", kind="eye")
P("tWCK2DQI_LF_L", "wck2dq", f"{S} 477", mn={"ps": 300}, mx={"ps": 900}, unit="ps", desc="up to 1600 Mbps", kind="eye")
P("tWCK2DQO_HF", "wck2dq", f"{S} 477", mn={"ps": 650}, mx={"ps": 1600}, unit="ps", desc="WCK to DQ output offset, HF", kind="output")
P("tWCK2DQO_LF", "wck2dq", f"{S} 477", mn={"ps": 650}, mx={"ps": 1900}, unit="ps", desc="up to 4800 Mbps", kind="output")
P("tWCK2DQO_LF_L", "wck2dq", f"{S} 477", mn={"ps": 650}, mx={"ps": 1900}, unit="ps", desc="up to 1600 Mbps", kind="output")
P("tWCK2DQI_temp", "wck2dq", f"{S} 477", mx={"ps_per_C": 0.6}, unit="ps/C", kind="eye", desc="HF 0.6 (0.5 above 4800 Mbps), LF 0.7")
P("tWCK2DQO_temp", "wck2dq", f"{S} 477", mx={"ps_per_C": 1.5}, unit="ps/C", kind="output", desc="HF 1.5 (1.4 above 4800 Mbps), LF 1.8")
P("tWCK2DQI_volt", "wck2dq", f"{S} 477", mx={"ps_per_50mV": 25}, unit="ps/50mV", kind="eye", desc="HF 25, LF 50, LF_L 80")
P("tWCK2DQO_volt", "wck2dq", f"{S} 477", mx={"ps_per_mV": 3.0}, unit="ps/mV", kind="output", desc="HF 3.0 (2.5 above 4800 Mbps), LF 5.0, LF_L 6.0")
U("Table 477: beyond 10667 Mbps every tWCK2DQ value is TBD; the column header layout of the per-speed ranges is garbled in the text (rendered table used).")
P("tDQSQ", "output", f"{S} 479", mx={"ui": 0.26}, unit="UI", kind="output", desc="RDQS to DQ skew per byte group: 0.26 UI at 6400 Mbps, 0.37 UI at 7500-9600, TBD above")
P("tQW", "output", f"{S} 479", mn=ex("tWCKH/L(abs)MIN - 0.17 UI (0.75 UI if tWCKH/L(abs)MIN >= 0.46 tWCK)"), unit="UI", kind="output")
P("tjitRDQS", "output", f"{S} 479", mx={"ui": 0.074}, unit="UI", kind="output", desc="RDQS UI jitter family (1UI avg 0.017, abs 1/2/3/4/5/6 UI 0.039/0.03/0.056/0.035/0.074/0.053)")
# clock families (Tables 465-476)
P("tCK(avg)", "clock", f"{S} 465-471 (p.532-534)", mn=ex("per CK frequency point (see [[clock]])"), mx=ns(50), unit="ns", kind="clock")
P("tCH(avg)", "clock", f"{S} 465-471", mn={"tck": 0.46}, mx={"tck": 0.54}, unit="tCK(avg)", kind="clock")
P("tCL(avg)", "clock", f"{S} 465-471", mn={"tck": 0.46}, mx={"tck": 0.54}, unit="tCK(avg)", kind="clock")
P("tCK(abs)", "clock", f"{S} 465-471", mn=ex("tCK(avg)MIN + tJIT(per)MIN"), unit="ns", kind="clock")
P("tCH(abs)", "clock", f"{S} 465-471", mn={"tck": 0.43}, mx={"tck": 0.57}, unit="tCK(avg)", kind="clock")
P("tCL(abs)", "clock", f"{S} 465-471", mn={"tck": 0.43}, mx={"tck": 0.57}, unit="tCK(avg)", kind="clock")
P("tJIT(per)", "clock", f"{S} 465-471", mn=ex("-X"), mx=ex("+X per CK point (see [[clock]])"), unit="ps", kind="clock")
P("tJIT(cc)", "clock", f"{S} 465-471", mx=ex("2 x tJIT(per) per CK point (see [[clock]])"), unit="ps", kind="clock")
P("tWCK(avg)", "clock", f"{S} 472-476", mn=ex("tCK(avg)/2"), mx=ns(25), unit="ns", kind="clock")
P("tWCKH(avg)", "clock", f"{S} 472-476", mn={"twck": 0.46}, mx={"twck": 0.54}, unit="tWCK(avg)", kind="clock")
P("tWCKL(avg)", "clock", f"{S} 472-476", mn={"twck": 0.46}, mx={"twck": 0.54}, unit="tWCK(avg)", kind="clock")
P("tWCKH(abs)", "clock", f"{S} 472-476", mn={"twck": 0.43}, mx={"twck": 0.57}, unit="tWCK(avg)", kind="clock")
P("tWCKL(abs)", "clock", f"{S} 472-476", mn={"twck": 0.43}, mx={"twck": 0.57}, unit="tWCK(avg)", kind="clock")
P("tJIT(per)_WCK", "clock", f"{S} 472-476", mx=ex("per WCK frequency point (see [[wck_clock]])"), unit="ps", kind="clock")
P("tJIT(cc)_WCK", "clock", f"{S} 472-476", mx=ex("per WCK frequency point (see [[wck_clock]])"), unit="ps", kind="clock")
U("Clock tables 470/471 (2667-3600 MHz CK) print tJIT TBD; WCK tables 472-476 stop at 5334 MHz WCK (10667 Mbps); the WCK period jitter columns are exactly half the cycle-to-cycle value where printed (1400/110/70 ps), applied to all points.")
U("Table 467 prints 1066.7 ps for the 937.5 MHz point and 937.6 ps for 1066.5 MHz (column labels swapped relative to frequency): recorded by frequency.")

# ---- command constraint rows (Tables 383-399); formulas are evaluated by crates/lpddr6/src/constraints.rs
CONSTRAINTS = [
    # name, from, to, relation, formula, src
    ("ACT->RD same bank", "ACT", "RD", "same_bank", "RU(tRCDr/tCK)", "383"),
    ("ACT->WR same bank", "ACT", "WR", "same_bank", "RU(tRCDw/tCK)", "383"),
    ("ACT->PRE same bank", "ACT", "PRE", "same_bank", "RU(tRAS/tCK)", "383"),
    ("PRE->ACT same bank", "PRE", "ACT", "same_bank", "RU(tRP/tCK)", "383"),
    ("ACT->ACT other bank", "ACT", "ACT", "diff_bank", "RU(tRRD/tCK)", "384/385"),
    ("ACT x4 window", "ACT", "ACT", "window4", "RU(tFAW/tCK)", "(tFAW = 4 tRRD)"),
    ("RD->RD", "RD", "RD", "any", "BL/n (same BG: Table 382 value above 6400 Mbps; else 6 for BL24, 12 for BL48; different BG 6/12)", "381/382/383-385"),
    ("RD->WR", "RD", "WR", "any", "tRTW (Tables 389/390, ODT dependent)", "383-390"),
    ("RD->PRE same bank", "RD", "PRE", "same_bank", "nRTP", "383"),
    ("WR->WR", "WR", "WR", "any", "BL/n", "383-385"),
    ("WR->RD same BG", "WR", "RD", "same_bg", "WL + BL/n_max + RU(tWTR_L/tCK)", "383/384"),
    ("WR->RD different BG", "WR", "RD", "diff_bg", "WL + BL/n_min + RU(tWTR_S/tCK)", "385"),
    ("WR->PRE same bank", "WR", "PRE", "same_bank", "WL + BL/n_max + nWTP", "383"),
    ("PRE->PRE", "PRE", "PRE", "same_bank", "4 (tPPD)", "383"),
    ("cmd->cmd even gap", "any", "any", "any", "2 nCK (every other cycle command protocol)", "384-388 note 2"),
    ("RDA->ACT same bank", "RD+AP", "ACT", "same_bank", "nRTP + RU(tRPpb/tCK)", "391"),
    ("WRA->ACT same bank", "WR+AP", "ACT", "same_bank", "WL + BL/n_max + nWTP + RU(tRPpb/tCK)", "391"),
    ("CAS(WS)->RD", "CAS", "RD", "any", "2 (WS cycle)", "394"),
    ("MRR->RD", "MRR", "RD", "any", "RL + BL/n_max + RD(tWCKPST/tCK) + 1", "399"),
    ("MRW->MRW", "MRW", "MRW", "any", "tMRD", "399"),
    ("RFFWFF", "WFF", "RFF", "any", "tWRWTR = WL + BL/n_max + Max(RU(7.5ns/tCK), 6nCK)", "398"),
    ("RDC chain", "RD", "RDC", "any", "tRTRRD = RL + BL/n_max + Max(RU(7.5ns/tCK), 6nCK)", "398"),
]
U("Table 381: for CK above 1600 MHz (WCK above 3200 MHz) the different-BG BL48 BL/n prints 6 (BL24 prints 6); a BL48 burst occupies 12 nCK of DQ bus, so 6 is read as a typo and 12 is used where the model derives it. BL48 BL/n_min prints 18 and BL/n_max 24 above 3200 MHz WCK (BL24: 6 and 12), recorded as printed.")
U("Tables 383-388 ACTIVATE row: Different-bank ACT to ACT is RU(tRRD/tCK) in both Table 384 and 385; tRRD has no same/different bank group split in Tables 414-423.")
U("Table 389/390 NOTE 1 of Table 390 cites MRcc OP[3] for WCK Frequency Mode while Table 389 cites MR11 OP[6]; MR11 OP[6] (WCKFM) is used for both.")
U("Tables 389/390 tRTW with ODT enabled uses ODTLon-RD and tODTon(min), RD(tRPST/tCK) (a DDR4 symbol): read postamble is tRDQSPST/tWCKPST in LPDDR6; tODTon(min) = 1.5 ns (Table 320); the ODT-enabled rows depend on ODTLon_RD which has TBD values (Table 331 TBD ODTLoff).")
U("Table 386-388 (DQ ODT enabled) list only READ rows; WRITE rows are as Tables 383-385.")
U("Table 394 note: 'Max(TBD, tWCKENL_CAS + tWCKPRE_Static)' - the TBD minimum is not specified; tWCKENL_CAS is not defined elsewhere (tWCKENL_FS of Table 261 is used).")
U("Table 395 prints TBD minimum delays from CAS(WS_OFF) to WR/RD/MRR/WFF/RFF/RDC (these need the new-sync start); not checked.")

TBD_NOTES = [
    "Every band row at 10667-14400 Mbps (bands 14-16) in Tables 49-72, 256-261, 269-281, 285-288, 289 is TBD: no limit is checkable there.",
    "Table 424 temperature derating, 9.3 rank-to-rank AC parameter, tAAD (ACT-1 to ACT-2 maximum gap) and BAT are TBD.",
]

# ---------------------------------------------------------------- band / latency data
def lat_key(c):
    return int(bool(c["rdbi"])) | int(bool(c["eff"])) << 1 | int(bool(c["dvfsl"])) << 2 | int(bool(c["wlp"])) << 3 | int(bool(c["rlp"])) << 4

LAT = {}  # key -> {mr1: [rl, wla, wlb, nwtp, nrtp24, nrtp48, nacu]}
for n, t in sorted(D["mr_latency_tables"].items(), key=lambda kv: int(kv[0])):
    k = lat_key(t["cfg"])
    assert k not in LAT, (n, k)
    LAT[k] = {int(c): r for c, r in t["rows"].items()}
    assert len(LAT[k]) in (5, 17), (n, len(LAT[k]))
# Tables 49-72 give link-protection rows with rdbi=None (read link protection and read DBI are exclusive).

# cross-checks
BT = {int(k): v for k, v in D["band_tables"].items()}
nacu15 = {r[0]: r[4] for r in BT[415]}
nacu20 = {r[0]: r[4] for r in BT[420]}
for k, rows in LAT.items():
    dv = (k >> 2) & 1
    for c, r in rows.items():
        want = (nacu20 if dv else nacu15).get(RATE_LO[c] if c else 80)
        if r[6] is not None and want is not None and r[6] != want:
            U(f"nACU mismatch: MR1 band {c} config key {k}: MR table {r[6]} vs Table {'420' if dv else '415'} {want}")
        if c < 14 and r[6] is None:
            U(f"unexpected TBD at band {c} key {k}")
# WL Set A/B vs WCK write sync table 260
for row in BT[260]:
    pass
wl_a = {i: LAT[0][i][1] for i in range(17)}
wl_b = {i: LAT[0][i][2] for i in range(17)}
for i, row in enumerate(BT[260]):
    if row[4] is not None and row[4] != wl_a[i]: U(f"WL set A band {i}: Table 49 {wl_a[i]} vs Table 260 {row[4]}")
    if row[5] is not None and row[5] != wl_b[i]: U(f"WL set B band {i}: Table 49 {wl_b[i]} vs Table 260 {row[5]}")
# RL vs Table 256 (rlp disabled, dvfsl disabled): set0 = no DBI no eff (key 0), set1 = DBI (key 1), set2 = DBI + eff (key 3)
for i, row in enumerate(BT[256]):
    for s, key in ((0, 0), (1, 1), (2, 3)):
        v = row[4 + s]
        w = LAT[key][i][0]
        if v is not None and w is not None and v != w:
            U(f"RL band {i} set {s}: Table 256 {v} vs Tables 49-52 {w}")
U("Tables 49-72 (RL/WL/nWTP/nRTP/nACU by MR1 OP[4:0]) and Tables 269-281/285-288 repeat the same numbers; the former are taken as the source and cross-checked against Tables 256, 260, 415, 420 by this generator (mismatches, if any, are listed in this file). Tables 285-288 print nRTP as TBD while 269-272 and 49-72 give values.")
U("Table 289 WL Set B band 0 extracts as '54' in the text; the page render shows 5 (Table 49 agrees).")
U("Section 7.4.2 and 7.5.3 (read/write latencies) are duplicated: Tables 268-281 vs 284-289 carry the same data with different table numbers.")
U("Tables 45/47: MR1 OP[7] 'Eff Latency' is read-only and set from the package configuration; Table 16 places WL in MR1 OP[7:4] and RL in MR2, inconsistent with Table 43/47 (RL/WL selected by MR1 OP[4:0]).")

# ---------------------------------------------------------------- write timing.toml
def fmt(x):
    if isinstance(x, bool): return "true" if x else "false"
    if isinstance(x, (int, float)): return repr(x)
    if isinstance(x, str): return json.dumps(x)
    if isinstance(x, list): return "[" + ", ".join(fmt(i) for i in x) + "]"
    if isinstance(x, dict): return "{ " + ", ".join(f"{k} = {fmt(v)}" for k, v in x.items()) + " }"
    if x is None: return '"TBD"'
    raise TypeError(x)

out = []
def w(x):
    for part in x.split('; ') if x.startswith(('band =','ck_mhz =','wck_mhz =','name =')) else [x]:
        out.append(part)
w("# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD209-6 for internal use; the specification itself is not reproduced.")
w("# @generated by tools/lpddr6/gen_timing.py. Do not edit.")
w("")
w("[meta]")
w('source = "JEDEC JESD209-6 LPDDR6 Standard, July 2025"')
w('schema = "[[band]] 17 operating bands (MR1 OP[4:0]); [[latency]] RL/WL/nWTP/nRTP/nACU per configuration and band (Tables 49-72); [[wck_sync]] Tables 256-260; [[ccd]] Table 382; [[nacu]] Tables 415/420; [[clock]]/[[wck_clock]] Tables 465-476; [[param]] scalar AC rows; [[constraint]] command-to-command formulas (Tables 383-399)"')
w('tbd_semantics = "a value printed TBD is recorded as the string TBD (or { tbd = true }); it is NOT a limit and the model does not check it"')
w('time_units = "ns, ps, us, ms, s, nCK, tCK; value forms: { ns = x }, { nck = n }, { max_ns_nck = [ns, nck] }, { expr = text }, { tbd = true }"')
w("")
for i in range(17):
    w("[[band]]")
    w(f"idx = {i}")
    w(f"mr1 = {i}")
    w(f"rate_mbps_lo = {RATE_LO[i]}")
    w(f"rate_mbps_hi = {RATE_HI[i]}")
    w(f"ck_mhz_lo = {CK_LO[i]}")
    w(f"ck_mhz_hi = {CK_HI[i]}")
    w(f"tck_min_ps = {CLK[CK_HI[i]][0]}")
    w(f'specified = {"true" if i <= 13 else "false"}')
    w('src = "JESD209-6 Table 289/415"')
    w("")
KEYS = sorted(LAT)
for k in KEYS:
    cfg = {"read_dbi": bool(k & 1), "eff": bool(k >> 1 & 1), "dvfsl": bool(k >> 2 & 1), "write_link_prot": bool(k >> 3 & 1), "read_link_prot": bool(k >> 4 & 1)}
    for c in sorted(LAT[k]):
        r = LAT[k][c]
        w("[[latency]]")
        w(f"band = {c}")
        for a, b in cfg.items(): w(f"{a} = {fmt(b)}")
        for nme, v in zip(["rl", "wl_a", "wl_b", "nwtp", "nrtp_bl24", "nrtp_bl48", "nacu"], r):
            w(f"{nme} = {fmt(v)}")
        w('src = "JESD209-6 Tables 49-72"')
        w("")
for t in (256, 257, 258, 259):
    rows = BT[t]
    for i, r in enumerate(rows):
        w("[[wck_sync]]")
        w("dir = \"read\"")
        w(f"band = {i}")
        w(f"table = {t}")
        w(f"read_link_prot = {fmt(t in (257, 259))}")
        w(f"dvfsl = {fmt(t in (258, 259))}")
        w(f"cols = {fmt(r[4:])}")
        w('layout = "' + ("rl set0,1,2 | tWCKENL_RD set0,1,2 | static | toggle | total half, full" if t in (256, 258) else "rl set0,1 | tWCKENL_RD set0,1 | static | toggle | total half, full") + '"')
        w("")
for i, r in enumerate(BT[260]):
    w("[[wck_sync]]")
    w("dir = \"write\"")
    w(f"band = {i}")
    w("table = 260")
    w(f"cols = {fmt(r[4:])}")
    w('layout = "WL setA,B | tWCKENL_WR setA,B | static | toggle | total half, full"')
    w("")
w("# Table 261 CAS WS: tWCKPRE_static(nCK), tWCKENL_FS(nCK) per band (static printed first)")
for i, (st, fs) in enumerate([(0, 2), (2, 2), (2, 2), (4, 3), (6, 3), (7, 4), (7, 4), (8, 5), (9, 6), (9, 6), (9, 7), (10, 8), (11, 9), (12, 10), (None, None), (None, None), (None, None)]):
    w("[[wck_sync]]")
    w("dir = \"cas\"")
    w(f"band = {i}")
    w("table = 261")
    w(f"cols = {fmt([st, fs])}")
    w('layout = "tWCKPRE_static | tWCKENL_FS"')
    w("")
for r in BT[382]:
    i = RATE_HI.index(r[1])
    w("[[ccd]]")
    w(f"band = {i}; bl24_same_bg = {r[4]}; bl48_same_bg = {r[5]}")
    w('src = "JESD209-6 Table 382 (BL/n for the same bank group; different BG 6 / 12)"')
    w("")
U("Table 382 has no row for 12800-14400 Mbps (band 16); BL/n there is TBD.")
for dv, tb in ((0, 415), (1, 420)):
    for r in BT[tb]:
        i = RATE_HI.index(r[1])
        w("[[nacu]]")
        w(f"band = {i}; dvfsl = {fmt(bool(dv))}; value = {fmt(r[4])}")
        w(f'src = "JESD209-6 Table {tb}"')
        w("")
for f, (tck, jp, jc) in CLK.items():
    w("[[clock]]")
    w(f"ck_mhz = {f}; tck_avg_min_ps = {tck}; tjit_per_ps = {fmt(jp if jp else 'TBD')}; tjit_cc_ps = {fmt(jc if jc else 'TBD')}")
    w('src = "JESD209-6 Tables 465-471"')
    w("")
for f, cc in WCKJ.items():
    w("[[wck_clock]]")
    w(f"wck_mhz = {f}; tjit_cc_ps = {cc}; tjit_per_ps = {cc // 2}")
    w('src = "JESD209-6 Tables 472-476"')
    w("")
for p in PARAMS:
    w("[[param]]")
    for k, v in p.items():
        w(f"{k} = {fmt(v)}")
    w("")
for c in CONSTRAINTS:
    w("[[constraint]]")
    w(f"name = {fmt(c[0])}; from = {fmt(c[1])}; to = {fmt(c[2])}; relation = {fmt(c[3])}")
    w(f"formula = {fmt(c[4])}")
    w(f'src = "JESD209-6 Table {c[5]}"')
    w("")
w("[tbd]")
w("notes = " + fmt(TBD_NOTES))
w("")
w("unresolved = [")
for u in UNRESOLVED:
    w("  " + json.dumps(u) + ",")
w("]")
open(os.path.join(ROOT, "docs/ref/lpddr6/timing.toml"), "w").write("\n".join(out) + "\n")

# ---------------------------------------------------------------- generated.rs
rs = []
r = rs.append
r("// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.")
r("// @generated by tools/lpddr6/gen_timing.py from tools/lpddr6/spec_data.json (JESD209-6 extraction). Do not edit.")
r("#![allow(clippy::all)]")
r("")
r("/// One of the 17 operating bands (MR1 OP[4:0]).")
r("#[derive(Clone, Copy, Debug)]")
r("pub struct Band { pub mr1: u8, pub rate_lo: u32, pub rate_hi: u32, pub ck_lo_mhz: u32, pub ck_hi_mhz: u32, pub specified: bool }")
r("pub static BANDS: [Band; 17] = [")
for i in range(17):
    r(f"    Band {{ mr1: {i}, rate_lo: {RATE_LO[i]}, rate_hi: {RATE_HI[i]}, ck_lo_mhz: {CK_LO[i]}, ck_hi_mhz: {CK_HI[i]}, specified: {str(i <= 13).lower()} }},")
r("];")
r("")
r("/// RL, WL set A, WL set B, nWTP, nRTP BL24, nRTP BL48, nACU; -1 = TBD (not specified).")
r("pub type LatRow = [i16; 7];")
r("/// Configuration key: bit0 read DBI, bit1 efficiency, bit2 DVFSL, bit3 write link protection, bit4 read link protection.")
r("pub static LATENCY: &[(u8, [LatRow; 17])] = &[")
for k in KEYS:
    rows = []
    for c in range(17):
        rw = LAT[k].get(c)
        rows.append("[" + ", ".join(str(-1 if v is None else v) for v in rw) + "]" if rw else "[-1; 7]")
    r(f"    ({k}, [{', '.join(rows)}]),")
r("];")
r("")
r("/// WCK2CK sync parameters, read (links protection off), per band: [rl set0,1,2, tWCKENL_RD set0,1,2, static, toggle, total half, total full]; -1 = TBD / not applicable.")
for name, t, n in (("WCK_RD_T256", 256, 10), ("WCK_RD_T257", 257, 8), ("WCK_RD_T258", 258, 10), ("WCK_RD_T259", 259, 8)):
    r(f"pub static {name}: &[[i16; {n}]] = &[")
    for row in BT[t]:
        r("    [" + ", ".join(str(-1 if v is None else v) for v in row[4:]) + "],")
    r("];")
r("/// Write: [WL A, WL B, tWCKENL_WR A, B, static, toggle, total half, total full]")
r("pub static WCK_WR_T260: &[[i16; 8]] = &[")
for row in BT[260]:
    r("    [" + ", ".join(str(-1 if v is None else v) for v in row[4:]) + "],")
r("];")
r("/// CAS WS: [tWCKPRE_static, tWCKENL_FS]")
r("pub static WCK_CAS_T261: [[i16; 2]; 17] = [")
for st, fs in [(0, 2), (2, 2), (2, 2), (4, 3), (6, 3), (7, 4), (7, 4), (8, 5), (9, 6), (9, 6), (9, 7), (10, 8), (11, 9), (12, 10), (None, None), (None, None), (None, None)]:
    r(f"    [{-1 if st is None else st}, {-1 if fs is None else fs}],")
r("];")
r("/// BL/n for the same bank group above 6400 Mbps (Table 382): [BL24, BL48] per band; 0 = use the BL/n of Table 381 (6 / 12).")
r("pub static CCD_SAME_BG: [[i16; 2]; 17] = [")
ccd = {RATE_HI.index(x[1]): (x[4], x[5]) for x in BT[382]}
for i in range(17):
    a = ccd.get(i, (-1, -1))
    r(f"    [{a[0]}, {a[1]}],")
r("];")
r("/// tCK(avg) minimum per CK upper limit point in ps (Tables 465-471) by band.")
r("pub static TCK_MIN_PS: [f64; 17] = [" + ", ".join(repr(float(CLK[CK_HI[i]][0])) for i in range(17)) + "];")
r("/// Core AC (Tables 414-423, CK up to 2667 MHz) in ns, index = dvfsl*4 + write_link_prot*2 + eff: [tRCDw, tRCDr, tACU, tRPab - nACU, tRPpb - nACU, tRTP - BL/n, tWTP, tWTR_S, tWTR_L].")
r("pub static CORE_AC: [[f64; 9]; 8] = [")
for k in range(8):
    v = CORE_NUM[(k >> 2 & 1, k >> 1 & 1, k & 1)]
    r("    [" + ", ".join(repr(float(x)) for x in v) + "],")
r("];")
r("/// Refresh: per density in Gb [4,6,8,12,16,24,32,48,64]: tRFCab, tRFCdb in ns (0 = TBD).")
r("pub static TRFC_NS: [(u8, u16, u16); 9] = [" + ", ".join(f"({d}, {RFC_AB[str(d)+'Gb'] or 0}, {RFC_DB[str(d)+'Gb'] or 0})" for d in (4, 6, 8, 12, 16, 24, 32, 48, 64)) + "];")
# H-matrix generated separately (link_ecc.rs)
open(os.path.join(ROOT, "crates/lpddr6/src/generated.rs"), "w").write("\n".join(rs) + "\n")
print("timing.toml rows:", len(PARAMS), "params,", len(KEYS), "latency configs;", len(UNRESOLVED), "unresolved")
