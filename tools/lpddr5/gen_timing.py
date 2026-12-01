#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Generates docs/ref/lpddr5/timing.toml from the JESD209-5C tables (transcribed inline; no spec prose is copied, only
# parameter names, numbers and short citations).
# Usage: python3 -I tools/lpddr5/gen_timing.py docs/ref/lpddr5/timing.toml
#
# Row model. Every limit of the device model is one [[param]] row:
#   id      unique row id
#   name    the printed parameter name (a rule name of crates/lpddr5 when it is a checked limit)
#   cfg     the configuration the row applies to (a key of CFGS below; "*" = every configuration)
#   min/max {ns = X} | {nck = N} | {rule = "max", ns = X, nck = N} | {expr = "..."}  (a missing key = no limit printed)
#   src     "JESD209-5C §x.y Table n (p.N)"; p.N = printed page number
import sys

OUT = sys.argv[1]
rows = []
unresolved = []

def fmt(x):
    if isinstance(x, bool): return "true" if x else "false"
    if isinstance(x, (int, float)): return repr(x)
    if isinstance(x, str): return '"' + x.replace("\\", "\\\\").replace('"', '\\"') + '"'
    if isinstance(x, (list, tuple)): return "[" + ", ".join(fmt(i) for i in x) + "]"
    if isinstance(x, dict): return "{ " + ", ".join(f"{k} = {fmt(i)}" for k, i in x.items()) + " }"
    raise TypeError(x)

def mx(ns, nck): return {"rule": "max", "ns": ns, "nck": nck}
def ns(x): return {"ns": x}
def nck(x): return {"nck": x}
def ex(s): return {"expr": s}

def P(id, name, cfg, mn=None, mxv=None, unit="-", src="", notes=(), group="core", desc=""):
    r = {"id": id, "name": name, "group": group, "cfg": cfg}
    if desc: r["desc"] = desc
    if mn is not None: r["min"] = mn
    if mxv is not None: r["max"] = mxv
    r["unit"] = unit
    r["src"] = src
    if notes: r["notes"] = list(notes)
    rows.append(r)

def U(s): unresolved.append(s)

# ---------------------------------------------------------------------------------------------------------------------
# Core AC timing, §9 Tables 381-405. A configuration is  <kind>.<org>.<width>.<mode>
#   kind  L5 (MR8 OP[1:0]=00) | L5X (=01);  org BG | B16 | B8;  width x16 | x8 (byte mode);
#   mode  base | wecc (write link ECC) | dvfsc (DVFSC enabled) | edvfsc (enhanced DVFSC, LPDDR5X only)
# The spec prints the base table (BG mode, x16) and per-mode deltas ("the rest is the same as BG mode"); the generator
# applies the deltas exactly as printed.
# ---------------------------------------------------------------------------------------------------------------------
def L5_base(org, width, mode):
    """Resolved LPDDR5 core limits for one configuration: dict name -> (min form, cite)."""
    t = {}
    # Table 381 (p.519): BG mode x16, DVFSC disabled, write link ECC disabled.
    t["tRCD"] = (mx(18, 2), "Table 381 note 2: ACT-2 to RD/MWR and every other tRCD use")
    t["tRCD_WR"] = (mx(18, 2), "Table 381 (one tRCD value; LPDDR5 has no separate ACT-2 to WR value)")
    t["tRPab"] = (mx(21, 2), "Table 381")
    t["tRPpb"] = (mx(18, 2), "Table 381")
    t["tRAS"] = (mx(42, 3), "Table 381")
    t["tWR"] = (mx(34, 3), "Table 381")
    t["tRRD"] = (mx(5, 2), "Table 381")
    t["tFAW"] = (ns(20), "Table 381")
    t["tWTR_S"] = (mx(6.25, 4), "Table 381")
    t["tWTR_L"] = (mx(12, 4), "Table 381")
    t["tPPD"] = (nck(2), "Table 381")
    tab = "Table 381"
    if org == "B16":
        # Table 382: 16B has one tWTR (no bank groups)
        t.pop("tWTR_S"); t.pop("tWTR_L"); t["tWTR"] = (mx(12, 4), "Table 382"); tab = "Table 382"
    if org == "B8":
        t.pop("tWTR_S"); t.pop("tWTR_L")
        t["tRRD"] = (mx(10, 2), "Table 383"); t["tFAW"] = (ns(40), "Table 383"); t["tWTR"] = (mx(12, 4), "Table 383")
    if mode == "wecc":
        if org == "BG":
            t["tWR"] = (mx(38, 3), "Table 387"); t["tWTR_S"] = (mx(10.25, 4), "Table 387"); t["tWTR_L"] = (mx(16, 4), "Table 387")
        elif org == "B8":
            t["tWR"] = (mx(38, 3), "Table 388"); t["tWTR"] = (mx(16, 4), "Table 388")
        else:
            return None   # 16B mode with write link ECC: no table printed (UNRESOLVED U1)
    if mode == "dvfsc":
        if org == "BG":
            return None   # Table 12: BG mode not supported with DVFSC
        t["tRCD"] = (mx(19, 2), "Table 391 note 2"); t["tRCD_WR"] = (mx(19, 2), "Table 391")
        t["tRPab"] = (mx(21, 2), "Table 391"); t["tRPpb"] = (mx(18, 2), "Table 391")
        t["tRAS"] = (mx(42, 3), "Table 391"); t["tWR"] = (mx(41, 3), "Table 391")
        t["tRRD"] = (mx(5, 2), "Table 391"); t["tFAW"] = (ns(20), "Table 391"); t["tWTR"] = (mx(19, 4), "Table 391")
        if org == "B8":
            t["tRRD"] = (mx(10, 2), "Table 392"); t["tFAW"] = (ns(40), "Table 392")
    if width == "x8":
        # byte mode deltas (Tables 384-386, 389-390, 393-394): only tWR and tWTR change
        if mode == "base":
            t["tWR"] = (mx(36, 3), "Table 384-386")
            if org == "BG": t["tWTR_S"] = (mx(8.25, 4), "Table 384"); t["tWTR_L"] = (mx(14, 4), "Table 384")
            else: t["tWTR"] = (mx(14, 4), "Table 385/386")
        elif mode == "wecc":
            t["tWR"] = (mx(40, 3), "Table 389/390")
            if org == "BG": t["tWTR_S"] = (mx(12.25, 4), "Table 389"); t["tWTR_L"] = (mx(18, 4), "Table 389")
            else: t["tWTR"] = (mx(18, 4), "Table 390")
        elif mode == "dvfsc":
            t["tWR"] = (mx(43, 3), "Table 393/394"); t["tWTR"] = (mx(21, 4), "Table 393/394")
    return t

def L5X_base(org, width, mode):
    """Resolved LPDDR5X core limits. Tables 396-405 (p.524-528). LPDDR5X has BG and 16B only (Table 13)."""
    if org == "B8": return None
    t = {}
    t["tRCD"] = (mx(18, 2), "Table 396 note 2")
    t["tRCD_WR"] = (mx(8, 2), "Table 396 note 1: ACT-2 to WR")
    t["tRPab"] = (mx(21, 2), "Table 396"); t["tRPpb"] = (mx(18, 2), "Table 396")
    t["tRAS"] = (mx(42, 3), "Table 396"); t["tWR"] = (mx(34, 3), "Table 396")
    t["tRRD"] = (mx(3.75, 2), "Table 396"); t["tFAW"] = (ns(15), "Table 396")
    t["tWTR_S"] = (mx(6.25, 4), "Table 396"); t["tWTR_L"] = (mx(12, 4), "Table 396"); t["tPPD"] = (nck(2), "Table 396")
    if org == "B16":
        t.pop("tWTR_S"); t.pop("tWTR_L"); t["tWTR"] = (mx(12, 4), "Table 397")
    if mode == "wecc":
        if org != "BG": return None   # Tables 400/401 are BG only
        t["tWR"] = (mx(38, 3), "Table 400"); t["tWTR_S"] = (mx(10.25, 4), "Table 400"); t["tWTR_L"] = (mx(16, 4), "Table 400")
    if mode == "dvfsc":
        if org != "B16": return None  # Tables 402/403 are 16B only
        t["tRCD"] = (mx(19, 2), "Table 402 note 2"); t["tRCD_WR"] = (mx(9, 2), "Table 402 note 1")
        t["tRPab"] = (mx(21, 2), "Table 402"); t["tRPpb"] = (mx(18, 2), "Table 402")
        t["tWR"] = (mx(41, 3), "Table 402"); t["tRRD"] = (mx(3.75, 2), "Table 402"); t["tFAW"] = (ns(15), "Table 402")
        t["tWTR"] = (mx(19, 4), "Table 402")
    if mode == "edvfsc":
        if org != "B16": return None  # Tables 404/405 are 16B only
        t["tRCD"] = (mx(20, 2), "Table 404 note 2"); t["tRCD_WR"] = (mx(9, 2), "Table 404 note 1")
        t["tRPab"] = (mx(23, 2), "Table 404"); t["tRPpb"] = (mx(20, 2), "Table 404")
        t["tWR"] = (mx(41, 3), "Table 404"); t["tRRD"] = (mx(3.75, 2), "Table 404"); t["tFAW"] = (ns(15), "Table 404")
        t["tWTR"] = (mx(19, 4), "Table 404")
    if width == "x8":
        if mode == "base":
            t["tWR"] = (mx(36, 3), "Table 398/399")
            if org == "BG": t["tWTR_S"] = (mx(8.25, 4), "Table 398"); t["tWTR_L"] = (mx(14, 4), "Table 398")
            else: t["tWTR"] = (mx(14, 4), "Table 399")
        elif mode == "wecc":
            t["tWR"] = (mx(40, 3), "Table 401"); t["tWTR_S"] = (mx(12.25, 4), "Table 401"); t["tWTR_L"] = (mx(18, 4), "Table 401")
        elif mode == "dvfsc":
            t["tWR"] = (mx(43, 3), "Table 403"); t["tWTR"] = (mx(21, 4), "Table 403")
        elif mode == "edvfsc":
            t["tWR"] = (mx(43, 3), "Table 405"); t["tWTR"] = (mx(21, 4), "Table 405")
    return t

PAGES = {"Table 381": 519, "Table 382": 519, "Table 383": 520, "Table 384": 520, "Table 385": 520, "Table 386": 520,
         "Table 387": 521, "Table 388": 521, "Table 389": 521, "Table 390": 521, "Table 391": 522, "Table 392": 522,
         "Table 393": 522, "Table 394": 522, "Table 396": 523, "Table 397": 523, "Table 398": 524, "Table 399": 524,
         "Table 400": 525, "Table 401": 525, "Table 402": 526, "Table 403": 526, "Table 404": 527, "Table 405": 527}

def src_of(cite, kind):
    first = cite.split()[0] + " " + cite.split()[1].split("/")[0].split(":")[0].rstrip(",")
    pg = PAGES.get(first)
    sec = "9.2" if kind == "L5" else "9.3"
    return f"JESD209-5C §{sec} {cite}" + (f" (p.{pg})" if pg else "")

CFGS = []
for kind, fn in (("L5", L5_base), ("L5X", L5X_base)):
    for org in ("BG", "B16", "B8"):
        for width in ("x16", "x8"):
            for mode in ("base", "wecc", "dvfsc", "edvfsc"):
                if kind == "L5" and mode == "edvfsc": continue
                t = fn(org, width, mode)
                cfg = f"{kind}.{org}.{width}.{mode}"
                if t is None: continue
                CFGS.append(cfg)
                for name, (form, cite) in t.items():
                    P(f"{name}@{cfg}", name, cfg, mn=form, src=src_of(cite, kind))
                # tRC = tRAS + tRP (all-bank precharge) / per-bank precharge, Table 381 "ACTIVATE-to-ACTIVATE (same bank)"
                P(f"tRC_ab@{cfg}", "tRC", cfg, mn=ex("tRAS + tRPab"), src=src_of("Table 381" if kind == "L5" else "Table 396", kind),
                  notes=("with all-bank precharge",))
                P(f"tRC_pb@{cfg}", "tRC(pb)", cfg, mn=ex("tRAS + tRPpb"), src=src_of("Table 381" if kind == "L5" else "Table 396", kind),
                  notes=("with per-bank precharge",))
                P(f"tRAS_max@{cfg}", "tRAS(max)", cfg, mxv=ex("min(9 * tREFI * RefreshRate, 70.2 us)"),
                  src=src_of("Table 381" if kind == "L5" else "Table 396", kind))
                P(f"tRBTP@{cfg}", "tRBTP", cfg, mn=ex("CKR=2:1: max(7.5ns, 4nCK) - 4nCK ; CKR=4:1: max(7.5ns, 2nCK) - 2nCK"),
                  src=src_of("Table 381" if kind == "L5" else "Table 396", kind),
                  notes=("DVFSC / enhanced DVFSC tables print 8.5 ns instead of 7.5 ns (Tables 391, 402, 404)",))
U("Core AC timing: 16B mode with write link ECC is not printed in §9.2 (Tables 387-390 are BG and 8B only) nor in §9.3 (Tables 400/401 are BG only); the "
  "generator emits no row for that configuration and the model reports MR(combination) there (defined here).")
U("Table 381-386 print the ruled frequency header as rotated digits; the frequency list (133..800 MHz, 11 columns) was read from Table 12/Table 66 rows. "
  "All values of a row are identical across the columns, so the row is configuration-keyed, not frequency-keyed.")
U("Table 391/402/404 print 'max(19ns 2nCK)' / 'max(20ns 2nCK)' without a comma; read as max(Xns, 2nCK).")

# --- other speed independent AC timing -----------------------------------------------------------------------------
G = "other"
S = lambda s: "JESD209-5C " + s
P("tCCDMW_same", "tCCDMW(same)", "*", mn=ex("4*BL/n (16B; 8B CKR=4:1) | 2*BL/n (8B CKR=2:1)"), src=S("§7.4.9 Table 231 (p.269)"), group=G)
P("tCCDMW_diff", "tCCDMW(diff)", "*", mn=ex("BL/n"), src=S("§7.4.9 Table 231 (p.269)"), group=G)
P("tRTW", "tRTW", "*", mn=ex("RL + BL/n_{max|min} + RU(tWCK2DQO(max)/tCK) [+ RD(tRPST/tCK) - ODTLon - RD(tODTon(min)/tCK) + 1 (DQ ODT)] - WL [+1 (RDQS / DFE / per-pin DFE)]"),
  src=S("§8.2.2.1 Tables 347-349 (p.487-489); §8.2.2.2 Tables 350-352"), group=G,
  notes=("BG same BG: BL/n_max; different BG: BL/n_min; 16B/8B: BL/n",))
P("tWTR_cmd", "WRITE-to-READ", "*", mn=ex("WL + BL/n_{max (same BG) | min (diff BG) | n} + 1? + RU(tWTR_{L|S}/tCK)"), src=S("§8.2 Tables 340-346 (p.483-486)"), group=G)
P("tRTP_pre", "READ-to-PRECHARGE", "*", mn=ex("BL/n_min + RU(tRBTP/tCK) - 1 + 1 (see Tables 340/343/345; spec prints BL/n_min + 1? + RU(tRBTP/tCK))"), src=S("§8.2 Tables 340,343,345; §7.4.4 Table 221"), group=G)
P("tWR_pre", "WRITE-to-PRECHARGE", "*", mn=ex("WL + BL/n_min + 1 + RU(tWR/tCK)  (BG: BL/n_min; 16B/8B: BL/n)"), src=S("§8.2 Tables 340,343,345"), group=G)
P("tPPD", "tPPD", "*", mn=nck(2), src=S("§9.2 Table 381 / §9.3 Table 396"), group=G)
P("PRE_to_cmd", "PRECHARGE-to-PRECHARGE", "*", mn=nck(2), src=S("§8.2 Tables 340-346 (PRECHARGE row, PRECHARGE column)"), group=G)
# Refresh (Table 239-241)
RFC = {  # density Gb: (tRFCab, tRFCpb, tpbR2pbR)
    2: (130, 60, 60), 3: (180, 90, 90), 4: (180, 90, 90), 6: (210, 120, 90), 8: (210, 120, 90), 12: (280, 140, 90),
    16: (280, 140, 90), 24: (380, 190, 90), 32: (380, 190, 90)}
RFM = {8: (210, 170), 12: (280, 190), 16: (280, 190), 24: (380, 260), 32: (380, 260)}
RFM8 = {24: (380, 260), 32: (380, 260)}
RFC_EDV = {8: (230, 130, 100, 230, 170), 12: (300, 150, 100, 300, 190), 16: (300, 150, 100, 300, 190), 24: (410, 205, 100, 410, 260), 32: (410, 205, 100, 410, 260)}
for d, (ab, pb, pp) in RFC.items():
    P(f"tRFCab@{d}", "tRFCab", f"d{d}", mn=ns(ab), unit="ns", src=S("§7.5.2 Table 240 (p.288) BG/16B; Table 241 (p.289) 8B"), group="refresh")
    P(f"tRFCpb@{d}", "tRFCpb", f"d{d}", mn=ns(pb), unit="ns", src=S("§7.5.2 Table 240 (p.288); Table 241 (p.289)"), group="refresh")
    P(f"tpbR2pbR@{d}", "tpbR2pbR", f"d{d}", mn=ns(pp), unit="ns", src=S("§7.5.2 Table 240 (p.288); Table 241 (p.289)"), group="refresh")
for d, (ab, pb) in RFM.items():
    P(f"tRFMab@{d}", "tRFMab", f"d{d}", mn=ns(ab), unit="ns", src=S("§7.5.2 Table 240 (p.288) (BG/16B); 8B mode only 24/32 Gb, Table 241"), group="refresh")
    P(f"tRFMpb@{d}", "tRFMpb", f"d{d}", mn=ns(pb), unit="ns", src=S("§7.5.2 Table 240 (p.288)"), group="refresh")
for d, (ab, pb, pp, mab, mpb) in RFC_EDV.items():
    P(f"tRFCab_edvfsc@{d}", "tRFCab(edvfsc)", f"d{d}", mn=ns(ab), unit="ns", src=S("§7.5.2 Table 240 note 5 (p.288), Enhanced DVFSC enabled"), group="refresh")
    P(f"tRFCpb_edvfsc@{d}", "tRFCpb(edvfsc)", f"d{d}", mn=ns(pb), unit="ns", src=S("§7.5.2 Table 240 note 5 (p.288)"), group="refresh")
    P(f"tpbR2pbR_edvfsc@{d}", "tpbR2pbR(edvfsc)", f"d{d}", mn=ns(pp), unit="ns", src=S("§7.5.2 Table 240 note 5 (p.288)"), group="refresh")
    P(f"tRFMab_edvfsc@{d}", "tRFMab(edvfsc)", f"d{d}", mn=ns(mab), unit="ns", src=S("§7.5.2 Table 240 note 5 (p.288)"), group="refresh")
    P(f"tRFMpb_edvfsc@{d}", "tRFMpb(edvfsc)", f"d{d}", mn=ns(mpb), unit="ns", src=S("§7.5.2 Table 240 note 5 (p.288)"), group="refresh")
P("tpbR2act_bg", "tpbR2act", "*", mn=ns(7.5), unit="ns", src=S("§7.5.2 Table 240 (p.288) (BG/16B mode)"), group="refresh")
P("tpbR2act_8b", "tpbR2act(8B)", "*", mn=ns(10), unit="ns", src=S("§7.5.2 Table 241 (p.289) (8B mode)"), group="refresh")
P("tREFW", "tREFW", "*", mn=ns(32e6), mxv=ns(32e6), unit="ns", src=S("§7.5.2 Tables 240/241 (32 ms, 1x refresh)"), group="refresh", notes=("max applies at <= 85 C",))
P("tREFI", "tREFI", "*", mn=ns(3906), unit="ns", src=S("§7.5.2 Tables 240/241 (3.906 us average REFab interval)"), group="refresh", desc="average, 8192 REFab per tREFW")
P("tREFIpb", "tREFIpb", "*", mn=ns(488), unit="ns", src=S("§7.5.2 Tables 240/241 (488 ns average REFpb interval)"), group="refresh")
P("R_refw", "R", "*", mn=nck(8192), unit="commands", src=S("§7.5.2 Tables 240/241"), group="refresh", desc="REFab commands per tREFW")
# Table 239 per MR4 refresh multiplier
T239 = [("00001", 8, 1, 2), ("00010", 6, 1, 2), ("00011", 4, 2, 3), ("00100", 3.3, 2, 3), ("00101", 2.5, 3, 4), ("00110", 2.0, 4, 5),
        ("00111", 1.7, 5, 6), ("01000", 1.3, 6, 7), ("01001", 1.0, 8, 9), ("01010", 0.7, 8, 9), ("01011", 0.5, 8, 9),
        ("01100", 0.25, 8, 9), ("01101", 0.25, 8, 9), ("01110", 0.125, 8, 9), ("01111", 0.125, 8, 9)]
for code, mult, pp, gap in T239:
    P(f"refresh_mr4_{code}", "REF(postpone)", f"mr4_{code}", mn=nck(pp), mxv=nck(gap), unit="postponed/interval",
      src=S("§7.5.2 Table 239 (p.287)"), group="refresh",
      desc=f"MR4 OP[4:0]={code}B, multiplier {mult}x: max {pp} pulled-in or postponed REFab; max interval between REFab = {gap} x tREFIe; <= 16 REFab per burst",
      notes=(f"multiplier = {mult}",))
U("Table 239 row 00010B prints the effective interval as '6 x tRFFI' (typo for tREFI); read as 6 x tREFI.")
U("Table 239 'Max Interval between two REFab' for MR4 = 01010B..01111B prints 9 x tREFIe and the burst interval max(2 x tREFIe, 16 x tRFCab) only in the last column; the first row group lists 2 x tREFIe.")

# Self refresh / power down / DSM / MRW / FSP / init / ZQ (Tables 20-24, 242-252, 256)
def PS(id, name, mn=None, mxv=None, unit="ns", src="", group="pm", desc="", notes=()):
    P(id, name, "*", mn=mn, mxv=mxv, unit=unit, src=S(src), group=group, desc=desc, notes=notes)

PS("tINIT0", "tINIT0", mxv=ns(20e6), src="§4.1.1 Table 20 (p.29)", group="init", desc="max voltage ramp time")
PS("tINIT1", "tINIT1", mn=ns(200e3), src="§4.1.1 Table 20 (p.29)", group="init", desc="min RESET_n low after the ramp")
PS("tINIT2", "tINIT2", mn=ns(10), src="§4.1.1 Table 20 (p.29)", group="init", desc="min CS low before RESET_n high")
PS("tINIT3", "tINIT3", mn=ns(2e6), src="§4.1.1 Table 20 (p.29)", group="init", desc="min CS low after RESET_n high")
PS("tINIT4", "tINIT4", mn=nck(5), unit="tCK", src="§4.1.1 Table 20 (p.29)", group="init", desc="min stable clock before first CS high")
PS("tINIT5", "tINIT5", mn=ns(2e3), src="§4.1.1 Table 20 (p.29)", group="init", desc="min idle before first MRW/MRR")
PS("tPW_RESET", "tPW_RESET", mn=ns(100), src="§4.1.3 Table 21 (p.30)", group="init")
PS("tCKb_min", "tCKb(min)", mn=ns(18), src="§4.1.1 Table 20 note 1 (p.29)", group="init", desc="min tCKb guaranteed by DRAM test; boot clock")
PS("tZQCAL4", "tZQCAL4", mn=ns(1500), src="§4.2.1.1 Table 24 (p.39)", group="zq", desc="NZQ <= 4")
PS("tZQCAL8", "tZQCAL8", mn=ns(3000), src="§4.2.1.1 Table 24 (p.39)", group="zq", desc="4 < NZQ <= 8")
PS("tZQCAL16", "tZQCAL16", mn=ns(6000), src="§4.2.1.1 Table 24 (p.39)", group="zq", desc="8 < NZQ <= 16")
PS("tZQLAT", "tZQLAT", mn=mx(30, 4), src="§4.2.1.1 Table 24 (p.39); Table 20", group="zq")
PS("tZQRESET", "tZQRESET", mn=mx(50, 3), src="§4.2.1.3 Table 24 (p.39)", group="zq")
PS("tZQSTOP", "tZQSTOP", mxv=ns(30), src="§4.2.1.2 Table 24 (p.39)", group="zq")
PS("tZQINT", "tZQINT", mxv=ex("MR28 OP[3:2]: 32 | 64 | 128 | 256 ms"), unit="ms", src="§4.2.1.1 Table 24 (p.39)", group="zq")
PS("tESPD", "tESPD", mn=nck(2), unit="nCK", src="§7.5.4.4 Table 242 (p.297)", desc="SRE to PDE (also 1.75 ns, note 1)")
PS("tSR", "tSR", mn=mx(15, 2), src="§7.5.4.4 Table 242 (p.297)", desc="min self refresh time, entry to exit")
PS("tXSR", "tXSR", mn=ex("tRFCab + max(7.5ns, 2nCK)"), src="§7.5.4.4 Table 242 (p.297)", desc="exit self refresh to valid commands")
PS("tSRECK", "tSRECK", mn=mx(5, 3), src="§7.5.4.4 Table 242 (p.297)", desc="valid clock after SRE")
PS("tCKSSR", "tCKSSR", mn=ex("2 x tCK + tXP"), src="§7.5.4.4 Table 242 (p.297)", desc="valid clock before valid command")
PS("tCSPD", "tCSPD", mn=ex("10.0 ns + 1 tCK"), src="§7.5.7.4 Table 245 (p.331)", desc="PDE to CS high")
PS("tCMDPD", "tCMDPD", mn=nck(3), unit="nCK", src="§7.5.7.4 Table 245 (p.331)", desc="valid command to PDE")
PS("tCSLCK", "tCSLCK", mn=mx(5, 3), src="§7.5.7.4 Table 245 (p.331)", desc="valid clock after PDE")
PS("tCKCSH", "tCKCSH", mn=nck(2), unit="nCK", src="§7.5.7.4 Table 245 (p.331)", desc="valid clock before CS high")
PS("tCACSH", "tCACSH", mn=ns(1.75), src="§7.5.7.4 Table 245 (p.331)", desc="CA low before CS high")
PS("tXP", "tXP", mn=mx(7, 3), src="§7.5.7.4 Table 245 (p.331)", desc="power-down exit to next valid command")
PS("tCSH", "tCSH", mn=ns(3), src="§7.5.7.4 Table 245 (p.331)", desc="min CS high pulse at PDX")
PS("tCSL", "tCSL", mn=ns(4), src="§7.5.7.4 Table 245 (p.331)", desc="min CS low at PDX")
PS("tCSCAL", "tCSCAL", mn=ns(1.75), src="§7.5.7.4 Table 245 (p.331)", desc="min CA low at PDX")
PS("tMRWPD", "tMRWPD", mn=mx(14, 6), src="§7.5.7.4 Table 245 (p.331)", desc="MRW to PDE")
PS("tZQPD", "tZQPD", mn=nck(3), unit="nCK", src="§7.5.7.4 Table 245 (p.331)", desc="ZQ start/latch to PDE")
PS("tOSCPD", "tOSCPD", mn=mx(40, 8), src="§7.5.7.4 Table 245 (p.331)", desc="MPC oscillator start/stop to PDE")
PS("tPDECSODTOFF", "tPDECSODTOFF", mxv=ex("10 ns + 1 tCK"), src="§7.5.7.4 Table 245 (p.331); Table 249", desc="PD/DSM entry to CS ODT off")
PS("tPDXCSODTON", "tPDXCSODTON", mxv=ns(20), src="§7.5.7.4 Table 245 (p.331); Table 249", desc="PD exit to CS ODT on")
# data bus ODT turn on / off (device outputs, probed at the pins): Table 263 (target ODT, E-DVFSC off / on), Table 276 (NT-ODT write), Table 284 (NT-ODT read)
PS("tODTon", "tODTon", mn=ns(1.5), mxv=ns(3.5), src="§7.6.4.2.2 Table 263 (p.359); §7.6.5.2 Table 276 (p.374)", group="odt", desc="data bus ODT turn on, min = leaving Hi-Z, max = fully on (E-DVFSC off)")
PS("tODToff", "tODToff", mn=ns(1.5), mxv=ns(3.5), src="§7.6.4.2.2 Table 263 (p.359); §7.6.5.2 Table 276 (p.374)", group="odt", desc="data bus ODT turn off, min = starts to turn off, max = Hi-Z (E-DVFSC off)")
PS("tODTon_edvfsc", "tODTon_edvfsc", mxv=ns(3.9), src="§7.6.4.2.2 Table 263 (p.359) (MR19 OP[1:0] = 10B)", group="odt", desc="data bus ODT turn on, max with E-DVFSC")
PS("tODToff_edvfsc", "tODToff_edvfsc", mxv=ns(3.9), src="§7.6.4.2.2 Table 263 (p.359) (MR19 OP[1:0] = 10B)", group="odt", desc="data bus ODT turn off, max with E-DVFSC")
PS("tODT_RDon", "tODT_RDon", mn=ns(1.5), mxv=ns(3.5), src="§7.6.5.2 Table 284 (p.382)", group="odt", desc="non-target ODT turn on after a read")
PS("tODT_RDoff", "tODT_RDoff", mn=ns(1.5), mxv=ns(3.5), src="§7.6.5.2 Table 284 (p.382)", group="odt", desc="non-target ODT turn off before a read")
PS("tPDN", "tPDN", mn=ex("10 ns + 1 tCK"), src="§7.5.8 Table 249 (p.333)", desc="min interval between DSM entry and exit")
PS("tPDN_DSM", "tPDN_DSM", mn=ns(4e6), src="§7.5.8 Table 249 (p.333)", desc="min DSM duration (IDD6DS compliance)")
PS("tXSR_DSM", "tXSR_DSM", mn=ns(200e3), src="§7.5.8 Table 249 (p.333)", desc="DSM exit to SRX")
PS("tXDSM_XP", "tXDSM_XP", mn=ns(190e3), src="§7.5.8 Table 249 (p.333)", desc="DSM exit to power-down exit")
PS("tMRRI", "tMRRI", mn=ex("tRCD + 2nCK"), src="§7.6.2 Table 252 (p.339)", desc="after tXP until an MRR may be issued")
PS("tMRR", "tMRR", mn=nck(4), unit="nCK", src="§7.6.2 Table 252 (p.339)", desc="4 @ CK:WCK=1:4; 8 @ CK:WCK=1:2", notes=("8 when CKR=2:1",))
PS("tMRW", "tMRW", mn=mx(10, 5), src="§7.6.2 Table 252 (p.339)")
PS("tMRD", "tMRD", mn=mx(14, 5), src="§7.6.2 Table 252 (p.339)")
PS("tMRW_L", "tMRW_L", mn=ex("250 ns + 0.5 tCK"), src="§7.7.7 Table 328 (p.465)", desc="stretched MRW period")
PS("tMRD_L", "tMRD_L", mn=ex("250 ns + 0.5 tCK"), src="§7.7.7 Table 328 (p.465)", desc="stretched MRW command delay")
PS("tFC_Short", "tFC_Short", mn=ex("200 ns + 0.5 tCK"), src="§7.6.3 Table 256 (p.347)", desc="FSP switching time, single VREF(CA) step")
PS("tFC_Long", "tFC_Long", mn=ex("250 ns + 0.5 tCK"), src="§7.6.3 Table 256 (p.347)", desc="FSP switching time, two or more steps")
PS("tCKFSPE", "tCKFSPE", mn=mx(7.5, 4), src="§7.6.3 Table 256 (p.347)", desc="valid clock after entering FSP change")
PS("tCKFSPX", "tCKFSPX", mn=mx(7.5, 4), src="§7.6.3 Table 256 (p.347)", desc="valid clock before the first valid command after FSP change")
PS("tWCKSTOP", "tWCKSTOP", mn=mx(6, 2), src="§7.2.1.6 Table 210 (p.211)", group="wck", desc="valid WCK after CAS(WS_OFF)")
PS("tWCKSUS", "tWCKSUS", mn=nck(4), unit="nCK", src="§7.7.10 Table 337 (p.480)", group="wck", desc="CAS(WCKSUS) to the next RD / WR / MWR (3 nCK to a CAS operand command, Table 369)")
PS("tPGM", "tPGM", mn=ns(2e9), src="§7.7.4 Table 316 (p.451)", group="ppr", desc="PPR programming time (2000 ms)")
PS("tPGM_Exit", "tPGM_Exit", mn=ns(15), src="§7.7.4 Table 316 (p.451)", group="ppr")
PS("tPGMPST", "tPGMPST", mn=ns(500e3), src="§7.7.4 Table 316 (p.451)", group="ppr", desc="new address setting time (500 us)")
PS("tCKPGM", "tCKPGM", mn=ns(1.25), mxv=ns(200), src="§7.7.4 Table 316 (p.451)", group="ppr")
# CBT (Table 28 and 31: mode 1 / mode 2), leveling (Table 32)
for t, nm, mn_, mx_, ds in [
    ("tCBTWCKPRE_static", "tCBTWCKPRE_static", mx(20, 2), None, "CBT entry to WCK toggling start"),
    ("tWCK2DQ7H", "tWCK2DQ7H", mx(5, 12), None, "set-up margin DQ7 to WCK (12 nWCK)"),
    ("tDQ7HWCK", "tDQ7HWCK", mx(5, 12), None, "hold margin DQ7 to WCK (12 nWCK)"),
    ("tDQ7HCK", "tDQ7HCK", mx(5, 3), None, "clock and command valid after DQ7 high"),
    ("tDQ7FSP", "tDQ7FSP", None, ns(20), "ODT CA change latency after DQ7 high"),
    ("tCKPRECS", "tCKPRECS", ex("2 tCK + tXP"), None, "valid clock before CS high"),
    ("tCKPSTCS", "tCKPSTCS", mx(7.5, 3), None, "valid clock after CS high"),
    ("tCAENT", "tCAENT", ns(250), None, "DQ7 high to CA training"),
    ("tADR", "tADR", None, ns(20), "asynchronous data read"),
    ("tCACD", "tCACD", ex("RU(tADR/tCK)"), None, "CA training command to command"),
    ("tDQ7LCK", "tDQ7LCK", mx(5, 3), None, "valid clock before DQ7 low"),
    ("tMRZ", "tMRZ", ns(1.5), None, "DQ7 low to DQ driver off"),
    ("tDQ7LWCK", "tDQ7LWCK", mx(5, 12), None, "DQ7 low to static WCK (12 nWCK)"),
    ("tXCBT", "tXCBT", mx(250, 5), None, "exit CBT to next valid command"),
    ("tCBTWCKODTFIX", "tCBTWCKODTFIX", None, ns(20), "stable time for WCK ODT"),
    ("tCBTODTOFF", "tCBTODTOFF", None, ns(20), "DQ ODT turn off time")]:
    P(f"{t}", t, "*", mn=mn_, mxv=mx_, unit="ns", src=S("§4.2.2 Table 28 (p.55) CBT mode 1; Table 31 (p.70) CBT mode 2 (same values)"), group="cbt", desc=ds)
for t, mn_, mx_, ds in [
    ("tWLWCKON", nck(2), None, "WCK drive start to WCK2CK leveling mode entry (tCK)"),
    ("tWLMRD", mx(14, 5), None, "first WCK edge after leveling mode programmed (5 tCK)"),
    ("tWLO", ns(0), mx(20, 2), "write leveling output delay (2 tCK)"),
    ("tWCK_INT", mx(25, 2.5), None, "WCK toggle interval (2.5 tWCK)"),
    ("tWLWCKOFF", mx(14, 5), None, "WCK off delay after leveling mode exit (5 tCK)"),
    ("tWLDQOFF", None, mx(14, 5), "DQ off delay after leveling mode exit (5 tCK)"),
    ("tWCKTGGL", nck(7.5), nck(7.5), "WCK cycles per WCK2CK phase detection (tWCK)")]:
    P(t, t, "*", mn=mn_, mxv=mx_, unit="ns", src=S("§4.2.5.2 Table 32 (p.79)"), group="wl", desc=ds)
U("Table 32: tWCK2CK (WCK to CK phase offset) and tWCK2CK_Leveling print 'TBD' for the absolute picosecond bound; only the +-0.5 tWCK / +-0.25 tWCK relative bounds are specified. The model checks only the relative bounds.")
# CBT mode 2 (Table 31, p.70): the DMI[0] strobe and VREF(CA) update items that mode 1 does not have (max(5 ns, 12 nWCK) terms are resolved in the checker from the WCK period)
for t, mn_, mx_, ds in [
    ("tDQ72DQ", ns(250), None, "DQ7 high to the first valid DQ[6:0] input for a VREF(CA) setting"),
    ("tDStrain", ns(5), None, "DQ[6:0] set-up before the DMI[0] strobe (max(5 ns, 12 nWCK))"),
    ("tDHtrain", ns(5), None, "DQ[6:0] and DMI[0] hold after the DMI[0] strobe (max(5 ns, 12 nWCK))"),
    ("tCA2DMIL", ns(30), None, "CBT command input to DMI[0] low"),
    ("tCBTRTW", ns(20), None, "DMI[0] low to the next valid DQ[6:0] input for a VREF(CA) setting (max(20 ns, 12 nWCK))"),
    ("tVREFCA_long", None, ex("250 ns + 0.5 tCK"), "VREF(CA) step time, two or more steps"),
    ("tVREFCA_short", None, ex("200 ns + 0.5 tCK"), "VREF(CA) step time, a single step"),
    ("tCBTNTODTOFF", None, ns(20), "NT-ODT turn off time at CBT entry")]:
    P(t, t, "*", mn=mn_, mxv=mx_, unit="ns", src=S("§4.2.2.4 Table 31 (p.70) CBT mode 2"), group="cbt", desc=ds)
U("Table 28/31 CBT mode 1 and 2 print identical values; Tables 28/31 cell layouts are rotated digit headers, the data-rate columns carry no rate-specific values.")
# WCK / CK clocks (Tables 453-461), per frequency
CK = [(5, 200, 200, 11200, 22400), (10, 100, 200, 5600, 11200), (67, 14.93, 200, 840, 1680), (133, 7.5, 200, 430, 860),
      (200, 5, 200, 280, 560), (267, 3.75, 200, 210, 420), (344, 2.9, 200, 170, 340), (400, 2.5, 200, 140, 280),
      (467, 2.15, 200, 120, 240), (533, 1.875, 200, 110, 220), (600, 1.667, 200, 95, 190), (688, 1.453, 200, 85, 170),
      (750, 1.333, 200, 75, 150), (800, 1.25, 200, 70, 140), (937.5, 1.0667, 200, 60, 120), (1066.5, 0.9376, 200, 55, 110)]
PGCK = {5: 576, 10: 576, 67: 576, 133: 576, 200: 577, 267: 577, 344: 577, 400: 577, 467: 577, 533: 577, 600: 577, 688: 577,
        750: 578, 800: 578, 937.5: 578, 1066.5: 578}
for f, tmin, tmax, jper, jcc in CK:
    c = f"ck{f:g}"
    P(f"tCK_avg@{f:g}", "tCK(avg)", c, mn=ns(tmin), mxv=ns(tmax), unit="ns", src=S(f"§15.1.7 Tables 453-457 (p.{PGCK[f]}) CK {f:g} MHz"), group="clock")
    P(f"tCH_avg@{f:g}", "tCH(avg)", c, mn={"value": 0.46}, mxv={"value": 0.54}, unit="tCK(avg)", src=S(f"§15.1.7 Tables 453-457 (p.{PGCK[f]})"), group="clock")
    P(f"tCL_avg@{f:g}", "tCL(avg)", c, mn={"value": 0.46}, mxv={"value": 0.54}, unit="tCK(avg)", src=S(f"§15.1.7 Tables 453-457 (p.{PGCK[f]})"), group="clock")
    P(f"tCH_abs@{f:g}", "tCH(abs)", c, mn={"value": 0.43}, mxv={"value": 0.57}, unit="tCK(avg)", src=S(f"§15.1.7 Tables 453-457 (p.{PGCK[f]})"), group="clock")
    P(f"tCL_abs@{f:g}", "tCL(abs)", c, mn={"value": 0.43}, mxv={"value": 0.57}, unit="tCK(avg)", src=S(f"§15.1.7 Tables 453-457 (p.{PGCK[f]})"), group="clock")
    P(f"tCK_abs@{f:g}", "tCK(abs)", c, mn=ex("tCK(avg)MIN + tJIT(per)MIN"), unit="ns", src=S(f"§15.1.7 Tables 453-457 (p.{PGCK[f]})"), group="clock")
    P(f"tJIT_per@{f:g}", "tJIT(per)", c, mn={"value": -jper}, mxv={"value": jper}, unit="ps", src=S(f"§15.1.7 Tables 453-457 (p.{PGCK[f]})"), group="clock")
    P(f"tJIT_cc@{f:g}", "tJIT(cc)", c, mxv={"value": jcc}, unit="ps", src=S(f"§15.1.7 Tables 453-457 (p.{PGCK[f]})"), group="clock")
U("Table 457 (CK 937.5/1066.5 MHz) prints tCK(avg) min as 1066.7 ps / 937.6 ps; recorded as ns (1.0667 / 0.9376). 1066.5 MHz = 8533 Mbps is the LPDDR5X-8533 clock (tCK = 937.7 ps); the printed 937.6 ps is the limit.")
WCKT = [(266, 3.76, 50, 190, 380), (533, 1.877, 50, 95, 190), (800, 1.25, 50, 70, 140), (1067, 0.938, 50, 56, 112),
        (1375, 0.728, 50, 46, 92), (1600, 0.625, 50, 40, 80), (1867, 0.536, 50, 34, 68), (2134, 0.469, 50, 30, 60),
        (2400, 0.417, 50, 28, 56), (2750, 0.364, 50, 26, 52), (3000, 0.334, 50, 24, 48), (3200, 0.313, 50, 22, 44)]
PGW = {266: 580, 533: 580, 800: 580, 1067: 580, 1375: 581, 1600: 581, 1867: 581, 2134: 581, 2400: 582, 2750: 582, 3000: 582, 3200: 582}
for f, tmin, tmax, jper, jcc in WCKT:
    c = f"wck{f}"
    P(f"tWCK_avg@{f}", "tWCK(avg)", c, mn=ns(tmin), mxv=ns(tmax), unit="ns", src=S(f"§15.2.10 Tables 458-460 (p.{PGW[f]}) WCK {f} MHz"), group="wck_clock")
    P(f"tWCKH_avg@{f}", "tWCKH(avg)", c, mn={"value": 0.46}, mxv={"value": 0.54}, unit="tWCK(avg)", src=S(f"§15.2.10 Tables 458-460 (p.{PGW[f]})"), group="wck_clock")
    P(f"tWCKL_avg@{f}", "tWCKL(avg)", c, mn={"value": 0.46}, mxv={"value": 0.54}, unit="tWCK(avg)", src=S(f"§15.2.10 Tables 458-460 (p.{PGW[f]})"), group="wck_clock")
    P(f"tWCKH_abs@{f}", "tWCKH(abs)", c, mn={"value": 0.43}, mxv={"value": 0.57}, unit="tWCK(avg)", src=S(f"§15.2.10 Tables 458-460 (p.{PGW[f]})"), group="wck_clock")
    P(f"tWCKL_abs@{f}", "tWCKL(abs)", c, mn={"value": 0.43}, mxv={"value": 0.57}, unit="tWCK(avg)", src=S(f"§15.2.10 Tables 458-460 (p.{PGW[f]})"), group="wck_clock")
    P(f"tWCK_jit_per@{f}", "tJIT(per)_WCK", c, mn={"value": -jper}, mxv={"value": jper}, unit="ps", src=S(f"§15.2.10 Tables 458-460 (p.{PGW[f]})"), group="wck_clock")
    P(f"tWCK_jit_cc@{f}", "tJIT(cc)_WCK", c, mxv={"value": jcc}, unit="ps", src=S(f"§15.2.10 Tables 458-460 (p.{PGW[f]})"), group="wck_clock")
for f, tmin, jper, jcc in ((3750, 0.2667, 19, 38), (4266.5, 0.2344, 17, 34)):
    c = f"wck{f:g}"
    P(f"tWCK_avg@{f:g}", "tWCK(avg)", c, mn=ns(tmin), mxv=ns(50), unit="ns", src=S("§15.2.10 Table 461 (p.583)"), group="wck_clock")
    P(f"tWCKH_avg@{f:g}", "tWCKH(avg)", c, mn={"value": 0.46}, mxv={"value": 0.54}, unit="tWCK(avg)", src=S("§15.2.10 Table 461 (p.583)"), group="wck_clock")
    P(f"tWCKL_avg@{f:g}", "tWCKL(avg)", c, mn={"value": 0.46}, mxv={"value": 0.54}, unit="tWCK(avg)", src=S("§15.2.10 Table 461 (p.583)"), group="wck_clock")
    P(f"tWCK_jit_per@{f:g}", "tJIT(per)_WCK", c, mn={"value": -jper}, mxv={"value": jper}, unit="ps", src=S("§15.2.10 Table 461 (p.583)"), group="wck_clock")
    P(f"tWCK_jit_cc@{f:g}", "tJIT(cc)_WCK", c, mxv={"value": jcc}, unit="ps", src=S("§15.2.10 Table 461 (p.583)"), group="wck_clock")
U("Table 461 prints tWCK(avg) min in ps (266.7 / 234.4 ps); recorded as 0.2667 / 0.2344 ns. Tables 458-461 print the WCK absolute-high/low pulse limits only for Tables 458-460; Table 461 prints tWCKH/L(avg) 0.46..0.54 only.")
# tWCK2DQ (Table 462) and read AC (Tables 435, 464)
for nm, mn_, mx_, c in [("tWCK2DQI_HF", 300, 700, "<=6400"), ("tWCK2DQI_HF", 250, 600, ">6400"), ("tWCK2DQI_LF", 300, 900, "*"),
                        ("tWCK2DQO_HF", 650, 1600, "*"), ("tWCK2DQO_LF", 650, 1900, "*")]:
    P(f"{nm}@{c}", nm, c, mn={"value": mn_}, mxv={"value": mx_}, unit="ps", src=S("§15.3 Table 462 (p.584)"), group="wck2dq",
      notes=("_LF is used up to 3200 Mbps; HF/LF selected by MR18 OP[3]",))
P("tRPRE", "tRPRE", "*", mn={"tbd": True}, unit="tWCK", src=S("§7.4.5.1 Table 222 (p.248)"), group="read", notes=("TBD in the specification",))
P("tRPST", "tRPST", "*", mn={"tbd": True}, unit="tWCK", src=S("§7.4.5.1 Table 222 (p.248)"), group="read", notes=("TBD in the specification; MR10 OP[7:6] selects 0.5 | 2.5 | 4.5 tWCK",))
P("tDQSQ", "tDQSQ", "*", mxv={"tbd": True}, unit="ps", src=S("§7.4.5.1 Table 222 (p.248)"), group="read", notes=("TBD in the specification",))
U("Tables 222/435: tRPRE, tRPST, tLZ(DQS), tHZ(DQS), tDQSQ, tLZ(DQ), tHZ(DQ) print 'TBD' (also -TBD ps guard bands); the model produces nominal read timing and checks none of them (defined here: tRPST/tRPRE as programmed by MR10, no electrical limit).")
# MR programmed read/write preambles (MR10), WCK postamble
# ODT (Tables 261-263, 285, 298-300): recorded as timing but not electrically modelled
PS("tVREFCA_LONG", "tVREF_CA_long", mn=ns(0), src="§7.6.9 Table 299 (p.417)", group="vref", desc="value in the table is vendor-set (see UNRESOLVED)")
U("Tables 298-300 (VRCG, VREF(CA), VREF(DQ) update timing): the cells are in a rotated table whose numeric limits were not read; the model applies the cited rule names (VREF update to command) with limits 'defined here' as zero and records the written code. ODT (Tables 259-297) and NT-ODT timing are not simulated: the model records the programmed termination only.")

# ---------------------------------------------------------------------------------------------------------------------
# Latency tables (rows keyed by WCK:CK ratio and a data-rate band)
# ---------------------------------------------------------------------------------------------------------------------
lat = []
def L(table, ratio, lo, hi, **kw):
    lat.append(dict(table=table, ratio=ratio, rate_lo=lo, rate_hi=hi, **kw))

# Table 204: WCK2CK sync for WRITE (p.198)  cols: WL setA, WL setB, tWCKENL_WR setA, setB, tWCKPRE_static, toggle_WR, total_WR
T204 = [("2:1", 40, 533, 4, 4, 1, 1, 1, 3, 4), ("2:1", 533, 1067, 4, 6, 0, 2, 2, 3, 5), ("2:1", 1067, 1600, 6, 8, 1, 3, 2, 4, 6),
        ("2:1", 1600, 2133, 8, 10, 2, 4, 3, 4, 7), ("2:1", 2133, 2750, 8, 14, 1, 7, 4, 4, 8), ("2:1", 2750, 3200, 10, 16, 3, 9, 4, 4, 8),
        ("4:1", 40, 533, 2, 2, 0, 0, 1, 2, 3), ("4:1", 533, 1067, 2, 3, 0, 1, 1, 2, 3), ("4:1", 1067, 1600, 3, 4, 1, 2, 1, 2, 3),
        ("4:1", 1600, 2133, 4, 5, 1, 2, 2, 2, 4), ("4:1", 2133, 2750, 4, 7, 1, 4, 2, 2, 4), ("4:1", 2750, 3200, 5, 8, 2, 5, 2, 2, 4),
        ("4:1", 3200, 3733, 6, 9, 2, 5, 3, 2, 5), ("4:1", 3733, 4267, 6, 11, 2, 7, 3, 2, 5), ("4:1", 4267, 4800, 7, 12, 3, 8, 3, 2, 5),
        ("4:1", 4800, 5500, 8, 14, 3, 9, 4, 2, 6), ("4:1", 5500, 6000, 9, 15, 4, 10, 4, 2, 6), ("4:1", 6000, 6400, 9, 16, 4, 11, 4, 2, 6),
        ("4:1", 6400, 7500, 11, 19, 5, 13, 5, 2, 7), ("4:1", 7500, 8533, 12, 22, 5, 15, 6, 2, 8)]
for r in T204:
    L("204", r[0], r[1], r[2], wl_a=r[3], wl_b=r[4], tWCKENL_WR_a=r[5], tWCKENL_WR_b=r[6], tWCKPRE_static=r[7], tWCKPRE_toggle_WR=r[8],
      tWCKPRE_total_WR=r[9], src=S("§7.2.1.3 Table 204 (p.198)"))
# Table 205: read sync, DVFSC off, E-DVFSC off, read link ECC off (p.200). RL set 0/1/2, tWCKENL_RD set 0/1/2, static, toggle, total
T205 = [("2:1", 40, 533, 6, 6, 6, 0, 0, 0, 1, 6, 7), ("2:1", 533, 1067, 8, 8, 8, 0, 0, 0, 2, 7, 9), ("2:1", 1067, 1600, 10, 10, 12, 1, 1, 3, 2, 8, 10),
        ("2:1", 1600, 2133, 12, 14, 14, 2, 4, 4, 3, 8, 11), ("2:1", 2133, 2750, 16, 16, 18, 3, 3, 5, 4, 10, 14), ("2:1", 2750, 3200, 18, 20, 20, 5, 7, 7, 4, 10, 14),
        ("4:1", 40, 533, 3, 3, 3, 0, 0, 0, 1, 3, 4), ("4:1", 533, 1067, 4, 4, 4, 0, 0, 0, 1, 4, 5), ("4:1", 1067, 1600, 5, 5, 6, 1, 1, 2, 1, 4, 5),
        ("4:1", 1600, 2133, 6, 7, 7, 1, 2, 2, 2, 4, 6), ("4:1", 2133, 2750, 8, 8, 9, 2, 2, 3, 2, 5, 7), ("4:1", 2750, 3200, 9, 10, 10, 3, 4, 4, 2, 5, 7),
        ("4:1", 3200, 3733, 10, 11, 12, 3, 4, 5, 3, 5, 8), ("4:1", 3733, 4267, 12, 13, 14, 4, 5, 6, 3, 6, 9), ("4:1", 4267, 4800, 13, 14, 15, 5, 6, 7, 3, 6, 9),
        ("4:1", 4800, 5500, 15, 16, 17, 6, 7, 8, 4, 6, 10), ("4:1", 5500, 6000, 16, 17, 19, 6, 7, 9, 4, 7, 11), ("4:1", 6000, 6400, 17, 18, 20, 7, 8, 10, 4, 7, 11),
        ("4:1", 6400, 7500, 20, 22, 24, 7, 9, 11, 5, 9, 14), ("4:1", 7500, 8533, 23, 25, 26, 8, 10, 11, 6, 10, 16)]
for r in T205:
    L("205", r[0], r[1], r[2], rl0=r[3], rl1=r[4], rl2=r[5], tWCKENL_RD0=r[6], tWCKENL_RD1=r[7], tWCKENL_RD2=r[8], tWCKPRE_static=r[9],
      tWCKPRE_toggle_RD=r[10], tWCKPRE_total_RD=r[11], src=S("§7.2.1.4 Table 205 (p.200): DVFSC off, enhanced DVFSC off, read link ECC off"))
# Table 206: DVFSC enabled (p.201): up to 1600 Mbps
T206 = [("2:1", 40, 533, 6, 6, 6, 0, 0, 0, 1, 6, 7), ("2:1", 533, 1067, 8, 10, 10, 0, 2, 2, 2, 7, 9), ("2:1", 1067, 1600, 12, 12, 14, 3, 3, 5, 2, 8, 10),
        ("4:1", 40, 533, 3, 3, 3, 0, 0, 0, 1, 3, 4), ("4:1", 533, 1067, 4, 5, 5, 0, 1, 1, 1, 4, 5), ("4:1", 1067, 1600, 6, 6, 7, 2, 2, 3, 1, 4, 5)]
for r in T206:
    L("206", r[0], r[1], r[2], rl0=r[3], rl1=r[4], rl2=r[5], tWCKENL_RD0=r[6], tWCKENL_RD1=r[7], tWCKENL_RD2=r[8], tWCKPRE_static=r[9],
      tWCKPRE_toggle_RD=r[10], tWCKPRE_total_RD=r[11], src=S("§7.2.1.4 Table 206 (p.201): DVFSC enabled"))
# Table 207: enhanced DVFSC enabled (p.202)
T207 = [("2:1", 40, 533, 6, 6, 6, 0, 0, 0, 1, 6, 7), ("2:1", 533, 1067, 9, 10, 10, 1, 2, 2, 2, 7, 9), ("2:1", 1067, 1600, 13, 13, 14, 4, 4, 5, 2, 8, 10),
        ("2:1", 1600, 2133, 16, 16, 20, 6, 6, 10, 3, 8, 11), ("2:1", 2133, 2750, 20, 20, 24, 7, 7, 11, 4, 10, 14), ("2:1", 2750, 3200, 24, 24, 28, 11, 11, 15, 4, 10, 14),
        ("4:1", 40, 533, 3, 3, 3, 0, 0, 0, 1, 3, 4), ("4:1", 533, 1067, 5, 5, 5, 1, 1, 1, 1, 4, 5), ("4:1", 1067, 1600, 7, 7, 7, 3, 3, 3, 1, 4, 5),
        ("4:1", 1600, 2133, 8, 8, 10, 3, 3, 5, 2, 4, 6), ("4:1", 2133, 2750, 10, 10, 12, 4, 4, 6, 2, 5, 7), ("4:1", 2750, 3200, 12, 12, 14, 6, 6, 8, 2, 5, 7)]
for r in T207:
    L("207", r[0], r[1], r[2], rl0=r[3], rl1=r[4], rl2=r[5], tWCKENL_RD0=r[6], tWCKENL_RD1=r[7], tWCKENL_RD2=r[8], tWCKPRE_static=r[9],
      tWCKPRE_toggle_RD=r[10], tWCKPRE_total_RD=r[11], src=S("§7.2.1.4 Table 207 (p.202): enhanced DVFSC enabled"))
# Table 208: read link ECC enabled (p.203): RL set 0/1 only
T208 = [(3200, 3733, 12, 13, 5, 6, 3, 5, 8), (3733, 4267, 13, 14, 5, 6, 3, 6, 9), (4267, 4800, 15, 16, 7, 8, 3, 6, 9), (4800, 5500, 17, 18, 8, 9, 4, 6, 10),
        (5500, 6000, 18, 20, 8, 10, 4, 7, 11), (6000, 6400, 19, 21, 9, 11, 4, 7, 11), (6400, 7500, 23, 24, 10, 11, 5, 9, 14), (7500, 8533, 26, 28, 11, 13, 6, 10, 16)]
for r in T208:
    L("208", "4:1", r[0], r[1], rl0=r[2], rl1=r[3], tWCKENL_RD0=r[4], tWCKENL_RD1=r[5], tWCKPRE_static=r[6], tWCKPRE_toggle_RD=r[7], tWCKPRE_total_RD=r[8],
      src=S("§7.2.1.4 Table 208 (p.203): read link ECC enabled"))
# Table 209: CAS(WS_FS) (p.205)
T209 = [("2:1", 40, 533, "0000", 0, 1), ("2:1", 533, 1067, "0001", 0, 2), ("2:1", 1067, 1600, "0010", 1, 2), ("2:1", 1600, 2133, "0011", 1, 3),
        ("2:1", 2133, 2750, "0100", 1, 4), ("2:1", 2750, 3200, "0101", 2, 4), ("4:1", 40, 533, "0000", 0, 1), ("4:1", 533, 1067, "0001", 0, 1),
        ("4:1", 1067, 1600, "0010", 1, 1), ("4:1", 1600, 2133, "0011", 1, 2), ("4:1", 2133, 2750, "0100", 1, 2), ("4:1", 2750, 3200, "0101", 1, 2),
        ("4:1", 3200, 3733, "0110", 1, 3), ("4:1", 3733, 4267, "0111", 1, 3), ("4:1", 4267, 4800, "1000", 2, 3), ("4:1", 4800, 5500, "1001", 2, 4),
        ("4:1", 5500, 6000, "1010", 2, 4), ("4:1", 6000, 6400, "1011", 2, 4), ("4:1", 6400, 7500, "1100", 3, 5), ("4:1", 7500, 8533, "1101", 3, 6)]
for r in T209:
    L("209", r[0], r[1], r[2], mr2_op30=r[3], tWCKENL_FS=r[4], tWCKPRE_static=r[5], src=S("§7.2.1.5 Table 209 (p.205)"))
# MR2 RL tables (Table 65, p.136-137) and MR1 WL table (Table 63, p.134): code -> latency
for code, wa, wb in [("0000", 4, 4), ("0001", 4, 6), ("0010", 6, 8), ("0011", 8, 10), ("0100", 8, 14), ("0101", 10, 16)]:
    L("63", "2:1", 0, 0, mr1_op74=code, wl_a=wa, wl_b=wb, src=S("§6.3.1 Table 63 (p.133)"))
for code, wa, wb in [("0000", 2, 2), ("0001", 2, 3), ("0010", 3, 4), ("0011", 4, 5), ("0100", 4, 7), ("0101", 5, 8), ("0110", 6, 9), ("0111", 6, 11),
                     ("1000", 7, 12), ("1001", 8, 14), ("1010", 9, 15), ("1011", 9, 16), ("1100", 11, 19), ("1101", 12, 22)]:
    L("63", "4:1", 0, 0, mr1_op74=code, wl_a=wa, wl_b=wb, src=S("§6.3.1 Table 63 (p.133)"))
T65 = [("2:1", "0000", 6, 6, 6, 0), ("2:1", "0001", 8, 8, 8, 0), ("2:1", "0010", 10, 10, 12, 0), ("2:1", "0011", 12, 14, 14, 0), ("2:1", "0100", 16, 16, 18, 2),
       ("2:1", "0101", 18, 20, 20, 2), ("4:1", "0000", 3, 3, 3, 0), ("4:1", "0001", 4, 4, 4, 0), ("4:1", "0010", 5, 5, 6, 0), ("4:1", "0011", 6, 7, 7, 0),
       ("4:1", "0100", 8, 8, 9, 1), ("4:1", "0101", 9, 10, 10, 1), ("4:1", "0110", 10, 11, 12, 2), ("4:1", "0111", 12, 13, 14, 2), ("4:1", "1000", 13, 14, 15, 3),
       ("4:1", "1001", 15, 16, 17, 4), ("4:1", "1010", 16, 17, 19, 4), ("4:1", "1011", 17, 18, 20, 4), ("4:1", "1100", 20, 22, 24, 6), ("4:1", "1101", 23, 25, 26, 6)]
for r in T65:
    L("65", r[0], 0, 0, mr2_op30=r[1], rl0=r[2], rl1=r[3], rl2=r[4], nRBTP=r[5], src=S("§6.3.1 Table 65 (p.136): link ECC off, DVFSC off, enhanced DVFSC off"))
T65_DV = [("2:1", "0000", 6, 6, 6, 0), ("2:1", "0001", 8, 10, 10, 0), ("2:1", "0010", 12, 12, 14, 0), ("4:1", "0000", 3, 3, 3, 0), ("4:1", "0001", 4, 5, 5, 0), ("4:1", "0010", 6, 6, 7, 0)]
for r in T65_DV:
    L("65dv", r[0], 0, 0, mr2_op30=r[1], rl0=r[2], rl1=r[3], rl2=r[4], nRBTP=r[5], src=S("§6.3.1 Table 65 (p.137): DVFSC enabled"))
T65_EDV = [("2:1", "0000", 6, 6, 6, 0), ("2:1", "0001", 9, 10, 10, 0), ("2:1", "0010", 13, 13, 14, 0), ("2:1", "0011", 16, 16, 20, 2), ("2:1", "0100", 20, 20, 24, 3),
           ("2:1", "0101", 24, 24, 28, 4), ("4:1", "0000", 3, 3, 3, 0), ("4:1", "0001", 5, 5, 5, 0), ("4:1", "0010", 7, 7, 7, 0), ("4:1", "0011", 8, 8, 10, 1),
           ("4:1", "0100", 10, 10, 12, 2), ("4:1", "0101", 12, 12, 14, 2)]
for r in T65_EDV:
    L("65edv", r[0], 0, 0, mr2_op30=r[1], rl0=r[2], rl1=r[3], rl2=r[4], nRBTP=r[5], src=S("§6.3.1 Table 65 (p.137): enhanced DVFSC enabled"))
T65_ECC = [("0110", 12, 13, 2), ("0111", 13, 14, 2), ("1000", 15, 16, 3), ("1001", 17, 18, 4), ("1010", 18, 20, 4), ("1011", 19, 21, 4), ("1100", 23, 24, 6), ("1101", 26, 28, 6)]
for r in T65_ECC:
    L("65ecc", "4:1", 0, 0, mr2_op30=r[0], rl0=r[1], rl1=r[2], nRBTP=r[3], src=S("§6.3.1 Table 65 (p.137): read link ECC on"))
# Table 66 nWR (p.138): code, ratio, rate lo/hi, nwr columns: x16 / x8 / x16 wecc / x8 wecc / x16 dvfsc / x8 dvfsc / x16 edvfsc / x8 edvfsc  (None = N/A)
T66 = [("0000", "2:1", 40, 533, 5, 5, None, None, 6, 6, 6, 6), ("0001", "2:1", 533, 1067, 10, 10, None, None, 11, 12, 11, 12),
       ("0010", "2:1", 1067, 1600, 14, 15, None, None, 17, 18, 17, 18), ("0011", "2:1", 1600, 2133, 19, 20, None, None, None, None, 22, 23),
       ("0100", "2:1", 2133, 2750, 24, 25, None, None, None, None, 29, 30), ("0101", "2:1", 2750, 3200, 28, 29, None, None, None, None, 33, 35),
       ("0000", "4:1", 40, 533, 3, 3, None, None, 3, 3, 3, 3), ("0001", "4:1", 533, 1067, 5, 5, None, None, 6, 6, 6, 6),
       ("0010", "4:1", 1067, 1600, 7, 8, None, None, 9, 9, 9, 9), ("0011", "4:1", 1600, 2133, 10, 10, None, None, None, None, 11, 12),
       ("0100", "4:1", 2133, 2750, 12, 13, None, None, None, None, 15, 15), ("0101", "4:1", 2750, 3200, 14, 15, None, None, None, None, 17, 18),
       ("0110", "4:1", 3200, 3733, 16, 17, 18, 19, None, None, None, None), ("0111", "4:1", 3733, 4267, 19, 20, 21, 22, None, None, None, None),
       ("1000", "4:1", 4267, 4800, 21, 22, 23, 24, None, None, None, None), ("1001", "4:1", 4800, 5500, 24, 25, 27, 28, None, None, None, None),
       ("1010", "4:1", 5500, 6000, 26, 28, 29, 31, None, None, None, None), ("1011", "4:1", 6000, 6400, 28, 29, 31, 32, None, None, None, None),
       ("1100", "4:1", 6400, 7500, 32, 34, 36, 38, None, None, None, None), ("1101", "4:1", 7500, 8533, 37, 39, 41, 43, None, None, None, None)]
for r in T66:
    L("66", r[1], r[2], r[3], mr2_op74=r[0], nwr_x16=r[4], nwr_x8=r[5], nwr_x16_wecc=r[6], nwr_x8_wecc=r[7], nwr_x16_dvfsc=r[8], nwr_x8_dvfsc=r[9],
      nwr_x16_edvfsc=r[10], nwr_x8_edvfsc=r[11], src=S("§6.3.1 Table 66 (p.138)"))
U("Table 66 (nWR) is a rotated 12-column table; the x16 / x8 'with link ECC' columns appear only for rates above 3200 Mbps (BG mode), the DVFSC columns only up to 1600 Mbps and the enhanced-DVFSC columns up to 3200 Mbps; column attribution was verified against a rendered page.")
U("Table 209 (CAS(WS_FS)) 4:1 rows 4267 and above were read from the extraction; tWCKENL_FS at 7500-8533 is 3 with tWCKPRE_static 6.")

# Tables 12/13: legal combinations (p.20-21)
combos = []
def C(kind, dvfsc, ckr, org, maxrate, rates=None):
    combos.append(dict(kind=kind, dvfsc=dvfsc, ckr=ckr, org=org, max_rate=maxrate))
for kind, rate_bg, rate_dt in (("L5", (5500, 6400), "8B"), ("L5X", (7500, 8533), None)):
    pass
# LPDDR5 (Table 12) speed grades 5500 / 6400
for grade in (5500, 6400):
    C(f"L5-{grade}", "off", "4:1", "BG", grade); C(f"L5-{grade}", "off", "4:1", "B8", grade); C(f"L5-{grade}", "off", "4:1", "B16", 3200)
    C(f"L5-{grade}", "off", "2:1", "B8", 3200); C(f"L5-{grade}", "off", "2:1", "B16", 3200)
    for ck in ("4:1", "2:1"):
        C(f"L5-{grade}", "on", ck, "B8", 1600); C(f"L5-{grade}", "on", ck, "B16", 1600)
for grade in (7500, 8533):
    C(f"L5X-{grade}", "off", "4:1", "BG", grade); C(f"L5X-{grade}", "off", "4:1", "B16", 3200)
    C(f"L5X-{grade}", "off", "2:1", "B16", 3200)
    C(f"L5X-{grade}", "on", "4:1", "B16", 1600); C(f"L5X-{grade}", "on", "2:1", "B16", 1600)
    C(f"L5X-{grade}", "edvfsc", "4:1", "B16", 3200); C(f"L5X-{grade}", "edvfsc", "2:1", "B16", 3200)
U("Tables 12/13: 'BG mode, CKR=2:1' and DVFSC+BG are 'Not Supported'; modelled as an MR(combination) error. The speed grade (5500/6400 for LPDDR5, 7500/8533 for LPDDR5X) limits the maximum data rate only.")

# ---------------------------------------------------------------------------------------------------------------------
meta = {
    "source": "JEDEC JESD209-5C (LPDDR5 / LPDDR5X), sections 4, 6, 7, 8, 9, 15 (see each row's src)",
    "kinds": ["L5 (MR8 OP[1:0]=00B LPDDR5)", "L5X (MR8 OP[1:0]=01B LPDDR5X)"],
    "cfg_syntax": "<kind>.<org>.<width>.<mode>: org BG|B16|B8, width x16|x8 (byte mode), mode base|wecc|dvfsc|edvfsc",
    "value_forms": ["{ ns = X }", "{ nck = N }", "{ rule = 'max', ns = X, nck = N }  printed max(X ns, N nCK)", "{ expr = '...' }  symbolic as printed",
                    "{ value = X }  dimensionless / unit column", "{ tbd = true }  cell printed TBD"],
    "rounding": "nCK = RU(ns / tCK(avg)); the specification prints RU() (round up) but states no tolerance (defined here: exact ceil in integer ps, see crates/lpddr5 timing.rs)",
    "page_note": "p.N = printed page number; PDF page index = printed page + 38",
}

with open(OUT, "w") as f:
    f.write("# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD209-5C for internal use; the specification itself is not reproduced.\n")
    f.write("# GENERATED by tools/lpddr5/gen_timing.py; do not edit.\n")
    f.write("unresolved = [\n")
    for u in unresolved: f.write("  " + fmt(u) + ",\n")
    f.write("]\n\n[meta]\n")
    for k, v in meta.items(): f.write(f"{k} = {fmt(v)}\n")
    f.write(f"cfgs = {fmt(CFGS)}\n\n")
    for r in rows:
        f.write("[[param]]\n")
        for k, v in r.items(): f.write(f"{k} = {fmt(v)}\n")
        f.write("\n")
    for l in lat:
        f.write("[[latency]]\n")
        for k, v in l.items():
            if v is None: continue
            f.write(f"{k} = {fmt(v)}\n")
        f.write("\n")
    for c in combos:
        f.write("[[combo]]\n")
        for k, v in c.items(): f.write(f"{k} = {fmt(v)}\n")
        f.write("src = " + fmt(S("§2.3 Tables 12/13 (p.20-21)")) + "\n\n")
print(f"{len(rows)} params, {len(lat)} latency rows, {len(combos)} combos, {len(unresolved)} unresolved -> {OUT}")
