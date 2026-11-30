#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generate docs/ref/gddr4/timing.toml: every timing parameter of JEDEC 3.11.5.8 R16.01 (GDDR4 SGRAM) resolved per speed bin.

Usage:
    python3 tools/gddr4/gen_timing.py            # rewrite docs/ref/gddr4/timing.toml
    python3 tools/gddr4/gen_timing.py --check    # exit 1 if the committed file differs from a fresh generation

WHERE THE NUMBERS COME FROM.  The standard's AC timing table (Table 21, section 9.2) lists the parameters but leaves almost
every min/max cell BLANK: GDDR4 speed bins and AC values are vendor specific (section 1: "Some aspects of the GDDR4 standard such as
AC timings ... were not standardized"). Each parameter row below therefore has a `kind`:

  spec      the number is printed in the standard (clause cited in `src`)
  formula   the standard gives the rule or formula (clause cited), the number follows from it
  defined   the standard names the parameter but gives no value: the value is DEFINED HERE (representative of vendor GDDR4 datasheets,
            chosen only so that the model has a complete, internally consistent bin). Marked `kind = "defined"`; changing it is a
            one-line change in this file and a regeneration.
  produced  a device OUTPUT characteristic: the model produces it (nominal zero skew unless a parameter says otherwise)
  note      not a checked rule (no value in the standard and no behaviour to check); recorded with the reason

ROUNDING.  Section 6.6 ("dividing tFAW (ns) by tCK (ns) and rounding up to the next integer value"), 4.1.4 (WR >= RU{tWR/tCK}) and 4.3.1
(RAS >= RU{tRAS/tCK}) define the conversion: nCK = ceil(parameter / tCK) with no correction term (unlike DDR4 13.5). All in integer ps.
"""
import os
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
OUT = os.path.join(ROOT, "docs", "ref", "gddr4", "timing.toml")

# ---- speed bins (DEFINED HERE: the standard has no speed bins; section 9.2 Table 21 only fixes tCK(DLL on) max = 2.0 ns) ----------
# name, data rate (Mbps/pin), tCK min ps
BINS = [
    ("GDDR4-2000", 2000, 1000),
    ("GDDR4-2400", 2400, 833),
    ("GDDR4-2800", 2800, 714),
    ("GDDR4-3200", 3200, 625),
]
TAA_PS = 13000  # defined here: CL(min) = max(7, RU(tAA / tCK)); standard CL range 7..22 (4.1.2)

# unit codes: ps, tck (value in thousandths of tCK), nck
# (id, name, kind, unit, min, max, src, note)  min/max None = no limit
P = []


def add(i, name, kind, unit, mn, mx, src, note=""):
    P.append(dict(id=i, name=name, kind=kind, unit=unit, min=mn, max=mx, src=src, note=note))


T21 = "3.11.5.8 R16.01 s9.2 Table 21"
# ---- clock ---------------------------------------------------------------------------------------------------------------------
add("tCK_on", "tCK (DLL on)", "spec", "ps", "bin", 2000, f"{T21} (tCK DLL on, max 2.0 ns), note 9 (500 MHz minimum); min per speed bin = defined here",
    "max = 2000 ps is the standard's number; the minimum is the bin's tCK")
add("tCK_off", "tCK (DLL off)", "spec", "ps", 6000, 20000, f"{T21} (tCK DLL off 6.0 .. 20.0 ns), note 10")
add("tJIT", "clock jitter allowance", "spec", "ps", None, 90, f"{T21} note 32 (clock allowed up to +-90 ps of jitter)", "applied to the tCK range check")
add("tCH", "tCK high-level width", "defined", "tck", 400, None, f"{T21} (tCH, tCK units, no value printed), note 30", "")
add("tCL", "tCK low-level width", "defined", "tck", 400, None, f"{T21} (tCL, tCK units, no value printed), note 30", "")
# ---- bank / command timings ----------------------------------------------------------------------------------------------------
add("tRCDRD", "ACTIVE to READ delay", "defined", "ps", 12000, None, f"{T21} (tRCDRD, ns, no value printed); 6.4", "")
add("tRCDWR", "ACTIVE to WRITE delay", "defined", "ps", 9000, None, f"{T21} (tRCDWR, ns, no value printed); 6.4", "")
add("tRP", "PRECHARGE command period", "defined", "ps", 12000, None, f"{T21} (tRP); 6.10", "")
add("tRAS", "ACTIVE to PRECHARGE", "defined", "ps", 28000, None, f"{T21} (tRAS), note 34; 4.3.1 (EMR2 RAS)", "")
add("tRC", "ACTIVE to ACTIVE, same bank", "defined", "ps", 42000, None, f"{T21} (tRC); 6.4", "tRAS + tRP + 2 ns")
add("tRRD", "ACTIVE to ACTIVE, different banks", "defined", "ps", 7000, None, f"{T21} (tRRD); 6.4 Figure 9", "")
add("tFAW", "four activate window", "defined", "ps", 32000, None, f"{T21} (tFAW); 6.6 (no more than 4 banks in a rolling tFAW; eight-bank devices)", "")
add("tCCD", "column to column", "spec", "nck", 4, None, "6.7 and 6.9 (a new READ/WRITE at least 4 cycles after the first); Table 10 (BL/2)", "BL = 8 fixed: 4 clocks")
add("tRTP", "READ to PRECHARGE", "spec", "nck", 4, None, "6.7 (a PRECHARGE has the same restriction as a new READ: 4 cycles after the READ); Table 9 note 3a", "")
add("tWR", "WRITE recovery", "defined", "ps", 10000, None, f"{T21} (tWR); 4.1.4 (programmed WR >= RU{{tWR/tCK}})", "")
add("tWTR", "internal WRITE to READ", "spec", "nck", 5, None, f"{T21} (tWTR, tCK); Figure 18 notes 3 and 7 (a 5-clock WRITE to READ turnaround; counted from the first CK edge after the last data); Table 10", "")
add("tDAL", "auto precharge write recovery + precharge", "formula", "nck", "WR+RU(tRP)", None, f"{T21} (tDAL: 'Auto precharge write recovery + precharge time', tCK); 6.11, Table 9 note 3a", "programmed WR + RU(tRP/tCK)")
add("tMRD", "MODE REGISTER SET command period", "defined", "nck", 4, None, f"{T21} (tMRD, tCK); 6.3; 4.1", "")
add("tRFC", "AUTO REFRESH command period", "defined", "ps", 70000, None, f"{T21} (tRFC); Table 8 note 5", "")
add("tREFC", "REFRESH to REFRESH command interval (max)", "defined", "trefi", None, 9, f"{T21} (tREFC, us); 6.12; Table 4 (tREFI)", "9 x tREFI (average periodic interval tREFI with up to 8 refreshes postponed)")
add("tXSNR", "exit self refresh to non-READ command", "defined", "ps", 80000, None, f"{T21} (tXSNR, tCK); 6.13 Figure 22", "tRFC + 10 ns")
add("tXSRD", "exit self refresh to READ command", "defined", "nck", 200, None, f"{T21} (tXSRD, tCK); 6.13 (DLL lock and driver recalibration)", "")
add("tCKE", "CKE# minimum pulse width", "defined", "nck", 3, None, f"{T21} (tCKE, tCK); 6.14 Figures 22 and 23 note 1-2", "")
add("tPDIX", "exit power-down to valid command", "defined", "nck", 4, None, f"{T21} (tPDIX, tCK; tPDEX in 6.14); 6.14", "")
add("tDL", "DLL enable / reset to READ command", "defined", "ps", 500000, None, f"{T21} (tDL, ns); 4.2.4; 6.8; 7.3.2 Steps 6a-6b", "")
add("tSRE_NOP", "NOP commands after SELF REFRESH / POWER DOWN entry", "note", "nck", 2, None, "6.13 Figure 22 note 3; 6.14 Figure 23 note 2 (two more NOPs after the entry command)", "subsumed by tCKE (CKE# must stay high at least 3 clocks, defined here), which is checked")
add("tCMD", "command cycles", "spec", "nck", 2, None, "5.1 (a command takes two consecutive rising edges; only NOP may be registered in the second)", "")
# ---- data timings ---------------------------------------------------------------------------------------------------------------
add("tWL", "write latency, small values (WL <= 2)", "spec", "ps", 2000, None, f"{T21} note 41 (can never be less than 2 ns for WL of 1 and 2 clocks)", "WL x tCK >= 2 ns")
add("tWL_big", "write latency, large values (WL >= 6)", "spec", "ps", 5000, None, f"{T21} note 41 (input receivers turn on at the WRITE command: never less than 5 ns)", "WL x tCK >= 5 ns for WL 6 and 7 (the standard names 'larger values (..., 6, 7)'; the threshold below 6 is vendor specific)")
add("tDQSS", "WRITE command to first WDQS latching edge", "spec", "tck", -250, 250, "6.9 (first valid WDQS edge at the write latency +-0.25 CK); " + T21 + " (tDQSS)", "window around the nominal edge")
add("tWPRE", "write preamble", "spec", "tck", 1000, 5000, "4.2.3 (programmed 1-5 tCK, EMR A6:A4); " + T21 + " (tWPRE)", "")
add("tWPST", "write postamble", "defined", "tck", 500, None, f"{T21} (tWPST); 6.9 (the controller must drive the postamble high)", "the rising edge after the last data edge: 0.5 tCK +-0.25 tCK")
add("tDQSH", "WDQS high-level width", "defined", "tck", 400, None, f"{T21} (tDQSH); Figure 17", "")
add("tDQSL", "WDQS low-level width", "defined", "tck", 400, None, f"{T21} (tDQSL); Figure 17", "")
add("tDSS", "WDQS falling edge to CK rising edge (setup)", "defined", "tck", 200, None, f"{T21} (tDSS, printed 'RDQS falling edge to CK setup time')", "applied to the write strobe (the printed RDQS is read as WDQS: RDQS is a device output)")
add("tDSH", "WDQS falling edge hold from CK rising edge", "defined", "tck", 200, None, f"{T21} (tDSH)", "")
add("tDS", "DQ and DM input setup to WDQS edge", "defined", "ps", 90, None, f"{T21} (tDS); Figure 17", "")
add("tDH", "DQ and DM input hold from WDQS edge", "defined", "ps", 90, None, f"{T21} (tDH); Figure 17", "")
add("tWPRES", "write preamble setup time", "note", "ps", None, None, f"{T21} (tWPRES, notes 20, 35)", "the maximum is 'not a device limit' (note 20); no minimum is printed: not checked")
add("tIS", "address and control input setup", "defined", "ps", 100, None, f"{T21} (tIS), note 17", "")
add("tIH", "address and control input hold", "defined", "ps", 100, None, f"{T21} (tIH), note 17", "")
add("tIPW", "address and control input pulse width", "defined", "ps", 300, None, f"{T21} (tIPW), note 42", "")
add("tATS", "active termination setup (CKE# and A0 before RESET high)", "defined", "ps", 10000, None, f"{T21} (tATS); 3 step 7 and Figure 2", "")
add("tATH", "active termination hold (CKE# and A0 after RESET high)", "defined", "ps", 10000, None, f"{T21} (tATH, printed 'setup time' twice); 3 step 7 and Figure 2", "")
add("tRPRE", "read preamble", "spec", "tck", 1000, 5000, "4.2.3; 6.7 (programmed 1-5 tCK, EMR A6:A4); " + T21 + " (tRPRE)", "produced by the device")
add("tRPST", "read postamble", "defined", "tck", 500, 500, f"{T21} (tRPST); 6.7 (a half cycle low with the last data, then a half cycle high)", "produced by the device")
add("tWRIDON", "Vendor ID on", "spec", "ps", 0, 30000, f"{T21} (tWRIDON 0 .. 30 ns); 12.1", "produced by the device")
add("tWRIDOFF", "Vendor ID off", "spec", "ps", 0, 30000, f"{T21} (tWRIDOFF 0 .. 30 ns); 12.1", "produced by the device")
add("tPD", "PERR# delay", "defined", "nck", 1, 1, "12.2.1 (PERR# low 'tPD later', vendor specific)", "produced by the device")
add("tAC_off", "access time, DLL off", "defined", "ps", 5000, 5000, f"{T21} (tAC(DLL off)); 6.8 (data fires tAC(DLL off) after the clock edge before the programmed CL)", "produced by the device")
for n, d in (("tAC", "access window of RDQS from CK"), ("tDQSCK", "RDQS output access time from CK"), ("tDQSQ", "RDQS-DQ skew"),
             ("tQH", "DQ/RDQS output hold from RDQS"), ("tQHS", "data hold skew factor"), ("tHP", "half strobe period"),
             ("tHZ", "DQ and RDQS high-impedance time"), ("tLZ", "DQ and RDQS low-impedance time")):
    add(n, d, "produced", "ps", 0, 0, f"{T21} ({n}); 6.7 Figures 12-13", "no value printed; the model drives every output at the CK edge (nominal zero skew); the shell adds skew with delays (gen_shell.py)")
# ---- spec-printed refresh / scan / power-up numbers ------------------------------------------------------------------------------
add("tREFI_4K", "average refresh interval, 4K rows (256 Mb; 512 Mb and 1 Gb options per Table 4)", "spec", "ps", 7800000, None, "5.1 Table 4 (Refresh 4K / 32 ms, 7.8 us)", "")
add("tREFI_8K", "average refresh interval, 8K rows", "spec", "ps", 3900000, None, "5.1 Table 4 (8K / 32 ms, 3.9 us)", "")
add("tREFI_16K", "average refresh interval, 16K rows", "spec", "ps", 1950000, None, "5.1 Table 4 (16K / 32 ms, 1.9 us; printed 1.9 us)", "")
add("tRET", "refresh period of the whole array", "spec", "ps", 32000000000, None, "5.1 Table 4 (4K, 8K, 16K refresh per 32 ms)", "informational")
add("tPWR_RESET", "RESET low at power-up", "spec", "ps", 200000000, None, "3 step 6 (wait a minimum of 200 us)", "")
add("tPWR_CKE", "wait after RESET high, from the start of tATS", "spec", "ps", 200000000, None, "3 step 9 (at least 200 us referenced from the beginning of tATS)", "")
add("tZQCAL", "output driver calibration after the clock is stable", "spec", "nck", 350, None, "8.1 (350 cycles after the clock is applied and stable; fewer cycles do not violate, optimal impedance is not guaranteed)", "informational, not a hard rule")
add("tSCK", "scan clock cycle time", "spec", "ps", 40000, None, "12.3.1 Table 36", "")
add("tSES", "scan enable setup", "spec", "ps", 20000, None, "12.3.1 Table 36 note 2", "")
add("tSEH", "scan enable hold", "spec", "ps", 20000, None, "12.3.1 Table 36", "")
add("tSCS", "scan command setup (SSH, SOE#, SOUT)", "spec", "ps", 14000, None, "12.3.1 Table 36", "")
add("tSCH", "scan command hold (SSH, SOE#, SOUT)", "spec", "ps", 14000, None, "12.3.1 Table 36", "")
add("tSDS", "scan capture setup", "spec", "ps", 10000, None, "12.3.1 Table 36", "")
add("tSDH", "scan capture hold", "spec", "ps", 10000, None, "12.3.1 Table 36", "")
add("tSAC", "scan clock to valid scan output", "spec", "ps", None, 6000, "12.3.1 Table 36", "produced by the device")
add("tSOH", "scan clock to scan output hold", "spec", "ps", 1500, None, "12.3.1 Table 36", "produced by the device")


def ru(a, b):
    return -(-a // b)


def fmt(v):
    return "nil" if v is None else str(v)


def render():
    L = []
    w = L.append
    w("# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC 3.11.5.8 R16.01 for internal use; the specification itself is not reproduced.")
    w("# GENERATED by tools/gddr4/gen_timing.py. Do not edit; edit the script and regenerate (--check verifies).")
    w("#")
    w("# Every timing parameter of the GDDR4 SGRAM standard, resolved per speed bin. `kind` says where each number comes from:")
    w("#   spec     printed in the standard      formula  follows from a formula/rule the standard states")
    w("#   defined  the standard gives NO value: defined here (see tools/gddr4/gen_timing.py and docs/ref/gddr4/README.md)")
    w("#   produced a device output the model produces   note  recorded, not checked (reason in `note`)")
    w("# Units: ps; tck = thousandths of tCK (a fraction of the clock period); nck = clocks; trefi = multiples of tREFI.")
    w("# `nck_at_tckmin` = ceil(value / tCK of the bin) (section 6.6 rounding: divide and round up); the device model resolves at the actual tCK.")
    w("")
    w("[meta]")
    w('source = "JEDEC Standard No. 21-C, 3.11.5.8, Release 16.01 (GDDR4 SGRAM), section 9.2 Table 21 and the clauses cited per row"')
    w('rounding = "nCK = ceil(parameter_ps / tCK_ps) (3.11.5.8 6.6, 4.1.4, 4.3.1); no correction term"')
    w(f"taa_ps = {TAA_PS}")
    w('cl_rule = "CL(min) = max(7, ceil(tAA / tCK)); CL 7..22 (4.1.2)"')
    w("")
    for n, rate, tck in BINS:
        w("[[bin]]")
        w(f'name = "{n}"')
        w(f"rate_mbps = {rate}")
        w(f"tck_min_ps = {tck}")
        w(f"tck_max_dll_on_ps = 2000")
        w(f"cl_min = {max(7, ru(TAA_PS, tck))}")
        w("")
    for p in P:
        w("[[param]]")
        w(f'id = "{p["id"]}"')
        w(f'name = "{p["name"]}"')
        w(f'kind = "{p["kind"]}"')
        w(f'unit = "{p["unit"]}"')
        mn, mx = p["min"], p["max"]
        if isinstance(mn, str):
            w(f'min_expr = "{mn}"')
        elif mn is not None:
            w(f"min = {mn}")
        if mx is not None:
            w(f"max = {mx}")
        w(f'src = "{p["src"]}"')
        if p["note"]:
            w(f'note = "{p["note"]}"')
        w("")
    w("# ---- resolved per bin (at the bin's tCK minimum) ----")
    for n, rate, tck in BINS:
        for p in P:
            mn, mx = p["min"], p["max"]
            if p["kind"] in ("produced", "note"):
                continue
            row = {}
            for side, v in (("min", mn), ("max", mx)):
                if v is None:
                    continue
                if isinstance(v, str):
                    continue
                if p["unit"] == "ps":
                    row[side + "_ps"] = v
                    row[side + "_nck"] = ru(v, tck)
                elif p["unit"] == "tck":
                    row[side + "_ps"] = ru(v * tck, 1000) if v >= 0 else -ru(-v * tck, 1000)
                    row[side + "_nck"] = ru(v * tck, 1000 * tck) if v >= 0 else -(-v * tck // (1000 * tck))
                elif p["unit"] == "nck":
                    row[side + "_nck"] = v
                    row[side + "_ps"] = v * tck
                elif p["unit"] == "trefi":
                    row[side + "_trefi"] = v
            if p["id"] == "tCK_on":
                row = {"min_ps": tck, "max_ps": 2000, "min_nck": 1, "max_nck": 1}
            if p["id"] == "tDAL":
                row = {"min_expr": "WR+RU(tRP)", "trp_nck": ru(12000, tck)}
            if not row:
                continue
            w("[[resolved]]")
            w(f'bin = "{n}"')
            w(f'id = "{p["id"]}"')
            w(f'kind = "{p["kind"]}"')
            for k in sorted(row):
                w(f"{k} = {row[k]!r}".replace("'", '"'))
            w("")
    return "\n".join(L) + "\n"


def main():
    text = render()
    if "--check" in sys.argv:
        cur = open(OUT).read() if os.path.exists(OUT) else ""
        if cur != text:
            print("docs/ref/gddr4/timing.toml is out of date: run tools/gddr4/gen_timing.py")
            sys.exit(1)
        print("timing.toml up to date")
        return
    os.makedirs(os.path.dirname(OUT), exist_ok=True)
    open(OUT, "w").write(text)
    print(f"wrote {OUT}: {len(P)} parameters, {len(BINS)} bins")


if __name__ == "__main__":
    main()
