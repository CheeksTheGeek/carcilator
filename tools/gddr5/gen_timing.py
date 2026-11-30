#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generate docs/ref/<fam>/timing.toml, docs/ref/<fam>/speed_bins.toml and crates/<fam>/src/generated.rs (timing part)
for GDDR5 (JEDEC JESD212C.01) and GDDR5X (JEDEC JESD232A.01).

Usage: python3 -I tools/gddr5/gen_timing.py <gddr5|gddr5x> <repo root>

IMPORTANT: the MIN / MAX columns of JESD212C.01 Table 54 and JESD232A.01 Table 54 (AC Timings) are EMPTY for nearly every
row: both standards say "some aspects of the standard such as AC timings were not standardized" (clause 1) and defer to the
vendor datasheet. A value printed in the standard is `src = "spec"` (with its citation); a value computed by a rule the
standard prints (round up of tFAW / t32AW / tDAL / WR / RAS, tREFIPB = tREFI / 16, ...) is `src = "formula"`; every other
number is `src = "defined"`: DEFINED HERE (a representative set per speed bin, overridable through `Options`), never presented
as JEDEC's and never taken from a vendor datasheet or model. The speed bins themselves are defined here.

Values: `unit` is the unit printed by the standard (ns / tCK / us / ms); `min` / `max` are stored in the same unit as printed
in the standard (ns values may be fractions). Rounding to clocks is done by the model (crates/<fam>/src/timing.rs): ns rows are
`ceil(ps / tCK)`, which is what the standard states for tFAW / t32AW (7.5) and tDAL (Table 54 note 40).
"""
import json
import sys

FAM = sys.argv[1]
ROOT = sys.argv[2]
X = FAM == "gddr5x"
DOC = "JESD232A.01" if X else "JESD212C.01"
SPEC_NAME = "JESD232A.01" if X else "JESD212C.01"

if X:
    # DEFINED HERE: GDDR5X speed bins by QDR data rate (data rate = 8 / tCK in QDR mode, 4 / tCK in DDR mode); tCK multiples of 8 ps.
    GR = [("Q10", 800), ("Q11", 728), ("Q12", 664), ("Q13", 616), ("Q14", 568)]
    DENS = ["4Gb", "6Gb", "8Gb", "12Gb", "16Gb"]
    UIDIV = 8  # UI = tCK / 8 in QDR mode
else:
    # DEFINED HERE: GDDR5 speed bins by data rate (data rate = 4 / tCK); tCK multiples of 4 ps so UI = tCK / 4 is an integer.
    GR = [("G4", 1000), ("G5", 800), ("G6", 664), ("G7", 568), ("G8", 504)]
    DENS = ["512Mb", "1Gb", "2Gb", "4Gb", "8Gb"]
    UIDIV = 4
GN = [g for g, _ in GR]
TCK = dict(GR)

rows = []


if X:
    # GDDR5X only: Table 54 rows cite their own printed page (tools/gddr5x/gen_pages.py derives the pages from the extract)
    import os
    PAGES = json.load(open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "gddr5x", "table54_pages.json")))["table54"]
    ROWSYM = {"tRASmax": "tRAS", "tPDmax": "tPD"}
    T54_RANGE = "JESD232A.01 8.8 Table 54 (pp.125-130)"
    NOVAL_RANGE = "defined here; Table 54 gives no value (vendor datasheet)"

    def xcite(name, c):
        if not c.startswith(T54_RANGE):
            return c
        sym = ROWSYM.get(name, name)
        if sym not in PAGES:
            sys.exit(f"gen_timing: no Table 54 row page for {name}")
        rest = c[len(T54_RANGE):]
        if rest.startswith(NOVAL_RANGE):
            rest = ": defined here; the row gives no value (vendor datasheet)" + rest[len(NOVAL_RANGE):]
        return f"JESD232A.01 8.8 Table 54 row {sym} (p.{PAGES[sym]}){rest}"


def NT(x, g):
    """Table 54 note number: x for GDDR5X, g for GDDR5."""
    return f" note {x if X else g}"


def cite(table, page, sec=""):
    pp = f" (p.{page})" if page else ""
    return f"{SPEC_NAME} {sec} {table}{pp}".replace("  ", " ")


def T54(p):
    if X:
        return f"{SPEC_NAME} 8.8 Table 54 (pp.125-130)"
    return cite("Table 54", p, "8.2")
NOVAL = "defined here; Table 54 gives no value (vendor datasheet)"


def P(name, unit, mn=None, mx=None, src="defined", c="", rule="", group="", note=""):
    """One logical parameter. mn / mx: scalar, None, or {grade|density: value} (expanded to one row per key)."""
    if X:
        c = xcite(name, c)
    ds = mn if isinstance(mn, dict) else (mx if isinstance(mx, dict) else None)
    if ds is None:
        rows.append(dict(name=name, unit=unit, grade="*", density="*", min=mn, max=mx, src=src, cite=c, rule=rule, group=group, note=note))
        return
    for k in ds:
        g = k if k in GN else "*"
        d = k if k in DENS else "*"
        rows.append(dict(name=name, unit=unit, grade=g, density=d,
                         min=(mn[k] if isinstance(mn, dict) else mn), max=(mx[k] if isinstance(mx, dict) else mx),
                         src=src, cite=c, rule=rule, group=group, note=note))


def per_grade(f):
    return {g: f(g, t) for g, t in GR}


def per_dens(vals):
    return dict(zip(DENS, vals))


# ---------------------------------------------------------------------------------------------------------- clock
pg = 118
P("tCK", "ns", {g: t / 1000 for g, t in GR}, 20.0, "defined", T54(pg) + " (tCK row empty; max = 1/fCK(min) = 1/50 MHz, clause 7.20/7.14)", "tCK", "clock",
  "min = the speed bin's tCK; max 20 ns = fCK(min) 50 MHz, the one number printed for the clock (low frequency modes clause)")
P("tCH", "tCK", 0.45, 0.55, "defined", T54(pg) + " (tCH row empty)", "tCH", "clock", "defined here: 0.45 tCK min; Table 54 note 3 states the slew only")
P("tCL", "tCK", 0.45, 0.55, "defined", T54(pg) + " (tCL row empty)", "tCL", "clock", "defined here: 0.45 tCK min")
P("tWCK", "ns", {g: t / 2000 for g, t in GR}, None, "formula", T54(pg) + NT(13, 12) + " (the nominal WCK cycle time is 1/2 of the CK cycle time)", "info", "clock",
  "nominal WCK period = tCK / 2; WCK quality is not checked by the model (WCK edges define the data UI grid)")
P("tCMDS", "ns", 0.10, None, "defined", T54(pg) + " (tCMDS row empty)", "tCMDS", "ca", "setup of CS_n/RAS_n/CAS_n/WE_n/CKE_n before CK_t rising")
P("tCMDH", "ns", 0.10, None, "defined", T54(pg) + " (tCMDH row empty)", "tCMDH", "ca", "hold of the command pins after CK_t rising")
P("tAS", "ns", 0.08, None, "defined", T54(pg) + " (tAS row empty)", "tAS", "ca", "setup of the address pins before CK_t / CK_c rising (ABI enabled, Table 54 note 18)")
P("tAH", "ns", 0.08, None, "defined", T54(pg) + " (tAH row empty)", "tAH", "ca", "hold of the address pins after CK_t / CK_c rising")
P("tCMDPW", "ns", None, None, "defined", T54(pg) + " (design target," + NT(18, 17) + ")", "info", "ca", "pulse width: a design target the standard says is not tested")
P("tAPW", "ns", None, None, "defined", T54(pg) + " (design target," + NT(18, 17) + ")", "info", "ca", "pulse width: a design target the standard says is not tested")
# ---------------------------------------------------------------------------------------------------------- init
if X:
    P("tINIT1", "us", 200, None, "spec", cite("Table 12 row tINIT1", 44, "5.1"), "tINIT1", "init", "RESET_n initial low time after power-up")
    P("tINIT2", "us", 500, None, "spec", cite("Table 12 row tINIT2", 44, "5.1"), "tINIT2", "init", "time after RESET_n de-assertion before the first command (CKE_n low)")
    P("tINIT3", "tCK", 100, None, "spec", cite("Table 12 row tINIT3", 44, "5.1"), "tINIT3", "init", "stable CK clock cycles before issuing a valid command")
    P("tATS", "ns", 10, None, "spec", cite("Table 12 row tATS", 44, "5.1"), "tATS", "init", "CKE_n and EDC1/2 setup before RESET_n de-assertion")
    P("tATH", "ns", 10, None, "spec", cite("Table 12 row tATH", 44, "5.1"), "tATH", "init", "CKE_n and EDC1/2 hold after RESET_n de-assertion")
    P("tRES", "ns", 100, None, "spec", cite("Table 12 row tRES", 44, "5.1"), "tRES", "init", "RESET_n low time with stable power")
else:
    P("tINIT1", "us", 200, None, "spec", cite("Figure 3", 6, "3.1") + " steps 5-6 (wait a minimum of 200 us with RESET_n low)", "tINIT1", "init", "RESET_n low time at power-up")
    P("tINIT2", "us", 200, None, "spec", cite("Figure 3", 6, "3.1") + " step 10 (wait at least 200 us referenced from the beginning of tATS)", "tINIT2", "init", "time from the beginning of tATS to the first command")
    P("tINIT3", "tCK", None, None, "defined", cite("Figure 3", 6, "3.1") + " step 4 (stable clock; no count printed)", "info", "init", "GDDR5 prints no stable-clock cycle count")
    P("tATS", "ns", 10, None, "defined", T54(121) + " (tATS row empty); defined as the GDDR5X Table 12 value", "tATS", "init", "CKE_n and EDC1/2 setup before RESET_n de-assertion")
    P("tATH", "ns", 10, None, "defined", T54(121) + " (tATH row empty); defined as the GDDR5X Table 12 value", "tATH", "init", "CKE_n and EDC1/2 hold after RESET_n de-assertion")
    P("tRES", "ns", 100, None, "spec", cite("Figure 5", 8, "3.2") + " step 2 (hold RESET_n low for minimum 100 ns)", "tRES", "init", "RESET_n low time with stable power")
# ---------------------------------------------------------------------------------------------------------- row access
rp = 119
P("tRC", "ns", 40, None, "defined", T54(rp) + NOVAL, "tRC", "row", "ACTIVE to ACTIVE, same bank")
P("tRAS", "ns", 28, None, "defined", T54(rp) + NOVAL, "tRAS", "row", "ACTIVE to PRECHARGE")
P("tRASmax", "ns", None, "9*tREFI", "spec", T54(rp) + " (tRAS max = 9 * tREFI)", "tRAS_max", "row", "maximum row-open time; expands to 9 x tREFI of the density")
P("tRCDRD", "ns", 12, None, "defined", T54(rp) + NOVAL, "tRCDRD", "row", "ACTIVE to READ")
P("tRCDWR", "ns", 10, None, "defined", T54(rp) + NOVAL, "tRCDWR", "row", "ACTIVE to WRITE")
P("tRCDRTR", "ns", 12, None, "defined", T54(rp) + NOVAL, "tRCDRTR", "train", "ACTIVE to RDTR")
P("tRCDWTR", "ns", 10, None, "defined", T54(rp) + NOVAL, "tRCDWTR", "train", "ACTIVE to WRTR")
P("tRCDLTR", "ns", 12, None, "defined", T54(rp) + NOVAL, "tRCDLTR", "train", "ACTIVE to LDFF")
P("tREFTR", "ns", 30, None, "defined", T54(rp + 1) + NOVAL, "tREFTR", "train", "REFRESH to RDTR / WRTR / LDFF (training during refresh, MR5 A2 = 0)")
P("tRRDL", "ns", 6, None, "defined", T54(rp + 1) + NOVAL + " (same bank group, bank groups enabled)", "tRRDL", "row", "ACTIVE to ACTIVE, same bank group")
P("tRRDS", "ns", 5, None, "defined", T54(rp + 1) + NOVAL, "tRRDS", "row", "ACTIVE to ACTIVE, different bank group or bank groups disabled")
P("tFAW", "ns", 32, None, "defined", T54(rp + 1) + NOVAL + "; rounding: " + cite("clause", 67 if X else 0, "7.5") + " divide by tCK and round up", "tFAW", "row", "no more than 4 ACTIVE in a rolling window (defined here > 4 tRRDS so that the window is binding)")
P("t32AW", "ns", 256, None, "defined", T54(rp + 1) + NOVAL + "; clause 7.5: in general t32AW >= 8 * tFAW", "t32AW", "row", "no more than 32 ACTIVE in a rolling window")
P("tRTPL", "tCK", 3, None, "defined", T54(rp + 1) + NOVAL, "tRTPL", "row", "READ to PRECHARGE same bank, bank groups enabled")
P("tRTPS", "tCK", 2, None, "defined", T54(rp + 1) + NOVAL, "tRTPS", "row", "READ to PRECHARGE same bank, bank groups disabled")
P("tPPD", "ns", 2, None, "defined", T54(rp + 1) + NOVAL, "tPPD", "row", "PRECHARGE to PRECHARGE")
P("tRP", "ns", 12, None, "defined", T54(rp + 1) + NOVAL, "tRP", "row", "PRECHARGE period")
P("tWR", "ns", 12, None, "defined", T54(rp + 1) + NOVAL, "tWR", "row", "WRITE recovery")
P("tDAL", "ns", None, None, "formula", T54(rp + 1) + NT(42, 40) + " (tDAL = RU(tWR/tCK) + RU(tRP/tCK))", "tDAL", "row", "auto precharge write recovery + precharge")
# ---------------------------------------------------------------------------------------------------------- column
cp = 120
P("tCCDS", "tCK", 2, None, "spec", cite("Figure 9", 15, "4.3") + " (tCCDS = 2 tCK; the burst occupies two tCK)" if not X else cite("Figure 6 Example 1", 11, "3.5") + " (tCCDS = 2 tCK); Table 54 row tCCDS (p.127) notes 36, 44", "tCCDS", "col", "READ/WRITE to READ/WRITE, different bank group (or bank groups off); RDTR/WRTR gapless")
P("tCCDL4", "tCK", 4, None, "spec", cite("Table 9", 14, "4.3") + " and MR3 A10 = 0 (tCCDL = 4 tCK)" if not X else cite("Table 5 rows WRITE to WRITE and READ to READ", 10, "3.5") + " and 4.4 MR3 A11:A10 (p.32) (tCCDL = 4 tCK)", "tCCDL", "col", "same bank group, MR3 A11 = 1, A10 = 0")
P("tCCDL3", "tCK", 3, None, "spec", cite("Table 9", 14, "4.3") + " and MR3 A10 = 1 (tCCDL = 3 tCK, optional)" if not X else cite("Table 5 rows WRITE to WRITE and READ to READ", 10, "3.5") + " and 4.4 MR3 A11:A10 (p.32) (tCCDL = 3 tCK)", "tCCDL", "col", "same bank group, MR3 A11 = 1, A10 = 1")
P("tWTRL", "ns", 8, None, "defined", T54(cp) + NOVAL, "tWTRL", "col", "internal WRITE to READ, same bank group")
P("tWTRS", "ns", 4, None, "defined", T54(cp) + NOVAL, "tWTRS", "col", "internal WRITE to READ, different bank group / groups off")
P("tRTW", "ns", None, None, "defined", T54(cp) + NT(47, 44) + " (tRTW is not a device limit but the system bus turnaround)", "info", "col", "not a device limit: no rule")
P("tLTLTR", "tCK", 4, None, "spec", T54(cp) + " (tLTLTR min 4 tCK)", "tLTLTR", "train", "LDFF to LDFF")
ltl = "tLTLFTR" if X else "tLTL7TR"
P(ltl, "tCK", 8, None, "defined", T54(cp) + (" note (min is vendor specific and does not exceed 8 tCK)" if not X else " notes 45, 46 (the minimum is vendor specific and does not exceed 8 tCK; in DDR mode the parameter refers to LDFF7 instead of LDFF15)"), ltl, "train", "LDFF to the last burst position (15 QDR / 7 DDR) to the next LDFF")
P("tLTRTR", "tCK", 8, None, "defined", T54(cp) + NOVAL, "tLTRTR", "train", "LDFF to the last burst position to RDTR")
P("tRDTLT", "tCK", 8, None, "defined", T54(cp) + NOVAL, "tRDTLT", "train", "READ or RDTR to LDFF")
P("tWRTLT", "tCK", 8, None, "defined", T54(cp) + NOVAL, "tWRTLT", "train", "WRITE to LDFF")
P("tWTRTR", "tCK", 10, None, "defined", T54(cp) + NOVAL, "tWTRTR", "train", "WRTR to RDTR")
P("tWRWTR", "tCK", 4, None, "defined", T54(cp) + NOVAL, "tWRWTR", "train", "WRITE to WRTR")
# ---------------------------------------------------------------------------------------------------------- refresh / power
rf = 121
if X:
    trefi = {d: 1.9 for d in DENS}
else:
    trefi = per_dens([3.9, 3.9, 1.9, 1.9, 1.9])
P("tREFI", "us", None, trefi, "spec", cite("Table 7", 12, "4.1") + " (refresh period 3.9 us for 512 Mb / 1 Gb, 1.9 us for 2 Gb and above)" if not X else cite("Table 3 row Refresh period", 7, "3.4") + " (1.9 us)", "tREFI_postpone", "refresh", "average periodic refresh interval; at most 8 REFRESH can be postponed (maximum interval 9 x tREFI)")
P("tREF", "ms", None, 32, "spec", T54(rf), "info", "refresh", "refresh period of the array")
P("tREFIPB", "us", None, None, "formula", T54(rf) + " (tREFIPB = tREFI / 16)", "info", "refresh", "average interval of PER-BANK REFRESH commands")
P("tABREF", "ms", None, 1, "spec", (cite("clause", 0, "7.15") if not X else cite("paragraph on tABREF", 99, "7.11.2") + "; Table 54 row tABREF (p.128) note 52") + " (REFRESH at a minimum rate of tABREF = 1 ms for impedance updates)", "tABREF", "refresh", "maximum time without a REFRESH (REFAB) command once the device is operating")
rfc = per_dens([60, 65, 110, 120, 160]) if not X else per_dens([100, 120, 130, 150, 170])
P("tRFC", "ns", rfc, None, "defined", T54(rf) + NOVAL + " (scales with density, vendor specific)", "tRFC", "refresh", "REFRESH command period")
rfcpb = per_dens([30, 35, 55, 60, 80]) if not X else per_dens([50, 60, 65, 75, 85])
P("tRFCPB", "ns", rfcpb, None, "defined", T54(rf) + NOVAL, "tRFCPB", "refresh", "PER-BANK REFRESH command period")
P("tRREFD", "ns", 8, None, "defined", (cite("Table 30 rows PER-BANK REFRESH / ACTIVATE (other bank)", 101, "7.11.2") + "; Table 54 row tRREFD (p.127): " if X else cite("per-bank refresh command table", 0, "7.15")) + NOVAL, "tRREFD", "refresh", "REFPB to REFPB / ACTIVE of another bank")
P("tKO", "ns", 20, None, "defined", T54(rf) + NOVAL, "info", "refresh", "REFRESH to calibration update complete (only NOP in this window; covered by tRFC / tREFTR)")
P("tCKE", "tCK", 3, None, "defined", T54(rf - 1) + NOVAL, "tCKE", "power", "CKE_n minimum high and low pulse width")
P("tCKSRE", "tCK", 5, None, "defined", T54(rf - 1) + NOVAL, "tCKSRE", "power", "valid CK clocks after self refresh entry")
P("tCKSRX", "tCK", 5, None, "defined", T54(rf - 1) + NOVAL, "tCKSRX", "power", "valid CK clocks before self refresh exit")
P("tXS", "ns", None, None, "defined", T54(rf) + NOVAL + "; defined here as tRFC + 10 ns (time for WCK2CK training not included," + NT(50, 47) + ")", "tXS", "power", "exit self refresh to any command")
xpn = "tXP" if X else "tXPN"
P(xpn, "tCK", 8, None, "defined", T54(rf) + NOVAL, xpn, "power", "power-down exit to a valid command")
P("tCPDED", "tCK", 2, None, "spec", T54(rf) + " (tCPDED min 2 tCK)", "tCPDED", "power", "NOP commands required after power-down / self refresh entry")
P("tPD", "tCK", 3, None, "defined", T54(rf) + NOVAL + "; defined as tCKE", "tPD", "power", "minimum power-down entry to exit time")
P("tPDmax", "ns", None, "9*tREFI", "spec", T54(rf) + " (tPD max = 9 * tREFI)", "tPD_max", "power", "maximum power-down time (refresh requirement)")
P("tRDSRE", "tCK", None, None, "defined", T54(cp) + NT(48, 45) + " (read data incl. CRC must be clocked out)", "tRDSRE", "power", "READ to SELF REFRESH / POWER-DOWN entry; defined here as CL + CRCRL + 4")
P("tWRSRE", "tCK", None, None, "defined", T54(cp) + NT(49, 46) + " (write data written to the core, CRC clocked out)", "tWRSRE", "power", "WRITE to SELF REFRESH / POWER-DOWN entry; defined here as WL + CRCWL + 4 + RU(tWR)")
if X:
    P("tXHP", "ns", 10, None, "spec", "JESD232A.01 8.8 Table 54 (pp.125-130)", "tXHP", "power", "CKE_n low pulse width to exit hibernate self refresh")
    P("tXSH", "us", 500, None, "spec", "JESD232A.01 8.8 Table 54 (pp.125-130)", "tXSH", "power", "hibernate self refresh exit to self refresh exit")
# ---------------------------------------------------------------------------------------------------------- misc
P("tMRD", "tCK", 4, None, "defined", T54(rf) + NOVAL, "tMRD", "mode", "MODE REGISTER SET command period")
P("tLK", "tCK", 2000, None, "defined", T54(rf) + NOVAL, "tLK", "mode", "PLL/DLL enable (or reset) to lock")
P("tFLK", "tCK", 500, None, "defined", T54(rf) + NT(53, 49) + " (replaces tLK with PLL Fast Lock)", "tLK", "mode", "PLL/DLL lock with fast lock (MR7 A1)")
P("tDCC", "tCK", 2000, None, "defined", T54(rf) + " (tDCC row empty)", "info", "mode", "duty cycle corrector start-to-hold time; the DCC is recorded, not simulated")
P("tTSEN", "us", 10, None, "defined", (T54(rf) + " (tTSEN row empty)") if not X else (cite("paragraph", 22, "3.10") + " (the standard prints no timing parameter for the temperature sensor)"), "info", "mode", "temperature sensor enable delay (the readout is a constant in the model)")
P("tWRIDON", "ns", None, 10, "spec", T54(rf) + " (tWRIDON max 10 ns)", "output", "mode", "DQ driven with the Vendor ID / temperature code at most this long after the MRS")
P("tWRIDOFF", "ns", None, 10, "spec", T54(rf) + " (tWRIDOFF max 10 ns)", "output", "mode", "DQ in ODT state at most this long after the MRS that ends the INFO mode")
P("tADR", "ns", 0, 10, "defined", cite("Table 10" if not X else "Table 16 row tADR", 18 if not X else 50, "5.2" if not X else "6.2") + " (min 0, max vendor specific); max defined here", "output", "train", "address training: special READ to data out")
P("tADZ", "ns", None, 10, "defined", cite("Table 10" if not X else "Table 16 row tADZ", 18 if not X else 50, "5.2" if not X else "6.2") + " (vendor specific); defined here", "output", "train", "address training exit to DQ in ODT state")
P("tWCK2MRS", "tCK", 8, None, "defined", T54(rf - 2) + NOVAL, "tWCK2MRS", "train", "WCK stopped (WCK_t low, WCK_c high) at least this long before the MRS that enters WCK2CK training resets the WCK divide-by-2 circuits")
P("tMRSTWCK", "tCK", 8, None, "defined", T54(rf - 2) + NOVAL, "tMRSTWCK", "train", "MRS entering WCK2CK training to WCK restart (WCK stop method)")
P("tWCK2TR", "tCK", 8, None, "defined", T54(rf - 2) + NOVAL, "info", "train", "WCK start to WCK phase movement")
P("tWCK2CKSYNC", "ps", {g: t // 16 for g, t in GR}, None, "defined", T54(rf - 2) + NOVAL + NT(23, 22) + " (a fraction of tWCK2CK)", "tWCK2CKSYNC", "train", "maximum WCK/CK phase offset at WCK2CK training exit for the data synchronizers to lock (defined here: tCK/16)")
P("tWCK2CK", "ps", {g: t // 8 for g, t in GR}, None, "defined", T54(rf - 2) + NOVAL + NT(24, 23), "tWCK2CK", "train", "maximum WCK/CK phase offset from the ideal alignment for stable operation (defined here: tCK/8)")
P("tWCK2CKPIN", "ps", {g: 0 for g, _ in GR}, {g: 0 for g, _ in GR}, "defined", T54(rf - 2) + NOVAL + NT(22, 21) + " (zero offset for ideal alignment; a range in a vendor datasheet)", "info", "train", "defined here: 0 (the ideal alignment is WCK/2 rising edge on CK rising edge)")
P("tWCK2DQI", "ps", {g: 0 for g, _ in GR}, {g: 0 for g, _ in GR}, "defined", T54(rf - 2) + NOVAL, "info", "data", "WCK to DQ/DBI_n offset of write data; defined here: 0 (the DQ eye centre sits on the WCK crossing)")
P("tWCK2DQO", "ps", {g: 0 for g, _ in GR}, {g: 0 for g, _ in GR}, "defined", T54(rf - 2) + NOVAL, "output", "data", "WCK to DQ/DBI_n/EDC offset of read data; defined here: 0 (outputs change at the WCK crossing)")
P("tDIVW", "ps", {g: (t // UIDIV) // 2 for g, t in GR}, None, "defined", T54(rf - 2) + " (tDIVW row empty); clause 7.7", "tDIVW", "data", "data input valid window around the WCK crossing (defined here: UI / 2, setup = hold = UI / 4)")
if X:
    # QDR only: the quarter-phase WCK of the simulation pins wck01_q / wck23_q must sit one quarter of the WCK period (tCK / 8) after WCK_t / WCK_c (clause 3.3: four equally spaced edges per WCK cycle)
    P("tWCKQ", "ps", None, {g: (t // UIDIV) // 8 for g, t in GR}, "defined", "JESD232A.01 3.3 (p.4) and Figure 1 (p.5)" + " (the standard gives no tolerance for the equal spacing of the four WCK edges)", "tWCKQ", "data",
      "maximum error of the quarter-phase WCK edge against tCK / 8 after the same-direction WCK_t edge (defined here: UI / 8, smaller than the data valid window of UI / 4 so that a quarter phase outside it is a rule of its own); a simulation-device tolerance")
P("tDIPW", "ps", None, None, "defined", T54(rf - 2) + (" (design target)" if not X else " (design target, note 30)"), "info", "data", "input pulse width")
P("tDQDQI", "ps", None, None, "defined", T54(rf - 2) + NT(32, 31), "info", "data", "DQ skew within a double byte (not modelled: per-pin skew is the board's)")
P("tDQDQO", "ps", None, None, "defined", T54(rf - 2) + NT(33, 32), "output", "data", "DQ skew within a double byte (the model drives with 0)")
for nm, nt in (("fCK", "CK clock frequency: min 50 MHz, tCK row"), ("fCKBG", "bank groups disabled below this frequency (vendor)"), ("fCKPIN", "WCK2CK at pins (vendor)"), ("fCKRDQS", "RDQS mode (vendor)"), ("fCKLF", "low frequency mode (vendor)"), ("fCKLP1", "LP1 (vendor)")):
    P(nm, "MHz", 50 if nm == "fCK" else None, None, "spec" if nm == "fCK" else "defined", T54(rf - 3) + " (" + nt + ")", "info", "clock", nt)

# ---------------------------------------------------------------------------------------------------------- emit
def fmt(x):
    if x is None:
        return None
    if isinstance(x, str):
        return json.dumps(x)
    if isinstance(x, bool):
        return "true" if x else "false"
    return repr(x)


def to_ps(unit, v):
    if v is None or isinstance(v, str):
        return v
    return {"ns": 1000, "us": 1_000_000, "ms": 1_000_000_000, "ps": 1}.get(unit, 1) * v


def toml():
    o = [f"# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.",
         f"# GENERATED by tools/gddr5/gen_timing.py {FAM}; do not edit. {'GDDR5X' if X else 'GDDR5'} ({SPEC_NAME}) AC / initialization / training timing parameters.",
         f"# `src`: spec = a value printed in {SPEC_NAME}; formula = computed by a rule the standard prints; defined = DEFINED HERE ({SPEC_NAME} Table 54 leaves MIN/MAX",
         "# blank for nearly every row: vendor datasheets own the numbers). grade / density = \"*\" applies to every grade / density.",
         "# Units: the unit printed in the standard (ns / us / ms / tCK / ps); `ps` columns give the same value in picoseconds for time units.",
         "# `rule` is the model's classification: a named checker rule, `output` (produced by the model), `info` (not checked), see crates/*/src/rules.rs.", ""]
    o.append("[grades]  # DEFINED HERE: speed bin -> tCK in ps")
    for g, t in GR:
        o.append(f"{g} = {t}")
    o.append("")
    for r in rows:
        o.append("[[param]]")
        o.append(f"name = {json.dumps(r['name'])}")
        o.append(f"group = {json.dumps(r['group'])}")
        o.append(f"unit = {json.dumps(r['unit'])}")
        o.append(f"grade = {json.dumps(r['grade'])}")
        o.append(f"density = {json.dumps(r['density'])}")
        for k in ("min", "max"):
            if r[k] is not None:
                o.append(f"{k} = {fmt(r[k])}")
                p = to_ps(r["unit"], r[k])
                if r["unit"] in ("ns", "us", "ms"):
                    o.append(f"{k}_ps = {fmt(p)}")
        o.append(f"src = {json.dumps(r['src'])}")
        o.append(f"cite = {json.dumps(r['cite'])}")
        o.append(f"rule = {json.dumps(r['rule'])}")
        o.append(f"note = {json.dumps(r['note'])}")
        o.append("")
    return "\n".join(o)


def speed_bins():
    o = ["# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.",
         f"# GENERATED by tools/gddr5/gen_timing.py {FAM}; do not edit.",
         f"# Speed bins are DEFINED HERE: {SPEC_NAME} defines no speed bins (clause 1: AC timings were not standardized). A bin is a tCK (ps).",
         "# data rate per pin = 8 / tCK in QDR mode, 4 / tCK in DDR mode (GDDR5X) and 4 / tCK (GDDR5); WCK = 2 x CK (Table 1 / clause 2.4);",
         "# UI = tCK / 8 (QDR) or tCK / 4 (DDR); burst = 2 tCK in every mode (BL16 QDR, BL8 DDR, BL8 GDDR5).", ""]
    for g, t in GR:
        o.append("[[bin]]")
        o.append(f"name = {json.dumps(g)}")
        o.append(f"tck_ps = {t}")
        o.append(f"wck_ps = {t // 2}")
        if X:
            o.append(f"ui_qdr_ps = {t // 8}")
            o.append(f"ui_ddr_ps = {t // 4}")
            o.append(f"data_rate_qdr_mbps = {round(8e6 / t)}")
            o.append(f"data_rate_ddr_mbps = {round(4e6 / t)}")
        else:
            o.append(f"ui_ps = {t // 4}")
            o.append(f"data_rate_mbps = {round(4e6 / t)}")
        o.append("src = \"defined\"")
        o.append("")
    return "\n".join(o)


def rust():
    o = ["// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.",
         f"// GENERATED by tools/gddr5/gen_timing.py {FAM}; do not edit. Timing parameters of {SPEC_NAME} Table 54 (see docs/ref/{FAM}/timing.toml).",
         "use crate::spec::{Entry, Param, Src};", "",
         "/// Speed bins DEFINED HERE: (name, tCK in ps).",
         "pub const GRADES: [(&str, i64); 5] = [" + ", ".join(f'("{g}", {t})' for g, t in GR) + "];",
         "/// Densities (the second axis of the table).",
         "pub const DENSITIES: [&str; 5] = [" + ", ".join(json.dumps(d) for d in DENS) + "];", "",
         "pub static PARAMS: &[Param] = &["]
    names = []
    for r in rows:
        if r["name"] not in names:
            names.append(r["name"])
    for n in names:
        rs = [r for r in rows if r["name"] == n]
        r0 = rs[0]
        src = {"spec": "Src::Spec", "formula": "Src::Formula", "defined": "Src::Defined"}[r0["src"]]
        o.append(f"    Param {{ name: {json.dumps(n)}, unit: {json.dumps(r0['unit'])}, src: {src}, rule: {json.dumps(r0['rule'])}, cite: {json.dumps(r0['cite'])}, entries: &[")
        for r in rs:
            g = GN.index(r["grade"]) if r["grade"] in GN else -1
            d = DENS.index(r["density"]) if r["density"] in DENS else -1

            def cv(v):
                if v is None:
                    return "None"
                if isinstance(v, str):
                    return "None"
                # store in ps for time units, in nCK for tCK, in millionths of tCK for tCH / tCL (unit tCK with fraction)
                if r["unit"] == "tCK":
                    return f"Some({round(v * 1_000_000)})"  # millionths of a clock
                return f"Some({int(round(to_ps(r['unit'], v)))})"
            ex = ""
            if isinstance(r["max"], str):
                ex = f", max_expr: Some({json.dumps(r['max'])})"
            o.append(f"        Entry {{ grade: {g}, dens: {d}, min: {cv(r['min'])}, max: {cv(r['max'])}{ex if ex else ', max_expr: None'} }},")
        o.append("    ] },")
    o.append("];")
    return "\n".join(o) + "\n"


with open(f"{ROOT}/docs/ref/{FAM}/timing.toml", "w") as f:
    f.write(toml())
with open(f"{ROOT}/docs/ref/{FAM}/speed_bins.toml", "w") as f:
    f.write(speed_bins())
with open(f"{ROOT}/crates/{FAM}/src/generated.rs", "w") as f:
    f.write(rust())
print(f"{FAM}: {len(rows)} rows, {len({r['name'] for r in rows})} parameters; src counts:",
      {s: len([r for r in rows if r['src'] == s]) for s in ('spec', 'formula', 'defined')})
