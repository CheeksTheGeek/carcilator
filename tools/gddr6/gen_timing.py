#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generate docs/ref/gddr6/timing.toml and crates/gddr6/src/generated.rs (the timing part) for JESD250D (GDDR6).

Usage: python3 -I tools/gddr6/gen_timing.py <repo root>

IMPORTANT (docs/ref/gddr6/README.md, Resolved #1): the MIN / MAX columns of JESD250D Table 73 (AC Timings) are EMPTY for nearly
every row: the standard names the parameters, units and notes and leaves the numbers to the vendor datasheets. A value printed in
the standard is `src = "spec"` (with its citation); a value computed by a formula the standard prints (Table 53, Table 2, notes) is
`src = "formula"`; every other number is `src = "defined"`: DEFINED HERE (a representative set per data rate, owner-visible and
overridable through `Options`), never presented as JEDEC's. Citations: `JESD250D §x Table n (p.P)`, P = printed page.
"""
import json
import sys

ROOT = sys.argv[1]
GR = {"G12": 664, "G14": 568, "G16": 496, "G18": 440, "G20": 400}  # DEFINED HERE: grade -> tCK(avg) ps (multiples of 8 ps so UI and WCK quarter phases are integer ps)
DENS = ["8Gb", "12Gb", "16Gb", "24Gb", "32Gb"]
rows = []


def cite(t, p, sec):
    return f"JESD250D {sec} {t} (p.{p})"


T73 = lambda p: cite("Table 73", p, "§8.9")
T2 = cite("Table 2", 12, "§3.1")
T53 = cite("Table 53", 135, "§7.23")
T22 = cite("Table 22", 24, "§5.2")
T26 = cite("Table 26", 35, "§5.4")
T27 = cite("Table 27", 40, "§5.5")


def P(name, unit, mn=None, mx=None, src="defined", c=None, rule=None, grade="*", density="*", note="", group=""):
    """One row. mn / mx: number, None, or a dict {grade-or-density: number} (expanded to one row per key)."""
    if isinstance(mn, dict) or isinstance(mx, dict):
        keys = list((mn if isinstance(mn, dict) else mx).keys())
        for k in keys:
            g = k if k in GR else "*"
            d = k if k in DENS else "*"
            P(name, unit, mn[k] if isinstance(mn, dict) else mn, mx[k] if isinstance(mx, dict) else mx, src, c, rule, g, d, note, group)
        return
    rows.append(dict(name=name, group=group, unit=unit, grade=grade, density=density, min=mn, max=mx, src=src,
                     cite=c or "", rule=rule or "", note=note))


D73 = "defined here; JESD250D Table 73 gives no value (vendor datasheet)"

# ---------------------------------------------------------------- clocks (Table 73 p.159)
g = "clock"
P("tCK", "ps", {k: v for k, v in GR.items()}, 20000, "defined", T73(159) + " (tCK row empty)", "tCK_min", group=g,
  note="min = the grade's tCK(avg); max 20 ns = 50 MHz (fCK PLL off, the one number printed in the row, Table 73 p.159)")
P("tCH", "tCK", 0.45, 0.55, "defined", T73(159), "tCH", group=g, note=D73)
P("tCL", "tCK", 0.45, 0.55, "defined", T73(159), "tCL", group=g, note=D73)
P("tHP", "tCK", None, None, "formula", T73(159), "", group=g, note="min(tCH, tCL), printed in the row")
P("tWCK_DDR", "tCK", 0.25, 0.25, "formula", T73(159) + " note 11", "tWCK_ratio", group=g,
  note="nominal WCK period = tCK/4 (WCK DDR: WCK 4x CK, Figure 1 p.6) without jitter")
P("tWCK_QDR", "tCK", 0.5, 0.5, "formula", T73(159) + " note 11", "tWCK_ratio", group=g, note="nominal WCK period = tCK/2 (WCK QDR, Figure 1 p.6)")
P("tWCKH", "tWCK", 0.45, 0.55, "defined", T73(159) + " note 12", "tWCKH", group=g, note=D73)
P("tWCKL", "tWCK", 0.45, 0.55, "defined", T73(159) + " note 12", "tWCKL", group=g, note=D73)
P("fCK", "MHz", 500, {k: 1e6 / v for k, v in GR.items()}, "defined", T73(159), "tCK_min", group=g, note="max per grade = 1/tCK; min 500 MHz defined here (PLL on)")
P("fCKBG", "MHz", None, 1000, "defined", T73(159) + " notes 3, 4", "BG_required", group=g,
  note="above this CK frequency bank groups must be enabled (MR3 OP11 = 1), Table 73 note 4 + §4.3 (p.20)")
P("fCKBG3", "MHz", None, 1600, "defined", T73(159) + " note 3", "tCCDL3_fmax", group=g, note="bank groups with tCCDL = 3 tCK only up to this CK frequency")
P("fCKPIN", "MHz", None, 1000, "defined", T73(159) + " note 5", "fCKPIN", group=g, note="WCK2CK alignment at the balls (MR7 OP0 = 1) only up to this CK frequency")
P("fCKRDQS", "MHz", None, 1000, "defined", T73(159) + " note 6", "fCKRDQS", group=g, note="RDQS mode (MR2 OP9) only up to this CK frequency")
P("fCKVREFC2", "MHz", None, 1000, "defined", T73(159) + " note 6", "fCKVREFC2", group=g, note="Half VREFC (MR7 OP6)")
P("fCKVREFD2", "MHz", None, 1000, "defined", T73(159) + " note 7", "fCKVREFD2", group=g, note="Half VREFD (MR7 OP7)")
P("fCKAUTOSYNC", "MHz", None, 1000, "defined", T73(159) + " note 8", "fCKAUTOSYNC", group=g, note="WCK2CK auto synchronization (MR7 OP4)")
P("fCKLP1", "MHz", None, 1000, "defined", T73(159) + " note 9", "fCKLP1", group=g, note="low power mode LP1 (MR5 OP0)")
P("fCKLF", "MHz", None, 500, "defined", T73(159) + " note 10", "fCKLF", group=g, note="Low Frequency Mode (MR7 OP3)")
P("fWCKSTOP", "MHz", None, 1000, "defined", T73(160), "WCK2CK_stop", group=g, note="WCK frequency up to which WCK-stop WCK2CK training is allowed (WCK freq, not CK)")

# ---------------------------------------------------------------- CKE_n and CA input timings (p.159/160)
g = "ca"
P("tAS", "ps", 70, None, "defined", T73(159) + " notes 13, 15, 51", "tAS", group=g, note=D73 + "; design parameter at the receiver, applied at the pins by the model (like DDR4 tIS)")
P("tAH", "ps", 70, None, "defined", T73(159) + " notes 13, 15, 51", "tAH", group=g, note=D73)
P("tAPW", "tCK", 0.35, None, "defined", T73(159) + " notes 13-15, 51", "tAPW", group=g, note=D73)
P("tCKES", "ps", 120, None, "defined", T73(160) + " notes 13, 51", "tCKES", group=g, note=D73)
P("tCKEH", "ps", 120, None, "defined", T73(160) + " notes 13, 51", "tCKEH", group=g, note=D73)
P("tCKE", "ns", 4.0, None, "defined", T73(160) + " notes 13, 14, 51", "tCKE", group=g, note=D73 + "; min pulse width of CKE_n for SR/HSR/PD")
P("tCKEPW", "ns", 1.0, None, "defined", T73(160) + " notes 13, 14, 51, 53", "tCKEPW", group=g, note=D73 + "; scope: CAT commands only (note 53)")

# ---------------------------------------------------------------- WCK2CK (p.160)
g = "wck2ck"
P("tWCK2MRS", "ns", 20.0, None, "defined", T73(160), "tWCK2MRS", group=g, note=D73 + "; WCK stopped (WCK_t low, WCK_c high) this long before the MRS entering WCK2CK training")
P("tMRSTWCK", "ns", 20.0, None, "defined", T73(160) + " note 16", "tMRSTWCK", group=g, note=D73 + "; MRS to WCK restart after entering training (divider reset)")
P("tWCK2TR", "tCK", 4.0, None, "defined", T73(160), "tWCK2TR", group=g, note=D73 + "; WCK start to phase movement")
P("tWCK2PH", "ns", 10.0, None, "defined", T73(160), "", group=g, note=D73 + "; phase change to phase detector output (device output timing, not checked)")
P("tWCKHTR", "tWCK", 0.35, 0.65, "defined", T73(160) + " notes 12, 17", "", group=g, note=D73 + "; max WCK duty shift during training (not checked)")
P("tWCK2CKPIN", "tCK", -0.0625, 0.0625, "defined", T73(160) + " note 18", "tWCK2CKPIN_range", group=g,
  note=D73 + "; the device's own offset (Options::wck2ckpin_ps) must lie in this range; early/late is judged against it")
P("tWCK2CKSYNC", "tCK", -0.125, 0.125, "defined", T73(160) + " note 19", "tWCK2CKSYNC", group=g, note=D73 + "; max |phase offset| at WCK2CK training exit")
P("tWCK2CK", "tCK", -0.25, 0.25, "defined", T73(160) + " note 20", "tWCK2CK", group=g, note=D73 + "; max drift of the WCK-to-CK phase after training")

# ---------------------------------------------------------------- data (p.161)
g = "data"
P("tWCK2DQI", "tCK", -0.125, 0.125, "defined", T73(161) + " notes 21, 50", "", group=g, note=D73 + "; range; the device's actual value is Options::wck2dqi_ps (default 0)")
P("tWCK2DQO", "tCK", -0.125, 0.125, "defined", T73(161) + " notes 22, 23, 50", "", group=g, note=D73 + "; range; the model drives at the WCK edge + Options::wck2dqo_ps (default 0)")
P("tDIPW", "UI", 0.50, None, "defined", T73(161) + " notes 24, 25, 51", "tDIPW", group=g, note=D73)
P("tDIVW", "UI", 0.40, None, "defined", T73(161) + " notes 24, 26, 51", "tDIVW", group=g, note=D73 + "; PLL on. The eye is `tDIVW` wide centred on the sample point (WCK edge + tWCK2DQI); a DQ/DBI_n change inside it is a violation and the bit is X")
P("tDIVW_PLLOFF", "UI", 0.45, None, "defined", T73(161) + " notes 24, 26, 51", "tDIVW", group=g, note=D73 + "; PLL off")
P("tDQDQI", "UI", None, 0.12, "defined", T73(161) + " notes 27, 50", "", group=g, note=D73 + " (skew limit of the controller's DQ launch)")
P("tDQDQO", "UI", None, 0.12, "defined", T73(161) + " notes 28, 50", "", group=g, note=D73)

# ---------------------------------------------------------------- row access (p.161)
g = "row"
P("tRC", "ns", 44.0, None, "defined", T73(161), "tRC", group=g, note=D73 + "; ACTIVATE to ACTIVATE same bank")
P("tRAS", "ns", 32.0, None, "defined", T73(161) + " note 29", "tRAS", group=g, note="min defined here; the max (9 x tREFI) is the printed row tRAS_max")
P("tRAS_max", "ns", None, 17100.0, "formula", T73(161), "tRAS_max", group=g, note="9 x tREFI(max = 1.9 us) printed in the standard")
P("tRCDRD", "ns", 14.0, None, "defined", T73(161), "tRCDRD", group=g, note=D73)
P("tRCDWR", "ns", 10.0, None, "defined", T73(161), "tRCDWR", group=g, note=D73)
P("tRCDRTR", "ns", 14.0, None, "defined", T73(161), "tRCDRTR", group=g, note=D73 + "; ACTIVATE to RDTR")
P("tRCDWTR", "ns", 10.0, None, "defined", T73(161), "tRCDWTR", group=g, note=D73 + "; ACTIVATE to WRTR")
P("tRCDLTR", "ns", 14.0, None, "defined", T73(161), "tRCDLTR", group=g, note=D73 + "; ACTIVATE to LDFF")
P("tREFTR", "ns", 20.0, None, "defined", T73(161), "tREFTR", group=g, note=D73 + "; REFab to RDTR/WRTR/LDFF (MR5 OP2 = 0)")
P("tRRDL", "ns", 6.0, None, "defined", T73(161) + " note 30", "tRRDL", group=g, note=D73 + "; same bank group, bank groups enabled")
P("tRRDS", "ns", 4.0, None, "defined", T73(161) + " note 31", "tRRDS", group=g, note=D73)
P("tFAW", "ns", 24.0, None, "defined", T73(161) + " note 32", "tFAW", group=g, note=D73 + "; at most 4 ACTIVATEs per rolling tFAW (preferred: 4 x tRRD, §7.6 p.82)")
P("tRREFD", "ns", 8.0, None, "defined", T73(161) + " note 33", "tRREFD", group=g, note=D73)
P("tRTPL", "tCK", 3.0, None, "defined", T73(161) + " note 34", "tRTP", group=g, note=D73 + "; READ to PRE same bank, bank groups enabled")
P("tRTPS", "tCK", 2.0, None, "defined", T73(161) + " note 35", "tRTP", group=g, note=D73)
P("tPPD", "ns", 1.5, None, "defined", T73(161), "tPPD", group=g, note=D73)
P("tRP", "ns", 12.0, None, "defined", T73(161), "tRP", group=g, note=D73)
P("tWR", "ns", 15.0, None, "defined", T73(161), "tWR", group=g, note=D73)

# ---------------------------------------------------------------- column access (p.161/162)
g = "col"
P("tCCDS", "tCK", 2.0, None, "formula", T73(161) + " notes 31, 37; §4.3 Figure 9 (p.21)", "tCCD", group=g,
  note="Figure 9: 'tCCDS = 2 * tCK' (BL16 = 2 tCK of data); not a Table 73 number")
P("tCCDL4", "tCK", 4.0, None, "formula", T73(161) + " notes 30, 36; MR3 Figure 34 (p.52)", "tCCD", group=g, note="MR3 OP[11:10] = 10: 'on / tCCDL = 4 tCK'")
P("tCCDL3", "tCK", 3.0, None, "formula", T73(161) + " notes 30, 36; MR3 Figure 34 (p.52)", "tCCD", group=g, note="MR3 OP[11:10] = 11: 'on / tCCDL = 3 tCK'")
P("tCCDMW", "tCK", 6.0, None, "defined", T73(161), "tCCDMW", group=g, note=D73 + "; masked write to masked write, same bank (internal read-modify-write)")
P("tLTLTR", "tCK", 4.0, None, "spec", T73(162), "tLTLTR", group=g, note="the one numeric MIN printed for this block: 'LDFF to LDFF command cycle time: 4 tCK'")
P("tLTRTR", "tCK", 4.0, None, "defined", T73(162), "tLTRTR", group=g, note=D73 + "; LDFF(15) to RDTR")
P("tRDTLT", "tCK", 6.0, None, "defined", T73(162), "tRDTLT", group=g, note=D73 + "; READ or RDTR to LDFF")
P("tWRTLT", "tCK", 8.0, None, "defined", T73(162), "tWRTLT", group=g, note=D73 + "; WRITE to LDFF")
P("tWTRTR", "tCK", 6.0, None, "defined", T73(162), "tWTRTR", group=g, note=D73 + "; WRTR to RDTR")
P("tWRWTR", "tCK", 6.0, None, "defined", T73(162), "tWRWTR", group=g, note=D73 + "; WRITE to WRTR")
P("tWTRL", "ns", 6.0, None, "defined", T73(162) + " note 30", "tWTR", group=g, note=D73)
P("tWTRS", "ns", 2.5, None, "defined", T73(162) + " note 31", "tWTR", group=g, note=D73)
P("tRTW_sys", "tCK", None, None, "formula", T73(162) + " note 38", "", group=g,
  note="tRTW is 'not a device limit' (note 38): the controller's READ to WRITE turnaround; the reference controller uses RL - WL + 4 tCK defined here; the device only checks bus contention (rule BUS)")

# ---------------------------------------------------------------- power down, refresh (p.162/163)
g = "pd"
P("tCKESR", "ns", 30.0, None, "defined", T73(162) + " note 55", "tCKESR", group=g, note=D73 + "; SR entry to exit; note 55 adds tCKSRE + tCKSRX clocks")
P("tHSRF", "ns", 500.0, None, "defined", T73(162), "tHSRF", group=g, note=D73 + "; hibernate SR entry to exit")
P("tCKSRE", "tCK", 10.0, None, "spec", T73(162), "tCKSRE", group=g, note="Table 73: 10 tCK printed")
P("tCKSRX", "tCK", 10.0, None, "spec", T73(162), "tCKSRX", group=g, note="Table 73: 10 tCK printed")
P("tACTPDE", "tCK", 2.0, None, "spec", T73(162), "tACTPDE", group=g, note="Table 73: 2 tCK printed")
P("tPREPDE", "tCK", 2.0, None, "spec", T73(162), "tPREPDE", group=g, note="Table 73: 2 tCK printed")
P("tREFPDE", "ns", 4.0, None, "spec", T73(162), "tREFPDE", group=g, note="Table 73: Max(4 ns, 4 tCK) printed (the 4 tCK arm is applied by the checker)")
P("tMRSPDE", "tCK", None, None, "formula", T73(162), "tMRSPDE", group=g, note="Table 73: = tMOD(min)")
P("tRFCab", "ns", {"8Gb": 110.0, "12Gb": 130.0, "16Gb": 150.0, "24Gb": 180.0, "32Gb": 220.0}, None, "defined", T73(162), "tRFC", group=g,
  note=D73 + "; per density (defined here)")
P("tRFCpb", "ns", {"8Gb": 60.0, "12Gb": 70.0, "16Gb": 80.0, "24Gb": 95.0, "32Gb": 110.0}, None, "defined", T73(162), "tRFC", group=g, note=D73)
P("tXS", "tCK", 400.0, None, "defined", T73(162) + " notes 41, 54", "tXS", group=g, note=D73 + "; excludes WCK2CK and data training (note 41)")
P("tXP", "tCK", 6.0, None, "defined", T73(163) + " note 54", "tXP", group=g, note=D73)
P("tXHP", "ns", 10.0, None, "spec", T73(162), "tXHP", group=g, note="Table 73: 10 ns printed (CKE_n low pulse to exit hibernate SR)")
P("tXSH", "us", 500.0, None, "spec", T73(162), "tXSH", group=g, note="Table 73: 500 us printed")
P("tREF", "ms", None, 32.0, "spec", T73(162), "", group=g, note="Table 73: 32 ms printed (refresh period)")
P("tREFI", "us", None, 1.9, "spec", T73(162) + " note 42", "tREFI", group=g, note="Table 73: 1.9 us max printed; at most 8 REFab postponed (9 x tREFI)")
P("tREFIPB_16", "us", None, 1.9 / 16, "formula", T73(163), "tREFIPB", group=g, note="tREFI/16 (REFpb, MR8 OP7 = 0)")
P("tREFIPB_8", "us", None, 1.9 / 8, "formula", T73(163), "tREFIPB", group=g, note="tREFI/8 (REFp2b, MR8 OP7 = 1)")
P("tABREF", "ms", None, 1.0, "spec", T73(163) + " note 43", "tABREF", group=g,
  note="Table 73 prints '1 ms' in the MIN column ('minimum RATE of REFab'): read here as a MAXIMUM interval of 1 ms between REFab while REFpb refresh is used (README UNRESOLVED 2)")
P("tPD", "ns", None, 17100.0, "formula", T73(163), "tPD_max", group=g, note="Table 73: 9 x tREFI printed (power-down entry to exit)")
P("tCPDED", "tCK", 10.0, None, "spec", T73(163) + " note 52", "tCPDED", group=g, note="NOPs after PDE/SRE")
P("tVOFF", "ns", 100.0, None, "spec", T73(163), "", group=g, note="hibernate entry to VDDQ power-off ramp (power sequencing, electrical: not modelled)")
P("tHEX", "ms", 2.0, None, "spec", T73(163), "tHEX", group=g, note="VDDQ stable to hibernate exit: modelled as the minimum CKE_n-low wait with VDDQ off")
P("tCTEN", "ms", None, 1.0, "spec", T73(163), "", group=g, note="VDDQ stable to CKE_n stable HIGH (power sequencing: not modelled)")

# ---------------------------------------------------------------- miscellaneous (p.163/164)
g = "misc"
P("tMRD", "tCK", 8.0, None, "defined", T73(163) + " note 44", "tMRD", group=g, note=D73 + "; tMRD <= tMOD")
P("tMOD", "tCK", 12.0, None, "defined", T73(163) + " note 44", "tMOD", group=g, note=D73)
P("tLK", "tCK", 500.0, None, "defined", T73(163), "tLK", group=g, note=D73 + "; PLL/DLL enable to lock")
P("tDCC", "tCK", 2000.0, None, "defined", T73(163) + " note 45", "tDCC", group=g, note=D73 + "; duty cycle corrector")
P("tVS", "us", 10.0, None, "defined", T73(163), "", group=g, note=D73 + "; DVS (dynamic voltage switching) is electrical: not modelled")
P("tKO", "ns", 20.0, None, "defined", T73(163), "tKO", group=g, note=D73 + "; after REFab only NOP for tKO (note p.116)")
P("tVREFC2", "ns", 100.0, None, "defined", T73(163) + " note 46", "tVREF", group=g, note=D73)
P("tVREFC", "ns", 100.0, None, "defined", T73(163) + " note 47", "tVREF", group=g, note=D73)
P("tVREFD", "ns", 100.0, None, "defined", T73(163) + " note 48", "tVREF", group=g, note=D73)
P("tVREFD2", "ns", 100.0, None, "defined", T73(163) + " note 49", "tVREF", group=g, note=D73)
P("tATS", "ns", 10.0, None, "spec", T2, "tATS", group=g, note="Table 2 (and Table 73): 10 ns printed")
P("tATH", "ns", 10.0, None, "spec", T2, "tATH", group=g, note="Table 2 (and Table 73): 10 ns printed")
P("tADR", "ns", None, 2.5, "defined", T22, "", group=g, note="CAT command to data out: Table 22 min 0, max vendor specific; defined here as 2.5 ns, the model drives at once")
P("tADZ", "ns", None, 5.0, "defined", T22, "", group=g, note="Table 22: vendor specific")
P("tWRIDON", "ns", None, 20.0, "defined", T73(163), "", group=g, note="Vendor ID on (device output timing)")
P("tWRIDOFF", "ns", 20.0, None, "defined", T73(163), "", group=g, note="Vendor ID off")

# ---------------------------------------------------------------- initialization (Table 2, p.12)
g = "init"
P("tINIT1", "us", 200.0, None, "spec", T2, "tINIT1", group=g, note="RESET_n initial LOW time after power-up")
P("tINIT2", "us", 1000.0, None, "spec", T2, "tINIT2", group=g, note="after RESET_n de-assertion before starting the CK clock")
P("tINIT3", "tCK", 100.0, None, "spec", T2, "tINIT3", group=g, note="stable CK clock cycles before issuing valid commands")
P("tRES", "ns", 100.0, None, "spec", T2, "tRES", group=g, note="RESET_n LOW time with stable power")
P("tVALTEMP", "us", 1500.0, None, "spec", T2, "tVALTEMP", group=g, note="temperature sensing time after RESET_n de-assertion")

doc = {
    "grades": GR,
}


def fmt(x):
    if x is None:
        return None
    if isinstance(x, str):
        return json.dumps(x, ensure_ascii=False)
    if isinstance(x, float):
        return repr(round(x, 9))
    return repr(x)


def emit_toml(path):
    out = ["# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.",
           "# GENERATED by tools/gddr6/gen_timing.py; do not edit. GDDR6 (JESD250D) AC / initialization / training timing parameters.",
           "# `src`: spec = a value printed in JESD250D; formula = computed by a formula the standard prints; defined = DEFINED HERE",
           "# (JESD250D Table 73 leaves MIN/MAX blank for nearly every row: vendor datasheets own the numbers). A row with grade = \"*\" /",
           "# density = \"*\" applies to every grade / density; a specific grade or density overrides it.",
           "", "[grades]  # DEFINED HERE: grade name -> tCK(avg) in ps (data rate = 8 / tCK)"]
    for k, v in GR.items():
        out.append(f'{k} = {v}')
    out.append("")
    for r in rows:
        out.append("[[param]]")
        out.append(f'name = "{r["name"]}"')
        out.append(f'group = "{r["group"]}"')
        out.append(f'unit = "{r["unit"]}"')
        out.append(f'grade = "{r["grade"]}"')
        out.append(f'density = "{r["density"]}"')
        if r["min"] is not None:
            out.append(f'min = {fmt(r["min"])}')
        if r["max"] is not None:
            out.append(f'max = {fmt(r["max"])}')
        out.append(f'src = "{r["src"]}"')
        out.append(f'cite = {fmt(r["cite"])}')
        if r["rule"]:
            out.append(f'rule = "{r["rule"]}"')
        if r["note"]:
            out.append(f'note = {fmt(r["note"])}')
        out.append("")
    open(path, "w").write("\n".join(out))


def emit_rs(path):
    out = ["// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.",
           "// GENERATED by tools/gddr6/gen_timing.py from docs/ref/gddr6 data; do not edit.",
           "//! Generated tables: timing parameter rows (`PARAMS`) and the defined-here speed grades (`GRADES`).",
           "",
           "use crate::spec::{Param, Src, Unit};",
           "",
           "/// DEFINED HERE: grade name and tCK(avg) in ps.",
           "pub static GRADES: &[(&str, u32)] = &["]
    for k, v in GR.items():
        out.append(f'    ("{k}", {v}),')
    out.append("];")
    out.append("")
    out.append("pub static PARAMS: &[Param] = &[")
    um = {"ps": "Ps", "ns": "Ns", "us": "Us", "ms": "Ms", "tCK": "Tck", "UI": "Ui", "MHz": "Mhz", "tWCK": "Twck"}
    sm = {"spec": "Spec", "formula": "Formula", "defined": "Defined"}
    for r in rows:
        mn = "None" if r["min"] is None else f"Some({float(r['min'])!r})"
        mx = "None" if r["max"] is None else f"Some({float(r['max'])!r})"
        out.append(f'    Param {{ name: "{r["name"]}", unit: Unit::{um[r["unit"]]}, grade: "{r["grade"]}", density: "{r["density"]}", min: {mn}, max: {mx}, src: Src::{sm[r["src"]]}, cite: {json.dumps(r["cite"], ensure_ascii=False)}, rule: "{r["rule"]}" }},')
    out.append("];")
    open(path, "w").write("\n".join(out) + "\n")


if __name__ == "__main__":
    import os
    os.makedirs(f"{ROOT}/docs/ref/gddr6", exist_ok=True)
    os.makedirs(f"{ROOT}/crates/gddr6/src", exist_ok=True)
    emit_toml(f"{ROOT}/docs/ref/gddr6/timing.toml")
    emit_rs(f"{ROOT}/crates/gddr6/src/gen_timing.rs")
    n = {"spec": 0, "formula": 0, "defined": 0}
    for r in rows:
        n[r["src"]] += 1
    names = {r["name"] for r in rows}
    print(f"{len(rows)} rows, {len(names)} parameters: {n}")
