#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generates docs/ref/lpddr4/timing.toml and crates/lpddr4/src/generated.rs from the AC tables of JESD209-4E.

The pdftotext extraction loses merged cells (Tables 88, 100, 101, 105-108, 118, 125, 167), so the table cells are
transcribed in PARAMS below (from the text and from rendered pages), each row naming its table, printed page and the
`expect` string (whitespace-free) that must occur in the spec text window of that table.  When the extracted text
(/mnt/ssd/carc-models-specs/lpddr4/209-4E.txt, outside git) exists, every `expect` is checked and the result is written
as `verified` into timing.toml; a missing string is reported on stderr and the generator exits 1 with --strict.

Row fields: name, bound (min|max), ns (milli-ns, i.e. 18ns = 18000), nck, tck (millionths of tCK), combine
(max | min | ns | nck | tck | sum), rates (data rates the row applies to, empty = all), width (16 | 8 | 0 = both),
density (per-channel Gb, 0 = all), src.

Usage: gen_timing.py [--strict] [--spec <txt>]
"""
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", ".."))
SPEC = "/mnt/ssd/carc-models-specs/lpddr4/209-4E.txt"
RATES = [533, 1066, 1600, 2133, 2667, 3200, 3733, 4267]
REV = "JESD209-4E (June 2024)"

PARAMS = []


def p(name, bound, src, expect, ns=None, nck=None, tck=None, combine="max", rates=(), width=0, density=0, note=""):
    PARAMS.append(dict(name=name, bound=bound, src=src, expect=expect, ns=ns, nck=nck, tck=tck, combine=combine,
                       rates=list(rates), width=width, density=density, note=note))


def ns(v):
    return int(round(v * 1000))


T88 = "Table 88 (p.76)"
T89 = "Table 89 (p.76)"
# ---- core (Table 88/89)
p("tSR", "min", T88, "max(15ns,3nCK)", ns=ns(15), nck=3)
p("tXSR_base", "min", T88, "max(tRFCab+7.5ns,2nCK)", ns=ns(7.5), nck=2, note="tXSR = max(tRFCab + 7.5 ns, 2 nCK); this row is the 7.5 ns/2 nCK addend, tRFCab is added by the device")
p("tXP", "min", T88, "max(7.5ns,5nCK)", ns=ns(7.5), nck=5)
p("tCCD", "min", T88, "tCCDMIN8tCK(avg)", nck=8, combine="nck", note="BL16; BL32 needs 8 more nCK (Table 88 note 3)")
p("tRTP", "min", T88, "max(7.5ns,8nCK)", ns=ns(7.5), nck=8)
p("tRCD", "min", T88, "max(18ns,4nCK)", ns=ns(18), nck=4)
p("tRPpb", "min", T88, "max(18ns,4nCK)", ns=ns(18), nck=4)
p("tRPab", "min", T88, "max(21ns,4nCK)", ns=ns(21), nck=4)
p("tRAS", "min", T88, "max(42ns,3nCK)", ns=ns(42), nck=3)
p("tRAS(max)", "max", T88, "min(9*tREFI*RefreshRate,70.2us)", ns=ns(70200), combine="min", note="min(9 x tREFI x refresh-rate multiplier, 70.2 us); the 9 x tREFI term is computed by the device")
p("tWR", "min", T88, "max(18ns,6nCK)", ns=ns(18), nck=6, width=16)
p("tWR", "min", T89, "max(20ns,6nCK)", ns=ns(20), nck=6, width=8)
p("tWTR", "min", T88, "max(10ns,8nCK)", ns=ns(10), nck=8, width=16)
p("tWTR", "min", T89, "max(12ns,8nCK)", ns=ns(12), nck=8, width=8)
p("tRRD", "min", T88, "max(10ns,4nCK)", ns=ns(10), nck=4, rates=[533, 1066, 1600, 2133, 2667, 3200, 3733])
p("tRRD", "min", T88, "max(7.5ns,|4nCK)", ns=ns(7.5), nck=4, rates=[4267])
p("tPPD", "min", T88, "4tCK(avg)", nck=4, combine="nck", note="not applied to auto-precharge (note 1)")
p("tFAW", "min", T88, "4030", ns=ns(40), rates=[533, 1066, 1600, 2133, 2667, 3200, 3733], combine="ns")
p("tFAW", "min", T88, "4030", ns=ns(30), rates=[4267], combine="ns")
p("tCCDMW", "min", "Table 105 note 3 (p.127)", "tCCDMW=32*tCK", nck=32, combine="nck", note="4 x tCCD at BL16")
# ---- read (Tables 94-96)
T94 = "Table 94 (p.88)"
p("tRPRE", "min", T94, "tRPREMin1.8", tck=1800000, combine="tck")
p("tRPST", "min", T94, "0.5tCKREADpostamble", tck=400000, combine="tck", note="MR1 OP[7] = 0")
p("tRPSTE", "min", T94, "1.5tCKREADpostamble", tck=1400000, combine="tck", note="MR1 OP[7] = 1 (the extended postamble)")
p("tDQSQ", "max", T94, "tDQSQMax0.18", tck=90000, combine="tck", note="0.18 UI, UI = tCK/2 (Table 221 note 1)")
p("tDQSCK", "min", "Table 95 (p.89)", "tDQSCK1.53.5ns", ns=ns(1.5), combine="ns")
p("tDQSCK", "max", "Table 95 (p.89)", "tDQSCK1.53.5ns", ns=ns(3.5), combine="ns")
p("tDQSCK_rank2rank", "max", "Table 96 (p.89)", "tDQSCK_rank2rank", ns=ns(1.0), combine="ns")
# ---- write (Table 99)
T99 = "Table 99 (p.96)"
p("tDQSS", "min", T99, "tDQSS|0.75", tck=750000, combine="tck")
p("tDQSS", "max", T99, "tDQSS|1.25", tck=1250000, combine="tck")
p("tDQSH", "min", T99, "tDQSHMin0.4", tck=400000, combine="tck")
p("tDQSL", "min", T99, "tDQSLMin0.4", tck=400000, combine="tck")
p("tDSS", "min", T99, "tDSSMin0.2", tck=200000, combine="tck")
p("tDSH", "min", T99, "tDSHMin0.2", tck=200000, combine="tck")
p("tWPRE", "min", T99, "tWPREMin1.8", tck=1800000, combine="tck")
p("tWPST", "min", T99, "0.5tCKWritepostamble", tck=400000, combine="tck", note="MR3 OP[1] = 0")
p("tWPSTE", "min", T99, "1.5tCKWritepostamble", tck=1400000, combine="tck", note="MR3 OP[1] = 1")
# ---- refresh (Tables 118/119, 121)
T118 = "Table 118/119 (p.153)"
p("tREFW", "max", T118, "32ms", ns=ns(32_000_000), combine="ns")
p("tREFI", "max", T118, "3.904", ns=ns(3904), combine="ns", note="1x; Table 118 prints 3.904 us, §4.47.1 prints 3.906 us (UNRESOLVED, 3.904 used)")
p("tREFIpb", "max", T118, "488", ns=ns(488), combine="ns")
for dens, rfc, pb, pbr in [(1, 130, 60, 60), (2, 130, 60, 60), (3, 180, 90, 90), (4, 180, 90, 90), (6, 280, 140, 90),
                           (8, 280, 140, 90), (12, 380, 190, 90), (16, 380, 190, 90)]:
    p("tRFCab", "min", T118, "RefreshCycleTime(AllBanks)", ns=ns(rfc), combine="ns", density=dens)
    p("tRFCpb", "min", T118, "RefreshCycleTime(PerBank)", ns=ns(pb), combine="ns", density=dens)
    p("tpbR2pbR", "min", T118, "tpbR2pbR", ns=ns(pbr), combine="ns", density=dens)
p("tXSR_abort_add", "min", "Table 118 note 2 (p.153)", "tXSR_abort(min)isdefinedastRFCpb+17.5ns", ns=ns(17.5), combine="ns", note="tXSR_abort = tRFCpb + 17.5 ns; 12 Gb dual / 6 Gb single channel die and above")
for dens, ab, pb in [(8, 210, 170), (12, 280, 190), (16, 280, 190)]:
    p("tRFMab", "min", "Table 176 (p.270)", "tRFMab", ns=ns(ab), combine="ns", density=dens)
    p("tRFMpb", "min", "Table 176 (p.270)", "tRFMpb", ns=ns(pb), combine="ns", density=dens)
p("tESCKE", "min", "Table 121 (p.158)", "Max(1.75ns,|3tCK)", ns=ns(1.75), nck=3)
# ---- mode registers (Table 123, 127)
T123 = "Table 123 (p.164)"
p("tMRR", "min", T123, "tMRRMin8nCK", nck=8, combine="nck")
p("tMRW", "min", T123, "MAX(10ns,|10nCK)", ns=ns(10), nck=10)
p("tMRD", "min", T123, "max(14ns,|10nCK)", ns=ns(14), nck=10)
p("tMRRI_add", "min", T123, "tRCD+3nCK", nck=3, combine="nck", note="tMRRI = tRCD + 3 nCK after tXP")
p("tVRCG_ENABLE", "max", "Table 127 (p.169)", "tVRCG_ENABLE-200ns", ns=ns(200), combine="ns")
p("tVRCG_DISABLE", "max", "Table 127 (p.169)", "tVRCG_DISABLE-100ns", ns=ns(100), combine="ns")
# ---- command bus training (Table 132)
T132 = "Table 132 (p.188)"
p("tCKELCK", "min", "Table 132 (p.188) and Table 174", "Max(5ns,5nCK)", ns=ns(5), nck=5)
p("tDStrain", "min", T132, "tDStrainMin2ns", ns=ns(2), combine="ns")
p("tDHtrain", "min", T132, "tDHtrainMin2ns", ns=ns(2), combine="ns")
p("tADR", "max", T132, "tADRMax20ns", ns=ns(20), combine="ns")
p("tDQSCKE", "min", T132, "tDQSCKEMin10ns", ns=ns(10), combine="ns")
p("tCAENT", "min", T132, "tCAENTMin250ns", ns=ns(250), combine="ns")
p("tVREFCA_LONG", "max", T132, "tVREFCA_LONGMax250ns", ns=ns(250), combine="ns")
p("tVREFCA_SHORT", "max", T132, "tVREFCA_SHORTMax80ns", ns=ns(80), combine="ns")
p("tCKPRECS_add", "min", T132, "2tck+tXP", nck=2, combine="nck", note="tCKPRECS = 2 tCK + tXP")
p("tCKPSTCS", "min", T132, "max(7.5ns,5nCK))", ns=ns(7.5), nck=5)
p("tCS_VREF", "min", T132, "tCS_VREFMin2tCK", nck=2, combine="nck")
p("tCKEHDQS", "min", T132, "tCKEHDQS10ns", ns=ns(10), combine="ns")
p("tCKCKEH", "min", T132, "Max(1.75ns,3nCK)", ns=ns(1.75), nck=3)
p("tMRZ", "min", T132, "tMRZMin1.5ns", ns=ns(1.5), combine="ns")
p("tCKELODTon", "min", T132, "tCKELODTonMin20ns", ns=ns(20), combine="ns")
p("tCKELODToff", "min", T132, "tCKELODToffMin20ns", ns=ns(20), combine="ns")
p("tXCBT_Short", "min", T132, "Max(5nCK,200ns)", ns=ns(200), nck=5)
p("tXCBT_Middle", "min", T132, "Max(5nCK,200ns)", ns=ns(200), nck=5)
p("tXCBT_Long", "min", T132, "Max(5nCK,250ns)", ns=ns(250), nck=5)
# ---- command bus training mode 2 of byte mode (Table 138, p.205-206)
T138 = "Table 138 (p.205)"
T138B = "Table 138 (p.206)"
p("tCACD_m2", "min", T138B, "tCACDMinMax(110ns,4nCK)", ns=ns(110), nck=4)
p("tDQSICYC_min", "min", T138, "tDQSICYC", ns=ns(5), combine="ns", note="DQS input period at CBT, minimum 5 ns (Table 138 prints Min 5 ns / Max 100 ns)")
p("tDQSICYC_max", "max", T138, "tDQSICYC", ns=ns(100), combine="ns", note="DQS input period at CBT, maximum 100 ns")
p("tHZ2VREF", "min", T138, "tHZ2VREFMinMax(10ns,5nCK)", ns=ns(10), nck=5)
p("tCBTRTW", "min", T138, "tCBTRTWMin2ns", ns=ns(2), combine="ns")
p("tVREFCA2_LONG", "max", T138, "tVREFCA_LongMax250ns", ns=ns(250), combine="ns")
p("tVREFCA2_MIDDLE", "max", T138, "tVREFCA_MiddleMax200ns", ns=ns(200), combine="ns")
p("tVREFCA2_SHORT", "max", T138, "tVREFCA_ShortMax100ns", ns=ns(100), combine="ns")
p("tAD2DQ7", "min", T138, "Min3nstAD2DQ7toDQ7toggleMax10ns", ns=ns(3), combine="ns")
p("tAD2DQ7", "max", T138, "Min3nstAD2DQ7toDQ7toggleMax10ns", ns=ns(10), combine="ns")
p("tADSPW", "min", T138, "Min3nstADSPWPulseWidthMax10ns", ns=ns(3), combine="ns")
p("tADSPW", "max", T138, "Min3nstADSPWPulseWidthMax10ns", ns=ns(10), combine="ns")
p("tDQ7SH", "min", T138, "tDQ7SH", ns=ns(10), combine="ns")
p("tDQ7SH", "max", T138, "tDQ7SH", ns=ns(60), combine="ns")
p("tADVW", "min", T138, "tADVW", ns=ns(16), combine="ns")
p("tADVW", "max", T138, "tADVW", ns=ns(80), combine="ns")
p("tODToffCBT", "max", T138B, "tODToffCBTMax20ns", ns=ns(20), combine="ns")
p("tODTonCBT", "max", T138B, "tODTonCBTMaxMax(10ns,5nCK)", ns=ns(10), nck=5)
p("tCKELODTon_m2", "max", T138B, "tCKELODTonMax20ns", ns=ns(20), combine="ns")
p("tCKELODToff_m2", "max", T138B, "tCKELODToffMax20ns", ns=ns(20), combine="ns")
p("tCKEHODToff", "max", T138B, "tCKEHODToffMax20ns", ns=ns(20), combine="ns")
# ---- frequency set point (Table 141)
T141 = "Table 141 (p.209)"
p("tFC_Short", "min", T141, "tFC_ShortMIN200ns", ns=ns(200), combine="ns")
p("tFC_Middle", "min", T141, "tFC_MiddleMIN200ns", ns=ns(200), combine="ns")
p("tFC_Long", "min", T141, "tFC_LongMIN250ns", ns=ns(250), combine="ns")
p("tCKFSPE", "min", T141, "max(7.5ns,4nCK)", ns=ns(7.5), nck=4)
p("tCKFSPX", "min", T141, "max(7.5ns,4nCK)", ns=ns(7.5), nck=4)
# ---- write leveling (Tables 144/145)
T144 = "Table 144 (p.214)"
p("tWLDQSEN", "min", T144, "tWLDQSEN", nck=20, combine="nck")
p("tWLWPRE", "min", T144, "tWLWPRE", nck=20, combine="nck")
p("tWLMRD", "min", T144, "tWLMRD", nck=40, combine="nck")
p("tWLO", "max", T144, "tWLO", ns=ns(20), combine="ns")
p("tCKPRDQS", "min", T144, "max(7.5ns,4nCK)", ns=ns(7.5), nck=4)
p("tCKPSTDQS", "min", T144, "max(7.5ns,4nCK)", ns=ns(7.5), nck=4)
# Table 145 has the columns 1600 | 2400 | 3200 | 4266. A data rate with no column of its own takes the next lower column (defined here:
# 533/1066 -> 1600, 2133/2667 -> 2400 as before, 3733 -> 3200); the lower column is the stricter of the neighbours.
for cols, h in [([533, 1066, 1600], 150), ([2133, 2667], 100), ([3200, 3733], 75), ([4267], 50)]:
    nt = "rates without their own column of Table 145 take the next lower column (defined here)" if len(cols) > 1 else ""
    p("tWLH", "min", "Table 145 (p.215)", "Writelevelingholdtime", ns=h, combine="ns", rates=cols, note=nt)
    p("tWLS", "min", "Table 145 (p.215)", "Writelevelingsetuptime", ns=h, combine="ns", rates=cols, note=nt)
# ---- training commands
p("tMPCWR_add", "min", "Table 151 (p.229)", "tRCD+3nCK", nck=3, combine="nck", note="tMPCWR = tRCD + 3 nCK after tXP")
p("tOSCO", "min", "Table 153 (p.234)", "Max(40ns,8nCK)", ns=ns(40), nck=8)
p("tSDO", "max", "Table 154 (p.236)", "Max(12nCK,20ns)", ns=ns(20), nck=12)
p("tWRWTR_add", "min", "Table 157 note 1 (p.241)", "tWRWTR=WL+BL/2+RU(tDQSS(max)/tCK)+max(RU(7.5ns/tCK),8nCK)", ns=ns(7.5), nck=8)
p("tRTRRD_add", "min", "Table 157 note 3 (p.241)", "tRTRRD=RL+RU(tDQSCK(max)/tCK)+BL/2+RD(tRPST)+max(RU(7.5ns/tCK),8nCK)", ns=ns(7.5), nck=8)
# ---- ZQ (Table 159)
T159 = "Table 159 (p.244)"
p("tZQCAL", "min", T159, "tZQCAL", ns=ns(1000), combine="ns")
p("tZQLAT", "min", T159, "max(30ns,8nCK)", ns=ns(30), nck=8)
p("tZQRESET", "min", T159, "max(50ns,3nC", ns=ns(50), nck=3)
# ---- ODT (Tables 166-168)
p("tODTon", "min", "Table 168 (p.253)", "tODTon,min1.5", ns=ns(1.5), combine="ns")
p("tODTon", "max", "Table 168 (p.253)", "tODTon,max3.5", ns=ns(3.5), combine="ns")
p("tODToff", "min", "Table 168 (p.253)", "tODToff,min1.5", ns=ns(1.5), combine="ns")
p("tODToff", "max", "Table 168 (p.253)", "tODToff,max3.5", ns=ns(3.5), combine="ns")
# ---- power down (Table 174)
T174 = "Table 174 (p.265)"
p("tCKE", "min", T174, "Max(7.5ns,|4nCK)", ns=ns(7.5), nck=4)
p("tCMDCKE", "min", T174, "Max(1.75ns,|3nCK)", ns=ns(1.75), nck=3)
p("tCSCKE", "min", T174, "tCSCKEMin1.75", ns=ns(1.75), combine="ns")
p("tCKELCS", "min", T174, "Max(5ns,|5nCK)", ns=ns(5), nck=5)
p("tCSCKEH", "min", T174, "tCSCKEHMin1.75", ns=ns(1.75), combine="ns")
p("tCKEHCS", "min", T174, "Max(7.5ns,|5nCK)", ns=ns(7.5), nck=5)
p("tMRWCKEL", "min", T174, "Max(14ns,|10nCK)", ns=ns(14), nck=10)
p("tZQCKE", "min", T174, "Max(1.75ns,|3nCK)", ns=ns(1.75), nck=3)
# ---- initialization (Tables 9, 10), PPR (Table 178)
T9 = "Table 9 (p.41)"
p("tINIT0", "max", T9, "tINIT0|20", ns=ns(20_000_000), combine="ns")
p("tINIT1", "min", T9, "tINIT1200", ns=ns(200_000), combine="ns")
p("tINIT2", "min", T9, "tINIT210", ns=ns(10), combine="ns")
p("tINIT3", "min", T9, "tINIT32", ns=ns(2_000_000), combine="ns")
p("tINIT4", "min", T9, "tINIT45", nck=5, combine="nck")
p("tINIT5", "min", T9, "tINIT52", ns=ns(2_000), combine="ns")
p("tCKb", "min", T9, "tCKb", ns=ns(18), combine="ns", note="minimum boot clock period guaranteed by DRAM test is 18 ns (Table 9 note 1)")
p("tPW_RESET", "min", "Table 10 (p.42)", "tPW_RESET100", ns=ns(100), combine="ns")
p("tPGM", "min", "Table 178 (p.274)", "tPGM1000", ns=ns(1_000_000_000), combine="ns")
p("tPGM_Exit", "min", "Table 178 (p.274)", "tPGM_Exit15", ns=ns(15), combine="ns")
p("tPGMPST", "min", "Table 178 (p.274)", "tPGMPST50", ns=ns(50_000), combine="ns")
p("tCKPGM", "min", "Table 178 (p.274)", "tCKPGM1.25", ns=ns(1.25), combine="ns")
# ---- clock (Table 218), only the columns with values
for r, tck in [(1600, 1.25), (3200, 0.625), (4267, 0.468)]:
    p("tCK(avg)", "min", "Table 218 (p.317)", "tCK(avg)", ns=ns(tck), combine="ns", rates=[r])
p("tCK(avg)", "max", "Table 218 (p.317)", "tCK(avg)", ns=ns(100), combine="ns")
p("tCH(avg)", "min", "Table 218 (p.317)", "0.46", tck=460000, combine="tck")
p("tCH(avg)", "max", "Table 218 (p.317)", "0.54", tck=540000, combine="tck")
p("tCL(avg)", "min", "Table 218 (p.317)", "0.46", tck=460000, combine="tck")
p("tCL(avg)", "max", "Table 218 (p.317)", "0.54", tck=540000, combine="tck")
p("tCH(abs)", "min", "Table 218 (p.317)", "0.43", tck=430000, combine="tck")
p("tCH(abs)", "max", "Table 218 (p.317)", "0.57", tck=570000, combine="tck")
p("tCL(abs)", "min", "Table 218 (p.317)", "0.43", tck=430000, combine="tck")
p("tCL(abs)", "max", "Table 218 (p.317)", "0.57", tck=570000, combine="tck")
for r, j, cc in [(1600, 70, 140), (3200, 40, 80)]:
    p("tJIT(per)", "max", "Table 218 (p.317)", "tJIT(per)", ns=j, combine="ns", rates=[r])
    p("tJIT(cc)", "max", "Table 218 (p.317)", "tJIT(cc)", ns=cc, combine="ns", rates=[r])
# ---- derating (Table 219): applies at 85..105 C
p("tRCD_derate", "min", "Table 219 (p.318)", "tRCD+1.875", ns=ns(1.875), combine="ns")
p("tRC_derate", "min", "Table 219 (p.318)", "tRC+3.75", ns=ns(3.75), combine="ns")
p("tRAS_derate", "min", "Table 219 (p.318)", "tRAS+1.875", ns=ns(1.875), combine="ns")
p("tRP_derate", "min", "Table 219 (p.318)", "tRP+1.875", ns=ns(1.875), combine="ns")
p("tRRD_derate", "min", "Table 219 (p.318)", "tRRD+1.875", ns=ns(1.875), combine="ns")
# ---- Rx masks (Tables 220, 222), speed columns: 1333/1600-1867 | 3200 | 4266 (CA); 1600-2400 | 3200 | 4266 (DQ)
p("TdIVW_total", "max", "Table 222 (p.329)", "TdIVW_total", tck=220000 // 2 * 1, combine="tck", rates=[1600, 2133, 2667], note="0.22 UI, UI = tCK/2 (value stored in millionths of tCK)")
p("TdIVW_total", "max", "Table 222 (p.329)", "TdIVW_total", tck=250000 // 2 * 1, combine="tck", rates=[3200, 3733, 4267])
p("TdIPW", "min", "Table 222 (p.329)", "TdIPWDQ", tck=225000, combine="tck", note="0.45 UI")
p("tDQS2DQ", "min", "Table 222 (p.329)", "tDQS2DQ", ns=200, combine="ns")
p("tDQS2DQ", "max", "Table 222 (p.329)", "tDQS2DQ", ns=800, combine="ns")
p("tDQ2DQ", "max", "Table 222 (p.329)", "tDQ2DQ", ns=30, combine="ns")


def norm(s):
    return re.sub(r"\s+", "", s)


def window_text(spec_lines, title, n=140):
    """Body occurrence of `title` (skipping the contents list) plus the following n lines, whitespace removed."""
    idx = [i for i, l in enumerate(spec_lines) if title in l and i > 1000]
    out = []
    for i in idx:
        out.append(norm("".join(spec_lines[i:i + n])))
    return "".join(out)


TITLES = {
    "Table 88": "Table 88 — Core AC Timing for x16 Mode", "Table 89": "Table 89 — Core AC Timing for Byte",
    "Table 94": "Table 94 — Read AC Timing", "Table 95": "Table 95 — tDQSCK Timing Table",
    "Table 96": "Table 96 — tDQSCK_rank2rank", "Table 99": "Table 99 — Write AC Timing",
    "Table 105": "Table 105 — Timing Constraints for Same Bank", "Table 118": "Table 118 — Refresh Requirement",
    "Table 121": "Table 121 — AC Timing Table", "Table 123": "Table 123 — Mode Register Read/Write AC",
    "Table 127": "Table 127 — VRCG", "Table 132": "Table 132 — Command Bus Training AC Timing", "Table 138": "Table 138 — Command Bus Training AC Timing Table for Mode 2",
    "Table 141": "Table 141 — AC Timing Table", "Table 144": "Table 144 — Write Leveling Timing",
    "Table 145": "Table 145 — Write Leveling Setup", "Table 151": "Table 151 — MPC [Write FIFO]",
    "Table 153": "Table 153 — DQS Interval Oscillator AC", "Table 154": "Table 154 — Timing Parameters",
    "Table 157": "Table 157 — Timing Constraints for Training", "Table 159": "Table 159 — ZQCal Timing",
    "Table 168": "Table 168 — Asynchronous ODT", "Table 174": "Table 174 — Power-Down AC",
    "Table 176": "Table 176 — Refresh Management", "Table 178": "Table 178 — PPR Timing",
    "Table 9": "Table 9 — Initialization Timing", "Table 10": "Table 10 — Reset Timing",
    "Table 218": "Table 218 — Clock AC Timings", "Table 219": "Table 219 — Temperature Derating",
    "Table 222": "Table 222 — DRAM DQs in Receive", "Table 127 ": "Table 127 — VRCG",
}


def verify(spec_path):
    if not os.path.exists(spec_path):
        return None
    lines = open(spec_path, encoding="utf-8", errors="replace").read().split("\n")
    cache = {}
    res = []
    for r in PARAMS:
        m = re.match(r"(Table \d+)", r["src"])
        key = m.group(1) if m else None
        t = TITLES.get(key)
        if t is None:
            res.append(None)
            continue
        if t not in cache:
            cache[t] = window_text(lines, t, 160 if key not in ("Table 218",) else 120)
        res.append(all(norm(x).lower() in cache[t].lower() for x in r["expect"].split("|")))
    return res


def toml_str(s):
    return '"' + s.replace("\\", "\\\\").replace('"', '\\"') + '"'


def main():
    strict = "--strict" in sys.argv
    spec = SPEC
    if "--spec" in sys.argv:
        spec = sys.argv[sys.argv.index("--spec") + 1]
    ver = verify(spec)
    missing = []
    out = ["# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.",
           f"# Generated by tools/lpddr4/gen_timing.py from {REV}. Do not edit.",
           "# Units: ns in milli-ns (18000 = 18 ns), tck in millionths of tCK (750000 = 0.75 tCK), nck in clocks.",
           "# combine: max = max(ns, nck x tCK) (min rows) / the larger bound; min = the smaller; ns / nck / tck = a single term.",
           "# `rates` empty = every data rate; width 0 = both x16 and byte mode; density 0 = every density.",
           f'revision = "{REV}"', f"rates = {RATES}", ""]
    rs = []
    for i, r in enumerate(PARAMS):
        v = None if ver is None else ver[i]
        if v is False:
            missing.append(r)
        out.append("[[param]]")
        out.append(f'name = {toml_str(r["name"])}')
        out.append(f'bound = "{r["bound"]}"')
        if r["ns"] is not None:
            out.append(f'ns = {r["ns"]}')
        if r["nck"] is not None:
            out.append(f'nck = {r["nck"]}')
        if r["tck"] is not None:
            out.append(f'tck = {r["tck"]}')
        out.append(f'combine = "{r["combine"]}"')
        if r["rates"]:
            out.append(f'rates = {r["rates"]}')
        if r["width"]:
            out.append(f'width = {r["width"]}')
        if r["density"]:
            out.append(f'density = {r["density"]}')
        out.append(f'src = {toml_str("JESD209-4E " + r["src"])}')
        if r["note"]:
            out.append(f'note = {toml_str(r["note"])}')
        out.append(f'verified = {"true" if v else "false"}' if v is not None else "# verified = n/a (spec text absent)")
        out.append("")
        rs.append(
            "    P { name: %s, max: %s, ns: %d, nck: %d, tck: %d, comb: Comb::%s, rates: %s, width: %d, density: %d, src: %s },"
            % ('"%s"' % r["name"], "true" if r["bound"] == "max" else "false",
               r["ns"] if r["ns"] is not None else -1, r["nck"] if r["nck"] is not None else -1,
               r["tck"] if r["tck"] is not None else -1, r["combine"].capitalize(),
               "&[%s]" % ", ".join(str(x) for x in r["rates"]), r["width"], r["density"],
               '"JESD209-4E %s"' % r["src"]))
    d = os.path.join(ROOT, "docs", "ref", "lpddr4")
    os.makedirs(d, exist_ok=True)
    open(os.path.join(d, "timing.toml"), "w").write("\n".join(out) + "\n")
    g = ["// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.",
         "// Generated by tools/lpddr4/gen_timing.py from docs/ref/lpddr4/timing.toml's source tables. Do not edit.",
         "use crate::spec::{Comb, P};", "", "pub const REVISION: &str = \"%s\";" % REV,
         "pub const PARAMS: &[P] = &[", *rs, "];", ""]
    open(os.path.join(ROOT, "crates", "lpddr4", "src", "generated.rs"), "w").write("\n".join(g))
    n = len(PARAMS)
    print(f"{n} rows; verified against the spec text: " + ("n/a" if ver is None else f"{n - len(missing)}/{n}"))
    for r in missing:
        print("  NOT FOUND in", r["src"], ":", r["name"], r["expect"], file=sys.stderr)
    if missing and strict:
        sys.exit(1)


if __name__ == "__main__":
    main()
