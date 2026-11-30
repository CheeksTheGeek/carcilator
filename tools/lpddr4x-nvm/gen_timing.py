#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generate docs/ref/lpddr4x-nvm/timing.toml (JESD326-4A timing parameters, transcribed inline; the specification itself is not reproduced).

Usage: python3 -I tools/lpddr4x-nvm/gen_timing.py docs/ref/lpddr4x-nvm/timing.toml

One [[param]] per (name, data-rate column, read-protocol variant). Value forms of `min` / `max`:
  { value = N }                         number in the row's unit
  { rule = "max", nck = A, ns = B }      max(A nCK, B ns): BOTH arms must elapse (Table 95 note 1)
  { rule = "max", nck = A, msv = "X" }   max(MSV_X, A nCK); X = tRCD | tRC | tSPR (READ-ID bytes 8, 10, 11, Table 135)
  { expr = "..." }                       a symbolic cell, mapped to a typed formula by tools/lpddr4x-nvm/gen_tables.py
  { pct = N }                            N percent of tCK (SPI tCKL/tCKH)
"""
import json
import sys

OUT = sys.argv[1]
RATES = [533, 1066, 1600, 2133, 2667, 3200, 3733, 4266]
# tCK(avg) minimum (ps): 1600 / 3200 / 4266 are the JESD209-4E Table 218 values (1.25, 0.625, 0.468 ns); the other columns are defined here
# as the clock of the data rate rounded UP to a whole picosecond (3750 = 1/266.67 MHz exactly).
TCK_MIN_PS = {533: 3750, 1066: 1875, 1600: 1250, 2133: 938, 2667: 750, 3200: 625, 3733: 536, 4266: 468}
RL_CODE = {533: 0, 1066: 1, 1600: 2, 2133: 3, 2667: 4, 3200: 5, 3733: 6, 4266: 7}
RL_VAL = {533: 6, 1066: 12, 1600: 16, 2133: 22, 2667: 28, 3200: 32, 3733: 36, 4266: 40}

S = "JESD326-4A"
PAGES = {5: 15, 6: 16, 8: 17, 53: 41, 58: 50, 59: 51, 60: 51, 65: 69, 67: 70, 68: 71, 69: 77, 72: 84, 75: 89, 76: 89, 80: 98, 83: 100, 86: 101,
         94: 107, 95: 112, 133: 151, 144: 170}

rows = []


def v(x):
    return {"value": x}


def mx(nck, ns):
    return {"rule": "max", "nck": nck, "ns": ns}


def msv(nck, name):
    return {"rule": "max", "nck": nck, "msv": name}


def ex(s):
    return {"expr": s}


def pct(x):
    return {"pct": x}


def fmt(x):
    if isinstance(x, bool):
        return "true" if x else "false"
    if isinstance(x, (int, float)):
        return repr(x)
    if isinstance(x, str):
        return json.dumps(x)
    if isinstance(x, list):
        return "[" + ", ".join(fmt(i) for i in x) + "]"
    if isinstance(x, dict):
        return "{ " + ", ".join(f"{k} = {fmt(i)}" for k, i in x.items()) + " }"
    raise TypeError(x)


def P(name, group, unit, mn=None, mxv=None, table=None, src=None, variant="", notes=(), desc=None, rates=RATES, **extra):
    for r in rates:
        d = {"name": name}
        if desc:
            d["desc"] = desc
        d["group"] = group
        d["rate"] = r
        if variant:
            d["variant"] = variant
        if mn is not None:
            d["min"] = mn
        if mxv is not None:
            d["max"] = mxv
        d["unit"] = unit
        if notes:
            d["notes"] = list(notes)
        d.update(extra)
        d["src"] = src if src else f"{S} Table {table} (p.{PAGES[table]})"
        rows.append(d)


# ---- core (Table 53) ---------------------------------------------------------------------------------------------------------------
P("tXP", "core", "ns", mx(5, 7.5), table=53, desc="exit power-down to next valid command")
for var, nck in (("legacy", 8), ("modified", 8), ("modified_pre", 10)):
    P("tRC", "core", "ns", msv(nck, "tRC"), table=53, variant=var, notes=[3], desc="ACTIVATE to ACTIVATE, same bank (first edge of ACT-1 to first edge of ACT-1)")
for var in ("legacy", "modified", "modified_pre"):
    P("tCCD", "core", "tCK(avg)", ex("BL/2"), table=53, variant=var)
P("tRCD", "core", "tCK(avg)", v(4), table=53, variant="legacy", desc="ACT-1 to RD-1")
for var in ("modified", "modified_pre"):
    P("tRCD", "core", "ns", msv(4, "tRCD"), table=53, variant=var, notes=[1], desc="ACT-1 to RD-1")
for var, n in (("legacy", 4), ("modified", 4), ("modified_pre", 6)):
    P("tRRD", "core", "tCK(avg)", v(n), table=53, variant=var, notes=[2], desc="ACT-1 to ACT-1, other bank")
P("tRCN", "core", "ns", msv(8, "tRC"), table=53, variant="nvr", notes=[3], desc="NVR-1 to NVR-1, same bank")
P("tRRDN", "core", "tCK(avg)", ex("BL/2"), table=53, variant="nvr", desc="NVR-1 to NVR-1, other bank")

# ---- initialization, resets (Tables 5, 6, 8) ---------------------------------------------------------------------------------------
P("tINIT0", "init", "ms", mxv=v(20), table=5, desc="maximum voltage-ramp time (electrical: not simulated)")
P("tINIT1", "init", "us", v(1), table=5, desc="DEVRST_n low after the voltage ramp")
P("tINIT2", "init", "ns", v(10), table=5, desc="CKE low before DEVRST_n/LP4RST_n high")
P("tINIT3", "init", "us", v(400), table=5, desc="SPI bus available after DEVRST_n high after power-up")
P("tINIT4", "init", "tCK", v(5), table=5, desc="stable clock before the first CKE high")
P("tINIT5", "init", "us", v(2), table=5, desc="idle time before the first MRW/MRR")
P("tZQCAL", "zq", "us", v(1), table=5, src=f"{S} Table 5 (p.15), Table 86 (p.101)")
P("tZQLAT", "zq", "ns", mx(8, 30), table=5, src=f"{S} Table 5 (p.15), Table 86 (p.101)")
P("tZQRESET", "zq", "ns", mx(3, 50), table=5, src=f"{S} Table 5 (p.15), Table 86 (p.101)")
P("tCKb", "init", "ns", v(18), table=5, notes=[1, 2], desc="clock cycle time during boot; 18 ns is the minimum guaranteed by test (Table 5 note 1); not enforced (gap)")
P("tLP4RH", "init", "ns", v(20), table=5, desc="LP4RST_n deasserted before CK recognized")
P("tLP4RP", "init", "ns", v(100), table=5, desc="interface reset pulse width")
P("tPW_RST", "init", "ns", v(200), table=6, desc="DEVRST_n low time with stable power")
P("tCKE_DEVRST", "init", "ns", v(10), table=6, desc="CKE low before DEVRST_n high")
P("tSPR", "init", "us", msv(0, "tSPR"), table=6, notes=[1], desc="stable-power reset recovery of the SPI and LPDDR4X buses (MSV, READ-ID byte 11)")
P("tPOFF", "init", "s", mxv=v(2), table=10 if False else 8, src=f"{S} Table 10 (p.18)", desc="maximum power-off ramp time (electrical: not simulated)")

# ---- read timing (Tables 58, 59, 60) -----------------------------------------------------------------------------------------------
P("tRPRE", "read", "tCK(avg)", v(1.8), table=58, desc="read preamble")
P("tRPST", "read", "tCK(avg)", v(0.4), table=58, variant="0.5tck", desc="read postamble 0.5 tCK")
P("tRPST", "read", "tCK(avg)", v(1.4), table=58, variant="1.5tck", desc="read postamble 1.5 tCK")
P("tLZ(DQ)", "read", "ps", ex("(RL x tCK) + tDQSCK(Min) - 200ps"), table=58)
P("tHZ(DQ)", "read", "ps", mxv=ex("(RL x tCK) + tDQSCK(Max) + tDQSQ(Max) + (BL/2 x tCK) - 100 ps"), table=58)
P("tLZ(DQS)", "read", "ps", ex("(RL x tCK) + tDQSCK(Min) - (tRPRE(Max) x tCK) - 200 ps"), table=58)
P("tHZ(DQS)", "read", "ps", mxv=ex("(RL x tCK) + tDQSCK(Max) + (BL/2 x tCK) + (RPST(Max) x tCK) - 100 ps"), table=58)
P("tDQSQ", "read", "UI", mxv=v(0.18), table=58, notes=[1], desc="UI = tCK/2")
P("tDQSCK", "read", "ns", v(1.5), v(3.5), table=59, notes=[1], desc="DQS output access time from CK")
P("tDQSCK_temp", "read", "ps/C", mxv=v(4), table=59, notes=[2])
P("tDQSCK_volt", "read", "ps/mV", mxv=v(7), table=59, notes=[3])
P("tDQSCK_rank2rank", "read", "ns", mxv=v(1.0), table=60, notes=[1, 2])

# ---- MRR / MRW (Tables 65, 67) -----------------------------------------------------------------------------------------------------
P("tMRRI", "mrr_mrw", "nCK", ex("tRCD+3nCK"), table=65, desc="additional time after tXP until MRR may be issued")
P("tMRR", "mrr_mrw", "nCK", v(8), table=65, desc="MODE REGISTER READ command period")
P("tMRW", "mrr_mrw", "ns", mx(10, 10), table=65, desc="MODE REGISTER WRITE command period")
P("tMRD", "mrr_mrw", "ns", mx(10, 14), table=65, desc="mode register set command delay")
P("MRR_to_MRW", "mrr_mrw", "nCK", ex("RL+RU(tDQSCK(max)/tCK)+BL/2+3"), table=67, notes=[1])
P("RD_to_MRR", "mrr_mrw", "nCK", ex("BL/2"), table=67)
P("PDX_to_MRR", "mrr_mrw", "ns", ex("tXP+tMRRI"), table=67, desc="power-down exit to MRR")
P("RD_to_MRW", "mrr_mrw", "nCK", ex("RL+BL/2+RU(tDQSCK(max)/tCK)+RD(tRPST)+max(RU(7.5ns/tCK),8nCK)"), table=67, desc="RD or RD DQ CAL to MRW")

# ---- VRCG, VREFCA (Tables 68, 69) --------------------------------------------------------------------------------------------------
P("tVRCG_ENABLE", "vref", "ns", mxv=v(200), table=68, desc="only DES until it has elapsed after MR13 OP3 = 1")
P("tVRCG_DISABLE", "vref", "ns", mxv=v(100), table=68, desc="only DES until it has elapsed after MR13 OP3 = 0")
P("VREF_time-Short", "vref", "ns", mxv=v(100), table=69, notes=[8])
P("VREF_time_Middle", "vref", "ns", mxv=v(200), table=69, notes=[12])
P("VREF_time-Long", "vref", "ns", mxv=v(250), table=69, notes=[9])
P("VREF_time_weak", "vref", "ms", mxv=v(1), table=69, notes=[13, 14], desc="VRCG normal mode: not checked (characterization)")
P("VREF_step", "vref", "%VDDQ", v(0.5), v(0.7), table=69, notes=[2], desc="analog: not simulated")
P("VREF_set_tol", "vref", "mV", v(-11), v(11), table=69, notes=[3, 4, 6], desc="analog: not simulated")
P("VREF_val_tol", "vref", "%VDDQ", v(-0.10), v(0.10), table=69, notes=[10], desc="analog: not simulated")

# ---- command bus training (Table 72) -----------------------------------------------------------------------------------------------
P("tCKELCK", "cbt", "ns", mx(5, 5), table=72, src=f"{S} Table 72 (p.84), Table 95 (p.112)", desc="valid clock after CKE low")
P("tDStrain", "cbt", "ns", v(2), table=72, desc="DQ[6:0] setup to the DQS edge in VREF training")
P("tDHtrain", "cbt", "ns", v(2), table=72, desc="DQ[6:0] hold from the DQS edge in VREF training")
P("tADR", "cbt", "ns", mxv=v(20), table=72, desc="asynchronous data read: DQ[13:8] follow CA after at most tADR (device output)")
P("tCACD", "cbt", "tCK", ex("RU(tADR/tCK)"), table=72, notes=[2], desc="CA training command to CA training command")
P("tDQSCKE", "cbt", "ns", v(10), table=72, notes=[1], desc="valid strobe (DQS_t low, DQS_c high) before CKE low")
P("tCAENT", "cbt", "ns", v(250), table=72, desc="first CA training command (DQS edge) after CKE low")
P("tVREFCA_LONG", "cbt", "ns", mxv=v(250), table=72, desc="VREF settle, multiple steps")
P("tVREFCA_SHORT", "cbt", "ns", mxv=v(100), table=72, desc="VREF settle, one step")
P("tCKPRECS", "cbt", "ns", ex("2tCK+tXP"), table=72, desc="valid clock before CS high")
P("tCKPSTCS", "cbt", "ns", mx(5, 7.5), table=72, desc="valid clock after CS high")
P("tCS_VREF", "cbt", "tCK", v(2), table=72, desc="CS to the DQS toggle in CBT")
P("tCKEHDQS", "cbt", "ns", v(10), table=72, desc="CKE high to strobe high impedance (host: no DQS edge sooner)")
P("tCKCKEH", "cbt", "ns", mx(3, 1.75), table=72, src=f"{S} Table 72 (p.84), Table 95 (p.112)", desc="valid clock before CKE high")
P("tMRZ", "cbt", "ns", v(1.5), table=72, desc="CKE high to DQ tri-state (device output)")
P("tCKELODTon", "cbt", "ns", v(20), table=72, desc="ODT turn-on latency from CKE (device output)")
P("tCKELODToff", "cbt", "ns", v(20), table=72, desc="ODT turn-off latency from CKE (device output)")
P("tXCBT_Short", "cbt", "ns", mx(5, 200), table=72, notes=[3], desc="exit CBT to next valid command, single VREFCA step (Table 76)")
P("tXCBT_Middle", "cbt", "ns", mx(5, 200), table=72, notes=[3], desc="exit CBT, two or more steps")
P("tXCBT_Long", "cbt", "ns", mx(5, 250), table=72, notes=[3], desc="exit CBT, VREFCA range change")

# ---- frequency set point (Tables 75, 76) -------------------------------------------------------------------------------------------
P("tFC_Short", "fsp", "ns", v(200), table=75, notes=[1])
P("tFC_Middle", "fsp", "ns", v(200), table=75, notes=[1])
P("tFC_Long", "fsp", "ns", v(250), table=75, notes=[1])
P("tCKFSPE", "fsp", "ns", mx(4, 7.5), table=75, desc="valid clock after entering the FSP change")
P("tCKFSPX", "fsp", "ns", mx(4, 7.5), table=75, desc="valid clock before the first valid command after the FSP change")

# ---- read preamble training, MPC (Tables 80, 83) -----------------------------------------------------------------------------------
P("tSDO", "training", "ns", mx(12, 20), table=80, desc="MR13 OP1 write to DQS driven (device output; the controller waits it)")
P("tRTRRD", "training", "nCK", ex("RL+RU(tDQSCK(max)/tCK)+BL/2+RD(tRPST)+max(RU(7.5ns/tCK),8nCK)"), table=83, notes=[1], desc="RD/MRR to MPC RD DQ CAL and back")
P("tCCD(MPC)", "training", "tCK(avg)", ex("BL/2"), table=83, desc="MPC RD DQ CAL to MPC RD DQ CAL")

# ---- ODT (Table 94) ----------------------------------------------------------------------------------------------------------------
P("tODTUP", "odt", "ns", ex("RU(20ns/tCK)"), table=94, desc="CA ODT value update time after the MRW")

# ---- power-down (Table 95) ---------------------------------------------------------------------------------------------------------
P("tCKE", "pd", "ns", mx(4, 7.5), table=95, desc="CKE minimum pulse width (high and low)")
P("tCMDCKE", "pd", "ns", mx(3, 1.75), table=95, notes=[1], desc="valid command to CKE low")
P("tCKELCK", "pd", "ns", mx(5, 5), table=95, notes=[1], desc="valid clock after CKE low")
P("tCSCKE", "pd", "ns", v(1.75), table=95, desc="valid CS before CKE low")
P("tCKELCS", "pd", "ns", mx(5, 5), table=95, desc="valid CS after CKE low")
P("tCSCKEH", "pd", "ns", v(1.75), table=95, desc="valid CS before CKE high")
P("tCKEHCS", "pd", "ns", mx(5, 7.5), table=95, desc="valid CS after CKE high")
P("tMRWCKEL", "pd", "ns", mx(10, 14), table=95, notes=[1], desc="valid clock and CS after CKE low after an MRW")
P("tZQCKE", "pd", "ns", mx(3, 1.75), table=95, notes=[1], desc="valid clock and CS after CKE low after ZQCal Start")
P("RD_to_CKEL_0.5", "pd", "ps", ex("RL x tCK + tDQSCK(Max) + BL/2 x tCK + 1tCK"), src=f"{S} Figure 72 note 2 (p.110), Figure 74 note 2 (p.111)", variant="0.5tck", desc="RD / MRR to CKE low, postamble 0.5 tCK")
P("RD_to_CKEL_1.5", "pd", "ps", ex("RL x tCK + tDQSCK(Max) + BL/2 x tCK + 2tCK"), src=f"{S} Figure 72 note 2 (p.110), Figure 74 note 2 (p.111)", variant="1.5tck", desc="RD / MRR to CKE low, postamble 1.5 tCK")
P("CK_restart", "pd", "ns", ex("2tCK+tXP"), src=f"{S} §4.25 (p.114)", desc="clock stable after a change/stop with CKE high before normal operation")

# ---- clock (JESD209-4E Table 218; not defined in JESD326-4A) -----------------------------------------------------------------------
for r in RATES:
    d = {"name": "tCK(avg)", "group": "clock", "rate": r, "min": {"value": TCK_MIN_PS[r]}, "unit": "ps",
         "src": "JESD209-4E Table 218 (1600, 3200, 4266); defined here as 2e6/rate rounded up (the other columns)"}
    rows.append(d)
P("tCH(abs)", "clock", "tCK(avg)", v(0.43), v(0.57), src="JESD209-4E Table 218 (referenced by JESD326-4A §4.25)")
P("tCL(abs)", "clock", "tCK(avg)", v(0.43), v(0.57), src="JESD209-4E Table 218 (referenced by JESD326-4A §4.25)")

# ---- SPI (Table 133) ---------------------------------------------------------------------------------------------------------------
P("tSPI_CK", "spi", "ns", v(10), table=133, desc="SPI clock period (symbol tCK in Table 133)")
P("tSPI_CKL", "spi", "%tCK", pct(45), pct(55), table=133, desc="SPI clock low time")
P("tSPI_CKH", "spi", "%tCK", pct(45), pct(55), table=133, desc="SPI clock high time")
P("tCSHI_1", "spi", "ns", v(100), table=133, desc="CS# high between transactions after reads")
P("tCSHI_2", "spi", "ns", v(100), table=133, desc="CS# high between transactions after write/erase/program")
P("tCKLCSL", "spi", "ns", v(8), table=133, desc="CK low before CS# falls")
P("tCSLCKH", "spi", "ns", v(8), table=133, desc="CS# low before CK rises")
P("tCKLCSH", "spi", "ns", v(8), table=133, desc="CK low before CS# rises")
P("tCSHCKH", "spi", "ns", v(8), table=133, desc="CS# high before CK rises")
P("tISU", "spi", "ns", v(2), table=133, desc="input data setup")
P("tIHD", "spi", "ns", v(2), table=133, desc="input data hold")
P("tOV", "spi", "ns", mxv=v(8), table=133, desc="CK to output data valid (device output)")
P("tOHD", "spi", "ns", v(1), table=133, desc="output data hold (device output)")
P("tOCSHD", "spi", "ns", v(0), table=133, desc="output data valid after CS# high (device output)")
P("tOCSHT", "spi", "ns", mxv=v(20), table=133, desc="output tri-state after CS# high (device output)")

# ---- interrupt, temperature --------------------------------------------------------------------------------------------------------
P("tIOT", "int", "ns", mxv=v(100), table=144, desc="INT_n asserted after the event (device output)")
P("tTEMP", "temp", "us", mxv=v(100), src=f"{S} §4.19 (p.100)", desc="temperature measurement (device BUSY)")

# ---- write file --------------------------------------------------------------------------------------------------------------------
HDR = (
    "# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD326-4A for internal use; "
    "the specification itself is not reproduced.\n"
    "# GENERATED by tools/lpddr4x-nvm/gen_timing.py: edit the generator, not this file.\n"
)
META = f"""
[meta]
source = "JEDEC JESD326-4A (August 2025): Tables 5, 6, 8, 10, 53, 58-60, 65, 67-69, 72, 75, 76, 80, 83, 86, 94, 95, 133, 144; JESD209-4E Table 218 (clock)"
rates = {fmt(RATES)}
tck_min_ps = {{ {", ".join(f"r{r} = {TCK_MIN_PS[r]}" for r in RATES)} }}
rl_by_rate = {{ {", ".join(f"r{r} = {RL_VAL[r]}" for r in RATES)} }}
row_schema = "one [[param]] per (name, data-rate column, variant); keys: name, desc, group, rate, [variant], min, max, unit, notes, src"
variants = ["legacy", "modified", "modified_pre", "nvr", "0.5tck", "1.5tck"]
absent_min_max = "a missing min or max key means the cell printed a dash (no limit)"
max_rule = "max(A nCK, B ns): both conditions must hold (Table 95 note 1: 'Delay time has to satisfy both analog time(ns) and clock count(nCK)')"
msv = "MSV: manufacturer specific value, read back from the READ-ID table (Table 135 bytes 8 tRCD, 10 tRC/tRCN, 11 tSPR); Config.msv"
rounding = "JESD326-4A has no rounding clause; RU(.) in a formula is a ceiling; 'max' rows are two independent conditions (defined here, docs/design/lpddr4x-nvm.md LD4)"
columns_identical = "Tables 53/58/65/72/75/80/86/94/95 print one value spanning all eight data-rate columns (533 .. 4266), except tCK(avg)min and RL which depend on the rate"
"""
UNRES = """
unresolved = [
  "Table 53 prints tCCD as 'BL/2' with unit tCK(avg); in the NVR column tRRDN is also 'BL/2' and tCCD is not printed for the NVR protocol (NVR reads of one bank are spaced by tRCN).",
  "Table 53 rows have no variant for the NVR protocol except tRCN/tRRDN; tXP is shared.",
  "tCKEHDQS is printed in Table 72 as 'Minimum delay from CKE High to Strobe High Impedance' with the value 10 ns and no Min/Max marker; recorded as a minimum (the host does not drive DQS sooner than 10 ns after CKE high).",
  "tRPST max / tCKb notes: Table 5 note 1 says the minimum tCKb guaranteed by test is 18 ns; no maximum is printed.",
  "Table 60 header prints data rates 1600 1866 2133 2400 3200 4266 (LPDDR4 columns), the rest of the document uses 533..4266; the value is one number (1.0 ns).",
  "tIOT (Table 144, p.170) is printed under the title 'Interrupt Output Time' as Table 144 while the list of tables gives Table 143 for the sources and Table 144 for tIOT; recorded as printed.",
  "tPOFF is printed in 'Table 10 - Timing Parameters Power Off' (p.18); the table index of the list of tables says Table 10.",
  "Table 95 prints tCKELCK, tCMDCKE... values 'Max(7.5ns, 4nCK)' with note 1 only on some rows; every row is a two-condition limit.",
  "Table 3 (MRS defaults) says ECCO at MR3 OP[7:6]; Table 20/21 put ECCO-RD at MR3 OP[6] and OP[7] is RFU; Table 21 is followed.",
]
"""
with open(OUT, "w") as f:
    f.write(HDR)
    f.write(UNRES)
    f.write(META)
    for r in rows:
        f.write("\n[[param]]\n")
        for k, val in r.items():
            f.write(f"{k} = {fmt(val)}\n")
print(f"{len(rows)} rows")
