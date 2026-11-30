#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Generates docs/ref/ddr5/timing.toml, docs/ref/ddr5/speed_bins.toml and crates/ddr5/src/generated.rs from the values transcribed
# below out of JEDEC JESD79-5 (2020 Jul) Section 13.3 Tables 520-524, Section 10 Tables 467-475, and the in-text AC tables of
# Sections 3-4 (cited per row). Usage: python3 -I tools/ddr5/gen_timing.py <repo root>
# Rev-C preview (JESD79-5C.01 v1.31) only contains the table of contents and Sections 1-2 in the file we have, so no rev-C value
# can be extracted; where the preview's contents list shows structural differences they are recorded in docs/ref/ddr5/README.md.
import sys, os, json

ROOT = sys.argv[1]
GR = [3200, 3600, 4000, 4400, 4800, 5200, 5600, 6000, 6400, 6800, 7200, 7600, 8000, 8400]
NG = 9  # fully specified grades: 3200..6400 (6800..8400 are placeholders in the 2020 text)
TCK = {3200: 625, 3600: 555, 4000: 500, 4400: 454, 4800: 416, 5200: 384, 5600: 357, 6000: 333, 6400: 312,
       6800: 294, 7200: 277, 7600: 263, 8000: 250, 8400: 238}
TCKMAX = {3200: 681, 3600: 625, 4000: 555, 4400: 500, 4800: 454, 5200: 416, 5600: 384, 6000: 357, 6400: 333,
          6800: 312, 7200: 294, 7600: 277, 8000: 263, 8400: 250}
T520, T521, T522, T523, T524 = [f"JESD79-5 (2020 Jul) 13.3 Table {n}" for n in (520, 521, 522, 523, 524)]

def tab(g):
    return T520 if g <= 4000 else T521 if g <= 5200 else T522 if g <= 6400 else T523 if g <= 7600 else T524

rows = []

# Lim forms: None | ("nck",n) | ("ps",x) | ("max",nck,ps) | ("tck_m",milli) | ("expr",text) | ("tbd",)
def R(name, group, src, mn=None, mx=None, unit="ns", notes=(), grades=None, **kw):
    for g in (grades if grades is not None else GR[:NG]):
        gi = GR.index(g)
        def pick(x):
            if isinstance(x, list): return x[gi]
            if callable(x): return x(g)
            return x
        r = dict(name=name, group=group, grade=g, min=pick(mn), max=pick(mx), unit=unit, notes=list(notes),
                 src=src(g) if callable(src) else src)
        r.update(kw)
        rows.append(r)

NS = lambda x: ("ps", int(round(x * 1000)))
MX = lambda n, ns: ("max", n, int(round(ns * 1000)))
NCK = lambda n: ("nck", n)
EX = lambda t: ("expr", t)

# ---------------------------------------------------------------- Section 13.3 (Tables 520-524)
R("tCK(avg)", "clock", tab, mn=lambda g: ("ps", TCK[g]), mx=lambda g: ("ps_excl", TCKMAX[g]), unit="ns",
  notes=["13.3 note 1: parameters that scale are rounded down to 1 ps"], grades=GR)
R("tCCD_L", "ca", tab, mn=MX(8, 5), unit="nCK", grades=GR)
R("tCCD_L_WR", "ca", tab, mn=MX(32, 20), unit="nCK", grades=GR)
R("tCCD_L_WR2", "ca", tab, mn=MX(16, 10), unit="nCK", notes=["second write not RMW; Table 523/524 omit the row"])
R("tCCD_S", "ca", tab, mn=NCK(8), unit="nCK", grades=GR)
R("tRRD_S(2K)", "ca", tab, mn=NCK(8), unit="nCK", grades=GR)
R("tRRD_S(1K)", "ca", tab, mn=NCK(8), unit="nCK", grades=GR)
R("tRRD_L(2K)", "ca", tab, mn=MX(8, 5), unit="nCK", grades=GR)
R("tRRD_L(1K)", "ca", tab, mn=MX(8, 5), unit="nCK", grades=GR)
FAW2 = [25, 22.2, 20, 18.16, 16.64, 15.36, 14.28, 13.32, 12.48]
FAW1 = [20, 17.76, 16, 14.528, 13.312, 12.288, 11.424, 10.656, 10.24]
R("tFAW_2K", "ca", tab, mn=[MX(40, x) for x in FAW2], unit="ns", notes=["13.3 note 1"])
R("tFAW_1K", "ca", tab, mn=[MX(32, x) for x in FAW1], unit="ns", notes=["13.3 note 1"])
R("tFAW_2K", "ca", tab, mn=("tbd",), unit="ns", grades=GR[NG:], notes=["printed Max(40nCK, xxns): placeholder grade"])
R("tFAW_1K", "ca", tab, mn=("tbd",), unit="ns", grades=GR[NG:], notes=["printed Max(32nCK, xxns): placeholder grade"])
R("tWTR_S", "ca", tab, mn=MX(4, 2.5), unit="ns", grades=GR)
R("tWTR_L", "ca", tab, mn=MX(16, 10), unit="ns", grades=GR)
R("tWTRA", "ca", tab, mn=EX("tWR - tRTP"), unit="ns")
R("tRTP", "ca", tab, mn=MX(12, 7.5), unit="ns", grades=GR)
R("tPPD", "ca", tab, mn=NCK(2), unit="nCK(avg)", grades=GR)
R("tWR", "ca", tab, mn=NS(30), unit="ns", grades=GR,
  notes=["value 30 ns from 3.5.8 Table 38 note 1 ('tWR is currently defined as 30ns across all bins'); Table 520-522 print 30.000/29.970/30.000/29.964/29.952 and TBD from 5200 up (UNRESOLVED)"])

# ---------------------------------------------------------------- Section 10 speed bins, derived core timings
BINS = {  # grade: {bin: (CL, tAA ps)}
    3200: {"A": (22, 13750), "B": (26, 16250), "C": (28, 17500)},
    3600: {"A": (26, 14430), "B": (30, 16650), "C": (32, 17760)},
    4000: {"A": (28, 14000), "B": (32, 16000), "C": (36, 18000)},
    4400: {"A": (32, 14528), "B": (36, 16344), "C": (40, 18160)},
    4800: {"A": (34, 14144), "B": (40, 16640), "C": (42, 17472)},
    5200: {"A": (38, 14592), "B": (42, 16128), "C": (46, 17664)},
    5600: {"A": (40, 14280), "B": (46, 16422), "C": (50, 17850)},
    6000: {"A": (42, 13986), "B": (50, 16650), "C": (54, 17982)},
    6400: {"A": (46, 14352), "B": (52, 16224), "C": (56, 17472)},
}
BT = {g: f"JESD79-5 (2020 Jul) 10 Table {467 + i}" for i, g in enumerate(GR[:NG])}
RAS_PS = 32000
for b in "ABC":
    for g in GR[:NG]:
        cl, aa = BINS[g][b]
        for nm, v in (("tAA", aa), ("tRCD", aa), ("tRP", aa), ("tRC", RAS_PS + aa), ("tRAS", RAS_PS)):
            rows.append(dict(name=nm, group="core", grade=g, bin=b, min=("ps", v),
                             max=(("expr", "5 x tREFI1") if nm == "tRAS" else None), unit="ns",
                             notes=["tRC = tRAS + tRP (printed values satisfy this)"] if nm == "tRC" else [], src=BT[g]))

# ---------------------------------------------------------------- in-text AC tables (Sections 3-4)
INTEXT = lambda t, s: f"JESD79-5 (2020 Jul) {s} Table {t}"
R("tMRR", "mr", INTEXT(20, "3.4"), mn=MX(16, 14), unit="nCK")
R("tMRR_p", "mr", INTEXT(20, "3.4"), mn=NCK(8), unit="nCK")
R("tMRW", "mr", INTEXT(20, "3.4"), mn=MX(8, 5), unit="nCK")
R("tMRD", "mr", INTEXT(20, "3.4"), mn=MX(16, 14), unit="nCK")
R("tDFE", "mr", INTEXT(20, "3.4"), mn=NS(80), unit="ns", notes=["only for MRWs to DFE registers"])
R("tMPC_Delay", "mpc", INTEXT(293, "4.15.3"), mn=EX("tMRD"), unit="nCK")
R("tMC_MPC_Setup", "mpc", INTEXT(293, "4.15.3"), mn=NCK(3), unit="nCK", notes=["multi-cycle MPC only (MR2 OP[4]=0)"])
R("tMC_MPC_Hold", "mpc", INTEXT(293, "4.15.3"), mn=NCK(3), unit="nCK", notes=["multi-cycle MPC only (MR2 OP[4]=0)"])
R("tMPC_CS", "mpc", INTEXT(293, "4.15.3"), mn=("tck_m", 3500), mx=("tck_m", 8000), unit="nCK", notes=["applies when CS Assertion Duration = 0"])
R("tVrefCA_Delay", "vref", INTEXT(331, "4.24"), mn=EX("tMRD"), unit="nCK")
R("tVrefCA_CS", "vref", INTEXT(331, "4.24"), mn=("tck_m", 3500), mx=("tck_m", 8000), unit="nCK")
R("tVrefCS_Delay", "vref", INTEXT(333, "4.25"), mn=EX("tMRD"), unit="nCK")
R("tVrefCS_CS", "vref", INTEXT(333, "4.25"), mn=("tck_m", 3500), mx=("tck_m", 8000), unit="nCK")
R("tCPDED", "sr_pd", INTEXT(270, "4.9"), mn=MX(8, 5), unit="ns")
R("tCSL", "sr_pd", INTEXT(270, "4.9"), mn=NS(10), unit="ns")
R("tCSH_SRexit", "sr_pd", INTEXT(270, "4.9"), mn=NS(13), mx=NS(30), unit="ns")
R("tCSL_SRexit", "sr_pd", INTEXT(270, "4.9"), mn=NCK(3), mx=NS(30), unit="ns", notes=["note 1: in 2N mode CS_n pulses for min 6 nCK"])
R("tCKSRX", "sr_pd", INTEXT(270, "4.9"), mn=MX(8, 3.5), unit="ns")
R("tCKLCS", "sr_pd", INTEXT(270, "4.9"), mn=EX("tCPDED + 1nCK"), unit="nCK")
R("tCASRX", "sr_pd", INTEXT(270, "4.9"), mn=NS(0), unit="ns")
R("tXS", "sr_pd", INTEXT(270, "4.9"), mn=EX("tRFC1"), unit="ns")
R("tXS_DLL", "sr_pd", INTEXT(270, "4.9"), mn=EX("tDLLK"), unit="ns")
R("tCSL_VrefCA_FreqChg", "sr_pd", INTEXT(275, "4.11"), mn=EX("tVrefCA_time"), unit="ns", notes=["tVrefCA_time not numerically defined in Table 275 (UNRESOLVED)"])
R("tPD", "sr_pd", INTEXT(272, "4.10"), mn=MX(8, 7.5), unit="ns")
R("tXP", "sr_pd", INTEXT(272, "4.10"), mn=MX(8, 7.5), unit="ns")
R("tACTPDEN", "sr_pd", INTEXT(272, "4.10"), mn=NCK(2), unit="nCK")
R("tPRPDEN", "sr_pd", INTEXT(272, "4.10"), mn=NCK(2), unit="nCK")
R("tREFPDEN", "sr_pd", INTEXT(272, "4.10"), mn=NCK(2), unit="nCK")
R("tRDPDEN", "sr_pd", INTEXT(272, "4.10"), mn=EX("RL + RBL/2 + 1"), unit="nCK")
R("tWRPDEN", "sr_pd", INTEXT(272, "4.10"), mn=EX("WL + WBL/2 + ceil(tWR/tCK(avg)) + 1"), unit="nCK")
R("tWRAPDEN", "sr_pd", INTEXT(272, "4.10"), mn=EX("WL + WBL/2 + WR + 1"), unit="nCK")
R("tMRRPDEN", "sr_pd", INTEXT(272, "4.10"), mn=EX("RL + 8 + 1"), unit="nCK")
R("tMRWPDEN", "sr_pd", INTEXT(272, "4.10"), mn=EX("tMRD"), unit="nCK")
R("tMPCPDEN", "sr_pd", INTEXT(272, "4.10"), mn=EX("tMPC_delay"), unit="nCK")
R("tMPSMX", "mpsm", INTEXT(277, "4.12"), mn=EX("tMRD"), unit="ns")
RFC = {8: (195, 130, 115), 16: (295, 160, 130)}
for d, (a, b, c) in RFC.items():
    for nm, v in (("tRFC1", a), ("tRFC2", b), ("tRFCsb", c)):
        R(nm, "refresh", INTEXT(282, "4.13.4"), mn=NS(v), unit="ns", density=d)
    R("tREFSBRD", "refresh", INTEXT(284, "4.13.5"), mn=NS(30), unit="ns", density=d)
for d in (24, 32):
    for nm in ("tRFC1", "tRFC2", "tRFCsb", "tREFSBRD"):
        R(nm, "refresh", INTEXT(282, "4.13.4"), mn=("tbd",), unit="ns", density=d, notes=["TBD in the 2020 text"])
R("tREFI1", "refresh", INTEXT(281, "4.13.4"), mx=NS(3900), unit="ns", refresh_mode="normal", temp="<=85C")
R("tREFI1", "refresh", INTEXT(281, "4.13.4"), mx=NS(1950), unit="ns", refresh_mode="normal", temp="85-95C")
R("tREFI2", "refresh", INTEXT(281, "4.13.4"), mx=NS(1950), unit="ns", refresh_mode="fgr", temp="<=85C")
R("tREFI2", "refresh", INTEXT(281, "4.13.4"), mx=NS(975), unit="ns", refresh_mode="fgr", temp="85-95C")
R("tREFIsb", "refresh", INTEXT(281, "4.13.4"), mx=EX("1.95us / n (<=85C), 0.975us / n (85-95C), n = banks per bank group"), unit="ns", refresh_mode="fgr")
R("tECSc", "ecs", INTEXT(357, "4.36.2"), mn=MX(176, 110), unit="ns")
R("tCRC_ALERT", "crc", INTEXT(366, "4.37"), mn=NS(3), mx=NS(13), unit="ns")
R("CRC_ALERT_PW", "crc", INTEXT(366, "4.37"), mn=NCK(12), mx=NCK(20), unit="nCK")
R("tZQCAL", "zq", INTEXT(329, "4.23"), mn=NS(1000), unit="ns")
R("tZQLAT", "zq", INTEXT(329, "4.23"), mn=MX(8, 30), unit="ns")
R("tSDOn", "train", INTEXT(311, "4.18"), mx=MX(12, 20), unit="ns", notes=["max(12nCK, 20ns): MRW to DQS driven"])
R("tSDOff", "train", INTEXT(311, "4.18"), mx=MX(12, 20), unit="ns")
R("tCont_Exit", "train", INTEXT(309, "4.17"), mx=EX("RL + BL/2 + 10nCK"), unit="ns")
R("tCont_Exit_Delay", "train", INTEXT(309, "4.17"), mn=EX("tCont_Exit + tMRW"), unit="ns")
R("tCATM_Entry", "train", INTEXT(312, "4.19"), mn=NS(20), unit="ns")
R("tCATM_Exit", "train", INTEXT(312, "4.19"), mx=NS(14), unit="ns")
R("tCATM_Exit_Delay", "train", INTEXT(312, "4.19"), mn=NS(20), unit="ns")
R("tCATM_Valid", "train", INTEXT(312, "4.19"), mx=NS(20), unit="ns")
R("tCATM_DQ_Window", "train", INTEXT(312, "4.19"), mn=NCK(2), unit="nCK")
R("tCATM_CS_Exit", "train", INTEXT(312, "4.19"), mn=NCK(2), mx=NCK(8), unit="nCK")
R("tCSTM_Entry", "train", INTEXT(318, "4.20"), mn=NS(20), unit="ns")
R("tCSTM_Min_to_MPC_exit", "train", INTEXT(318, "4.20"), mn=NCK(4), unit="nCK")
R("tCSTM_Exit", "train", INTEXT(318, "4.20"), mx=NS(20), unit="ns")
R("tCSTM_Valid", "train", INTEXT(318, "4.20"), mx=NS(20), unit="ns")
R("tCSTM_DQ_Window", "train", INTEXT(318, "4.20"), mn=NCK(2), unit="nCK")
R("tCSTM_Exit_Delay", "train", INTEXT(318, "4.20"), mn=NS(20), unit="ns")
R("tWLPEN", "wl", INTEXT(323, "4.21"), mn=NS(0), mx=NS(15), unit="ns")
R("tWLO", "wl", INTEXT(323, "4.21"), mn=NS(0), mx=NS(9.5), unit="ns")
R("tWLOE", "wl", INTEXT(323, "4.21"), mn=NS(0), mx=NS(2), unit="ns")
R("tDQSoffset", "wl", INTEXT(323, "4.21"), mn=("tck_m", -500), mx=("tck_m", 500), unit="tCK")
R("tWL_Pulse_Width", "wl", INTEXT(323, "4.21"), mn=("tck_m", 2000), unit="tCK")
R("tWLS/H", "wl", INTEXT(267, "4.21"), mn=("ps", -80), mx=("ps", 80), unit="ps")
R("tWPRE_EN_2tCK", "wl", INTEXT(266, "4.21"), mn=("tck_m", 1500), unit="tCK", notes=["Table 266/268; x4/x8 and x16 identical"])
R("tWPRE_EN_3tCK", "wl", INTEXT(266, "4.21"), mn=("tck_m", 2500), unit="tCK")
R("tWPRE_EN_4tCK", "wl", INTEXT(266, "4.21"), mn=("tck_m", 2500), unit="tCK")
R("tDQSH_pre", "dqs", INTEXT(248, "4.4"), mn=("tck_m", 450), mx=("tck_m", 550), unit="nCK", grades=GR[:5], notes=["TBD from DDR5-5200 up"])
R("tDQSL_pre", "dqs", INTEXT(248, "4.4"), mn=("tck_m", 450), mx=("tck_m", 550), unit="nCK", grades=GR[:5], notes=["TBD from DDR5-5200 up"])
DQSCK = {3200: 240, 3600: 252, 4000: 270, 4400: 286, 4800: 300}
DQSCKI = {3200: 410, 3600: 430, 4000: 460, 4400: 475, 4800: 490}
R("tDQSCK", "dqs", INTEXT(250, "4.7"), mn=lambda g: ("tck_m", -DQSCK[g]), mx=lambda g: ("tck_m", DQSCK[g]), unit="tCK", grades=GR[:5], notes=["device output guarantee"])
R("tDQSCKi", "dqs", INTEXT(250, "4.7"), mx=lambda g: ("tck_m", DQSCKI[g]), unit="tCK", grades=GR[:5], notes=["device output guarantee"])
R("tDQSCK", "dqs", INTEXT(251, "4.7"), mn=("tbd",), mx=("tbd",), unit="tCK", grades=GR[5:NG], notes=["TBD in the 2020 text"])
R("tPDA_DQS_DELAY", "pda", INTEXT(298, "4.16"), mn=NS(5), mx=NS(18), unit="ns", grades=GR[:5])
R("tPDA_S", "pda", INTEXT(298, "4.16"), mn=NCK(3), unit="nCK", grades=GR[:5])
R("tPDA_H", "pda", INTEXT(298, "4.16"), mn=NCK(3), unit="nCK", grades=GR[:5])
R("tPDA_DELAY", "pda", INTEXT(298, "4.16"), mn=EX("tPDA_DQS_Delay_max + BL/2 + 19ns"), unit="ns", grades=GR[:5])
R("tPGMa", "ppr", INTEXT(342, "4.29.1"), mn=NS(1000000000), unit="ns", notes=["1,000 ms, x4/x8"])
R("tPGMb", "ppr", INTEXT(342, "4.29.1"), mn=NS(2000000000), unit="ns", notes=["2,000 ms, x16"])
R("tPGM_Exit", "ppr", INTEXT(342, "4.29.1"), mn=EX("tRP"), unit="ns")
R("tPGMPST", "ppr", INTEXT(342, "4.29.1"), mn=NS(50000), unit="ns", notes=["hPPR"])
R("tPGM_sPPR", "ppr", INTEXT(344, "4.29.2"), mn=EX("WL + 8tCK + tWR"), unit="tCK")
R("tPGMPST_sPPR", "ppr", INTEXT(344, "4.29.2"), mn=EX("tMRD"), unit="ns")
# initialization / reset (Tables 11, 12)
R("tINIT0", "init", INTEXT(11, "3.3.1"), mx=NS(20000000), unit="ns")
R("tINIT1", "init", INTEXT(11, "3.3.1"), mn=NS(200000), unit="ns")
R("tINIT2", "init", INTEXT(11, "3.3.1"), mn=NS(10), unit="ns")
R("tINIT3", "init", INTEXT(11, "3.3.1"), mn=NS(4000000), unit="ns")
R("tINIT4", "init", INTEXT(11, "3.3.1"), mn=NS(2000), unit="ns")
R("tINIT5", "init", INTEXT(11, "3.3.1"), mn=NCK(3), unit="nCK")
R("tXPR", "init", INTEXT(11, "3.3.1"), mn=EX("tXS"), unit="ns")
R("tPW_RESET", "init", INTEXT(12, "3.3.2"), mn=NS(1000), unit="ns")
R("tRST_ADC", "init", INTEXT(12, "3.3.2"), mx=NS(50), unit="ns")
# tCCD_L / tDLLK encodings (MR13 Table 53)
DLLK = [1024, 1024, 1280, 1280, 1536, 1536, 1792, 1792, 2048]
for g, d in zip(GR[:NG], DLLK):
    R("tDLLK", "dll", INTEXT(53, "3.5.15"), mn=NCK(d), unit="nCK", grades=[g])

# ---------------------------------------------------------------- output
def lim_toml(l):
    k = l[0]
    if k == "nck": return '{ nck = %d }' % l[1]
    if k == "ps": return '{ ps = %d }' % l[1]
    if k == "ps_excl": return '{ ps = %d, exclusive = true }' % l[1]
    if k == "max": return '{ rule = "max", nck = %d, ps = %d }' % (l[1], l[2])
    if k == "tck_m": return '{ tck_milli = %d }' % l[1]
    if k == "expr": return '{ expr = %s }' % json.dumps(l[1])
    if k == "tbd": return '{ tbd = true }'
    raise ValueError(l)

hdr = "# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD79-5 for internal use; the specification itself is not reproduced.\n"
UNRES = [
 "Table 520-522 tWR prints 30.000/29.970/30.000/29.964/29.952 ns for DDR5-3200..4800 and TBD from 5200; MR6 Table 38 note 1 says tWR is 30 ns across all bins. The model uses 30 ns (the printed values are the MR6 nCK options times tCK, not a separate limit).",
 "Table 521 prints tCCD_L_WR with unit 'ns' and Table 520 'nCK'; the structured form max(32nCK, 20ns) is used for all.",
 "Table 520 tWTR_S/tWTR_L/tRTP unit column prints 'ns' while the cell is max(nCK, ns); the structured form is authoritative. Tables 522-524 print bare ns values (2.5 / 10 / 7.5) without the nCK floor; the nCK floor of Tables 520/521 is kept for every grade.",
 "Table 523/524 (DDR5-6800..8400) tFAW cells print 'xx ns'; tFAW is TBD there. The 6800..8400 grades have no CL/tAA values (Tables 476-480 are placeholders) and are not supported by the device model.",
 "Speed bin Tables 467-475: values in parentheses next to some B/C tAA/tRCD/tRP cells ('16.344 (16.000)5,7') are an optional lower value under notes 5,7; the model uses the larger (printed first) value. Note text is in 10.10 and was not transcribed.",
 "Table 252 gives the minimum Read to Write time with a '- (Read DQS offset)' term; MR40 (read DQS offset timing) is not modelled, so the term is 0 (the conservative bound).",
 "tCSL_VrefCA_FreqChg (Table 275) is 'tCSL_VrefCA_time'; tVrefCA_time is not numerically defined there.",
 "Table 11 tINIT5 (min 3 nCK NOPs after CS_n high) is stated with the note 'Min number of NOP commands issued after CS_n High (tINIT4)'.",
 "tRAS max prints '5x tREFI1' in Tables 467-475 (DDR4 had 9 x tREFI); the model enforces 5 x tREFI1 as printed.",
 "tREFI1 85C..95C row prints tREFI/2 = 1.95 us; MR4 refresh-rate codes imply the same switch at 85C.",
]
with open(os.path.join(ROOT, "docs/ref/ddr5/timing.toml"), "w") as f:
    f.write(hdr)
    f.write("unresolved = [\n" + "".join("  %s,\n" % json.dumps(u) for u in UNRES) + "]\n\n")
    f.write("[meta]\nsource = \"JESD79-5 (2020 Jul) 13.3 Tables 520-524 and the AC tables inside Sections 3-4 (cited per row); 10 Tables 467-475 for tAA/tRCD/tRP/tRAS/tRC\"\n")
    f.write("grades = [%s]\n" % ", ".join(str(g) for g in GR))
    f.write("placeholder_grades = [%s]\n" % ", ".join(str(g) for g in GR[NG:]))
    f.write('value_forms = ["{ nck = N }", "{ ps = N } (also exclusive)", "{ rule = max, nck = A, ps = B }  max(A nCK, B ps)", "{ tck_milli = N }  thousandths of tCK", "{ expr = text }  symbolic, resolved by the device from MR state", "{ tbd = true }"]\n')
    f.write('rounding = "13.2: nCK = trunc((ps*1000/tCK_ps_RD + 990)/1000) (integer form preferred, correction 0.01)"\n\n')
    for r in rows:
        f.write("[[param]]\n")
        f.write('name = %s\ngroup = "%s"\ngrade = %d\n' % (json.dumps(r["name"]), r["group"], r["grade"]))
        for k in ("bin", "density", "refresh_mode", "temp"):
            if k in r: f.write('%s = %s\n' % (k, json.dumps(r[k])))
        if r["min"]: f.write("min = %s\n" % lim_toml(r["min"]))
        if r["max"]: f.write("max = %s\n" % lim_toml(r["max"]))
        f.write('unit = %s\nsrc = %s\n' % (json.dumps(r["unit"]), json.dumps(r["src"])))
        if r["notes"]: f.write("notes = %s\n" % json.dumps(r["notes"]))
        f.write("\n")

with open(os.path.join(ROOT, "docs/ref/ddr5/speed_bins.toml"), "w") as f:
    f.write(hdr)
    f.write('[meta]\nsource = "JESD79-5 (2020 Jul) 10.1-10.9 Tables 467-475"\ncwl_rule = "CWL = CL - 2 (every bin row; 3.5.2 Table 26 note 2: WL = RL - 2)"\n')
    f.write('tras = "32 ns min, 5 x tREFI1 max"\ntrc = "tRAS + tRP"\ncl_codes = "MR0 OP[6:2]: 00000=22, step 2 up to 10110=66 (Table 26)"\n')
    f.write('down_bins = "each bin also supports the lower data rates listed in its table (Supported Frequency Down Bins); not transcribed per row: a lower grade is checked as its own table (the device is configured with one grade and one bin)"\n\n')
    for g in GR[:NG]:
        for b in "ABC":
            cl, aa = BINS[g][b]
            f.write('[[bin]]\ngrade = %d\nbin = "%s"\nname = "DDR5-%d%s"\ncl = %d\nnrcd = %d\nnrp = %d\ncwl = %d\ntck_min_ps = %d\ntaa_ps = %d\ntrcd_ps = %d\ntrp_ps = %d\ntras_ps = 32000\ntrc_ps = %d\nsrc = "%s"\n\n' % (
                g, b, g, b, cl, cl, cl, cl - 2, TCK[g], aa, aa, aa, RAS_PS + aa, BT[g]))

def lim_rs(l):
    if l is None: return "Lim::None"
    k = l[0]
    return {"nck": lambda: f"Lim::Nck({l[1]})", "ps": lambda: f"Lim::Ps({l[1]})", "ps_excl": lambda: f"Lim::PsExcl({l[1]})",
            "max": lambda: f"Lim::Max({l[1]}, {l[2]})", "tck_m": lambda: f"Lim::TckMilli({l[1]})",
            "expr": lambda: f"Lim::Expr({json.dumps(l[1])})", "tbd": lambda: "Lim::Tbd"}[k]()
os.makedirs(os.path.join(ROOT, "crates/ddr5/src"), exist_ok=True)
with open(os.path.join(ROOT, "crates/ddr5/src/generated.rs"), "w") as f:
    f.write("// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.\n// GENERATED by tools/ddr5/gen_timing.py from JESD79-5 (2020 Jul); do not edit.\n")
    f.write("use crate::spec::{Lim, Row};\n\npub const GRADES: [u32; %d] = [%s];\n" % (len(GR), ", ".join(map(str, GR))))
    f.write("pub const TCK_MIN_PS: [i64; %d] = [%s];\n" % (len(GR), ", ".join(str(TCK[g]) for g in GR)))
    f.write("pub const TCK_MAX_PS: [i64; %d] = [%s];\n" % (len(GR), ", ".join(str(TCKMAX[g]) for g in GR)))
    f.write("/// (grade, bin, CL, tAA ps)\npub const SPEED_BINS: &[(u32, char, u32, i64)] = &[\n")
    for g in GR[:NG]:
        for b in "ABC":
            cl, aa = BINS[g][b]
            f.write("    (%d, '%s', %d, %d),\n" % (g, b, cl, aa))
    f.write("];\n\npub static ROWS: &[Row] = &[\n")
    for r in rows:
        f.write('    Row { name: %s, grade: %d, bin: %s, density: %d, mode: %s, min: %s, max: %s, src: %s },\n' % (
            json.dumps(r["name"]), r["grade"], ("'%s'" % r["bin"]) if "bin" in r else "'-'", r.get("density", 0),
            json.dumps(r.get("refresh_mode", "")), lim_rs(r["min"]), lim_rs(r["max"]), json.dumps(r["src"])))
    f.write("];\n")
print("rows", len(rows), "names", len({r["name"] for r in rows}))
