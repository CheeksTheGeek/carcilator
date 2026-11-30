#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generate docs/ref/sphbm4/timing.toml and speed_bins.toml from the transcription below (JESD330-4 Tables 7, 77, 81, 89, 90, 130).

Usage: python3 -I tools/sphbm4/gen_timing.py [<out dir>]     (default docs/ref/sphbm4)

Every row carries `kind`:
  spec     the value is printed in JESD330-4 (the table named in `src`)
  example  the value is printed only as an example (Table 81 IDD measurement timings; Table 89 note 2: speed bins are examples)
  defined  JESD330-4 prints "-" or leaves the value to the vendor datasheet; the value is *defined here* (a typical HBM-class
           number, documented) and is configurable in the model (`Options::overrides`)
Units: ps ns us ms nCK (internal CK clocks) UI (one UI = tWCK/2) tWCK tCK GHz ratio.
`min`/`max` are numbers; a row may also carry `ns`/`nck` for max(A nCK, B ns) forms and `formula` for derived limits that the
model evaluates from the programmed latencies (resolved in crates/sphbm4/src/timing.rs).
"""
import os
import sys

# ---- speed bins (Table 89, 5 examples; 'Speed Bin2' in the table, note 2: vendors may define others) --------------------
BINS = [
    # name, Gbps/pin, fWCK max GHz, tWCK min ps, fCK max GHz, tCK min ps, tWDQS min ps, tRCK min ps
    ("SPHBM4-22.4", 22.4, 11.2, 89.0, 1.4, 714, 357, 89.3),
    ("SPHBM4-26.7", 26.7, 13.3, 75.0, 1.67, 600, 300, 75.0),
    ("SPHBM4-32.0", 32.0, 16.0, 62.5, 2.0, 500, 250, 62.5),
    ("SPHBM4-38.4", 38.4, 19.2, 52.1, 2.4, 417, 208, 52.1),
    ("SPHBM4-46.0", 46.0, 23.0, 43.5, 2.88, 348, 174, 43.5),
]
BIN_NAMES = [b[0] for b in BINS]

T89 = "JESD330-4 §10 Table 89 (p.190)"
T90 = "JESD330-4 §10 Table 90 (p.191-195)"
T81 = "JESD330-4 §9.1 Table 81 (p.181)"
T77 = "JESD330-4 §8 Table 77 (p.167)"
T7 = "JESD330-4 §4.1 Table 7 (p.14)"

rows = []


def P(id, group, desc, src, kind="spec", bin="*", min=None, max=None, unit="ns", ns=None, nck=None, formula="", note=""):
    rows.append(dict(id=id, group=group, desc=desc, src=src, kind=kind, bin=bin, min=min, max=max, unit=unit, ns=ns, nck=nck,
                     formula=formula, note=note))


# ---- clocks (Table 89) ---------------------------------------------------------------------------------------------------
for (n, g, fw, tw, fck, tck, twd, trck) in BINS:
    P("fWCK", "clock", "WCK clock frequency", T89, bin=n, min=4.0, max=fw, unit="GHz")
    P("tWCK", "clock", "WCK clock period (average over 1000 cycles, note 4; the model checks the period of every cycle)", T89,
      bin=n, min=tw, max=250.0, unit="ps", note="note 4")
    P("fCK", "clock", "internal CK frequency = fWCK / 8 (note 5)", T89, bin=n, min=0.5, max=fck, unit="GHz", note="note 5")
    P("tCK", "clock", "internal CK period = 8 x tWCK (note 5)", T89, bin=n, min=float(tck), max=2000.0, unit="ps", note="note 5")
    P("tWDQS", "clock", "internal WDQS period (note 41); internal signal, not observable at the pins", T89, bin=n, min=float(twd),
      max=1000.0, unit="ps", note="note 41")
    P("tWCKH", "clock", "average WCK differential input HIGH pulse width (note 42; the model checks every pulse)", T89, bin=n,
      min=0.47, max=0.53, unit="tWCK", note="note 42")
    P("tWCKL", "clock", "average WCK differential input LOW pulse width (note 42; the model checks every pulse)", T89, bin=n,
      min=0.47, max=0.53, unit="tWCK", note="note 42")
    P("tWCK2DQ_I", "input", "WCK to write data offset (host launch offset; covered by the RX eye rule EW)", T89, bin=n, min=-0.4,
      max=0.6, unit="UI", note="notes 30, 33, 34")
    P("tDQ2DQtra_I", "input", "DQ to DQ skew intra-byte for write (covered by the RX eye rule EW)", T89, bin=n, min=-0.05, max=0.05,
      unit="UI", note="note 30")
    P("tDQ2DQter_I", "input", "DQ to DQ skew inter-byte for write (covered by the RX eye rule EW)", T89, bin=n, min=-0.1, max=0.1,
      unit="UI", note="note 30")
    P("tRDQS", "output", "internal RDQS period (note 41); internal signal", T89, bin=n, min=float(twd), max=1000.0, unit="ps")
    P("tRCK", "output", "RCK clock period (device output, produced at tWCK)", T89, bin=n, min=trck, max=250.0, unit="ps", note="note 4")
    P("tRCKH", "output", "RCK differential output HIGH (device output)", T89, bin=n, min=0.45, max=0.55, unit="tRCK", note="notes 6, 38")
    P("tRCKL", "output", "RCK differential output LOW (device output)", T89, bin=n, min=0.45, max=0.55, unit="tRCK", note="notes 6, 39")
    P("tDQW", "output", "DQ output window per pin (device output)", T89, bin=n, min=0.40, unit="UI")
    P("tRCK2DQ_O", "output", "RCK to DQ offset (device output)", T89, bin=n, min=-0.1, max=0.1, unit="UI", note="notes 6, 30")
    P("tDQ2DQtra_O", "output", "DQ to DQ skew intra-byte for read (device output)", T89, bin=n, min=-0.05, max=0.05, unit="UI")
    P("tDQ2DQter_O", "output", "DQ to DQ skew inter-byte for read (device output)", T89, bin=n, min=-0.1, max=0.1, unit="UI")
    P("tWCK2DQ_O", "output", "WCK to read data and RCK offset (device output: one UI)", T89, bin=n, min=1.0, max=1.0, unit="UI",
      note="notes 6, 33, 35")

# ---- RX eye (Table 77) -------------------------------------------------------------------------------------------------
P("EW", "input", "RX input eye mask width at the DQ/CA/WCK bumps (host guarantees; the model forbids lane transitions within "
  "+-(1-EW)/2 of the sampling point)", T77, min=0.65, unit="UI", note="note 8")
P("EH", "input", "RX input eye mask height (voltage; not simulated)", T77, min=150.0, unit="mV", note="note 8")
P("WGAT_RANGE", "training", "Write Group Alignment Training range", T77, min=-1.0, max=1.0, unit="UI")
P("WGAT_STEP", "training", "Write Group Alignment Training time step on the host", T77, max=32.0, unit="mUI", note="note 10")
P("WLT_T_RANGE", "training", "Write Lane RX Sampling-Time Training range", T77, min=-128.0, max=128.0, unit="mUI")
P("WLT_T_STEP", "training", "Write Lane RX Sampling-Time Training step", T77, min=16.0, max=16.0, unit="mUI")
P("WLT_V_RANGE", "training", "Write Lane RX Sampling-Voltage Training range", T77, min=-16.0, max=16.0, unit="mV")
P("WLT_V_STEP", "training", "Write Lane RX Sampling-Voltage Training step", T77, min=4.0, max=4.0, unit="mV")
P("BER_DQ", "input", "bit error rate of DQ and CA without FEC (statistical; not simulated)", T77, max=1e-15, unit="ratio")
P("BER_CA_FEC", "input", "bit error rate of CA with FEC (statistical; not simulated)", T77, max=1e-27, unit="ratio")

# ---- initialization (Table 7) ---------------------------------------------------------------------------------------------
P("tINIT0", "init", "power supply ramp time (analog; not simulated)", T7, min=0.01, max=200.0, unit="ms")
P("tINIT1", "init", "RESET_n LOW time at power-up (after stable power)", T7, min=200.0, unit="us")
P("tINIT2", "init", "WCK_c / WCK_t driven HIGH / LOW before RESET_n deassertion", T7, min=10.0, unit="ns")
P("tINIT3", "init", "precharged power-down state and WRST_n LOW time after RESET_n deassertion (IEEE 1500 usable after)", T7, min=4.0,
  unit="ms")
P("tINIT4", "init", "CK clock stable time before R[3:0] HIGH", T7, min=10.0, unit="nCK")
P("tINIT5", "init", "idle time before the first MRS command", T7, min=200.0, unit="ns")
P("tINIT6", "init", "RDQS_t/RDQS_c driven valid and AERR, DERR, CATTRIP driven LOW after RESET_n assertion (device output)", T7,
  max=100.0, unit="ns")
P("tPW_RESET", "init", "RESET_n LOW time with stable power", T7, min=1.0, unit="us")
P("tINIT7", "init", "R[3:0]=PDE and C[2:0]=CNOP driven before the CK clock toggles", T7, min=2.0, unit="nCK")
P("tINIT10", "init", "WCK tree initialisation and bring-up of CA and write DQ circuits (WCK toggling before training)", T7, min=100.0,
  unit="ns")
P("tINIT11", "init", "command and write data group alignment and lane-to-lane alignment trainings", T7, min=0.1, max=1.0, unit="ms")
P("tINIT12", "init", "read data group alignment and lane-to-lane alignment trainings", T7, min=0.1, max=1.0, unit="ms")
P("tINIT13", "init", "internal DRAM interface timing adjustment", T7, min=1.0, unit="us")
P("AW_L", "latency", "command and address latency (CA pins to the internal CK domain)", T7, min=1.0, max=2.0, unit="nCK")
P("DW_L", "latency", "write data latency (data arrives DW_L tCK before the internal WDQS; Fig 11, 47: DW_L = 1)",
  "JESD330-4 §6.1.1 Fig 11 (p.41), §6.3.3.3.3 Fig 47 (p.99)", min=1.0, max=1.0, unit="nCK")
P("DR_L", "latency", "read data latency (data leaves DR_L tCK after the internal RDQS; Fig 11, 39: DR_L = 1)",
  "JESD330-4 §6.1.1 Fig 11 (p.41), §6.3.3.2.4 Fig 39 (p.88)", min=1.0, max=1.0, unit="nCK")

# ---- row access timings (Table 90; values not printed there are defined here) ------------------------------------------------
P("tRC", "row", "ACTIVATE to ACTIVATE command period, same bank", T81, kind="example", min=48.0, unit="ns",
  note="Table 90 prints '-'; Table 81 gives the IDD measurement value")
P("tRAS", "row", "ACTIVATE to PREpb/PREab/WRA/RDA", T81, kind="example", min=33.0, unit="ns", note="Table 90 prints '-'; Table 81")
P("tRAS_max", "row", "ACTIVATE to PREpb/PREab/WRA/RDA, maximum", T90, max=9.0, unit="tREFI", formula="9 x tREFI", note="note 7")
P("tRP", "row", "PRECHARGE command period", T81, kind="example", min=15.0, unit="ns", note="Table 90 prints '-'; Table 81")
P("tRCDRD", "row", "ACTIVATE to READ command delay", T90, kind="defined", min=14.0, unit="ns", note="Table 90 prints '-'")
P("tRCDWR", "row", "ACTIVATE to WRITE command delay", T90, kind="defined", min=10.0, unit="ns", note="Table 90 prints '-'")
P("tRRDS", "row", "ACTIVATE to ACTIVATE or REFpb, different bank group", T90, kind="defined", min=2.0, unit="ns",
  note="Table 90 prints '-' (note 9)")
P("tRRDL", "row", "ACTIVATE to ACTIVATE or REFpb, same bank group", T90, kind="defined", min=3.0, unit="ns",
  note="Table 90 prints '-' (note 8)")
P("tFAW", "row", "four bank activate window (ACTIVATE or REFpb)", T90, kind="defined", min=16.0, unit="ns", note="Table 90 prints '-' (note 10)")
P("tRTP", "row", "READ to PRECHARGE, same bank", T90, kind="defined", min=4.0, unit="ns",
  note="Table 90 prints '-' (nCK, notes 11, 32); MR5 holds the programmed nRTP")
P("tWR", "row", "WRITE recovery time", T90, kind="defined", min=15.0, unit="ns", note="Table 90 prints '-' (note 32); MR3 holds the programmed nWR")
P("tDAL", "row", "auto-precharge write recovery + precharge time (derived: RU(tWR/tCK) + RU(tRP/tCK))", T90, formula="RU(tWR/tCK)+RU(tRP/tCK)",
  unit="nCK", note="note 12")
P("tPPD", "row", "PRECHARGE to PRECHARGE delay, same pseudo channel", T90, min=2.0, unit="nCK")
P("tRRF", "row", "DRFM refresh cycle time per row", "JESD330-4 §6.3.2.5.5.1 (p.83)", min=60.0, max=60.0, unit="ns")

# ---- column access timings ---------------------------------------------------------------------------------------------------
P("tCCDL", "column", "RD/WR to RD/WR, same bank group", T90, min=4.0, nck=4, ns=2.5, unit="nCK", formula="max(4 nCK, 2.5 ns)", note="notes 13, 14")
P("tCCDS", "column", "RD/WR to RD/WR, different bank group", T90, min=2.0, unit="nCK", note="notes 15, 16")
P("tCCDR", "column", "RD to RD, different SID", T90, kind="defined", min=3.0, unit="nCK",
  note="note 17: range tCCDS+1 .. 2 nCK is self-contradictory (erratum); defined here as tCCDS + 1")
P("tWTRS", "column", "internal WRITE to READ, different bank group", T90, kind="defined", min=3.0, unit="ns", note="Table 90 prints '-' (note 15)")
P("tWTRL", "column", "internal WRITE to READ, same bank group", T90, kind="defined", min=8.0, unit="ns", note="Table 90 prints '-' (note 13)")
P("tRTW", "column", "READ to WRITE bus turnaround", T90, formula="(RL + BL/4 - WL + DW_L + DR_L + 0.5) x tCK", unit="nCK",
  note="note 18: not a DRAM limit but the controller's bus-turnaround; checked here as bus contention at the pins")

# ---- power down / self refresh --------------------------------------------------------------------------------------------
P("tCPDED", "power", "command path disable delay (PDE/SRE with CNOP)", T90, nck=10, ns=7.5, unit="ns", formula="max(10 nCK, 7.5 ns)")
P("tPD", "power", "POWER-DOWN ENTRY to EXIT time, minimum", T90, formula="tCPDED + 6 x tCK", unit="ns")
P("tPD_max", "power", "POWER-DOWN ENTRY to EXIT time, maximum", T90, max=9.0, unit="tREFI", formula="9 x tREFI")
P("tXP", "power", "POWER-DOWN EXIT time", T90, nck=10, ns=7.5, unit="ns", formula="max(10 nCK, 7.5 ns)")
P("tCKPDE", "power", "valid internal CK clocks after POWER-DOWN ENTRY", T90, formula="RU(tCPDED/tCK)+1", unit="nCK", note="note 5")
P("tCKPDX", "power", "valid internal CK clocks before POWER-DOWN EXIT", T90, min=5.0, unit="nCK", note="note 5")
P("tACTPDE", "power", "ACTIVATE to POWER-DOWN ENTRY", T90, min=1.0, unit="nCK", note="note 19")
P("tPRPDER", "power", "PRECHARGE (rising CK edge) to POWER-DOWN ENTRY", T90, min=1.0, unit="nCK")
P("tPRPDEF", "power", "PRECHARGE (falling CK edge) to POWER-DOWN ENTRY", T90, min=1.5, unit="nCK")
P("tREFPDE", "power", "REFRESH to POWER-DOWN ENTRY", T90, min=1.0, unit="nCK", note="note 19")
P("tREFPBPDE", "power", "PER BANK REFRESH to POWER-DOWN ENTRY", T90, min=1.0, unit="nCK", note="note 19")
P("tMRSPDE", "power", "MODE REGISTER SET to POWER-DOWN ENTRY", T90, formula="tMOD", unit="nCK")
P("tRDPDE", "power", "READ or READ w/ AP to POWER-DOWN ENTRY", T90, formula="RL + PL + 2 + RU((tDQSS(max)+tWDQS2DQ_O(max))/tCK)", unit="nCK")
P("tWRPDE", "power", "WRITE to POWER-DOWN ENTRY", T90, formula="WL + PL + 3 + RU(tWR/tCK)", unit="nCK", note="note 20")
P("tWRAPDE", "power", "WRITE w/ AP to POWER-DOWN ENTRY", T90, formula="WL + PL + 3 + WR", unit="nCK", note="note 21")
P("tCKSR", "power", "SELF REFRESH ENTRY to EXIT time, minimum", T90, formula="tCPDED + 6 x tCK", unit="ns")
P("tCKSRE", "power", "valid CK clocks after SELF REFRESH ENTRY", T90, formula="RU(tCPDED/tCK)+1", unit="nCK")
P("tCKSRX", "power", "valid CK clocks before SELF REFRESH or POWER-DOWN EXIT", T90, min=5.0, unit="nCK")
P("tRDSRE", "power", "READ or READ w/ AP to SELF REFRESH ENTRY", T90, formula="RL + PL + 3", unit="nCK")
P("tXS", "power", "exit self refresh to a valid command", T90, nck=10, formula="max(10 nCK, tRFC(min) + 10 ns)", unit="ns")
P("tXSMRS", "power", "exit self refresh to MODE REGISTER SET", T90, nck=10, ns=15.0, unit="ns", formula="max(10 nCK, 15 ns)")
P("tXSMRSF", "power", "exit self refresh to MODE REGISTER SET after a frequency change", T90, kind="defined", min=500.0, unit="ns",
  note="Table 90 prints '-'")
P("tWRSRE", "power", "WRITE to SELF REFRESH ENTRY", T90, formula="WL + PL + 3 + RU(tWR/tCK) + RU(tRP/tCK)", unit="nCK", note="note 20")
P("tWRASRE", "power", "WRITE w/ AP to SELF REFRESH ENTRY", T90, formula="WL + PL + 3 + WR + RU(tRP/tCK)", unit="nCK", note="note 21")

# ---- refresh -----------------------------------------------------------------------------------------------------------------
RFC = [("24Gb/4H", 360.0), ("24Gb/8H", 410.0), ("24Gb/12H", 450.0), ("24Gb/16H", 490.0),
       ("32Gb/4H", 400.0), ("32Gb/8H", 450.0), ("32Gb/12H", 490.0), ("32Gb/16H", 530.0)]
for cfg, v in RFC:
    P("tRFCab:" + cfg, "refresh", "REFRESH (all bank) command period, %s" % cfg, T90, min=v, unit="ns", note="note 22; same as Table 81")
P("tRFCpb:24Gb", "refresh", "PER BANK REFRESH command period (same bank), 24 Gb/die", T90, min=240.0, unit="ns", note="note 28")
P("tRFCpb:32Gb", "refresh", "PER BANK REFRESH command period (same bank), 32 Gb/die", T90, min=280.0, unit="ns", note="note 28")
P("tRREFD", "refresh", "REFpb to REFpb (different bank) and REFpb to ACTIVATE (different bank)", T90, nck=3, ns=8.0, unit="ns",
  formula="max(3 nCK, 8 ns)")
P("tREFI", "refresh", "average periodic refresh interval", T90, max=3.9, unit="us", note="note 23")
P("tREFI_half", "refresh", "half-rate refresh interval by temperature trip points", T90, max=1.95, unit="us", note="note 23")
P("tREFI_quarter", "refresh", "quarter-rate refresh interval by temperature trip points", T90, max=0.975, unit="us", note="note 23")
P("tREFIpb", "refresh", "average PER BANK REFRESH interval = tREFI / N (N = banks per SID set)", T90, formula="tREFI / N", unit="us", note="note 24")
P("tREFI_postpone", "refresh", "at most 8 REFab postponed: interval between REFab <= 9 x tREFI", T90, max=9.0, unit="tREFI", note="note 23; §6.3.2.5.1 Fig 28")
P("tRAASRF", "refresh", "minimum self-refresh time for the per-bank RAA count to be reset (RFM devices only)", T90, kind="defined", min=2.0,
  unit="tREFI", note="Table 90 prints '-' (note 29)")
P("tDRFM2PRE", "refresh", "second ACTIVATE (DRFM capture) to PREab/PREpb/WRA/RDA; spec prints 'TBD .. tRAS(max) - tRRDL'", T90, kind="defined",
  min=33.0, unit="ns", note="min is TBD in Table 90; defined here as tRAS")
P("tDRFMi", "refresh", "DRFM address sample interval", T90, min=2.0, unit="tREFI")
P("tDRFM", "refresh", "DRFMpb command duration = 2 x tRRF x BRC (BRC 2: 4 x tRRF, 3: 6 x, 4: 8 x)", "JESD330-4 §6.3.2.5.5.1 Table 46 (p.83)",
  formula="2 x tRRF x BRC", unit="ns")

# ---- miscellaneous ------------------------------------------------------------------------------------------------------------
P("tDQSS", "misc", "internal WDQS/2 (0 deg) rising edge to CK rising edge (internal; both derived from WCK)", T90, min=-200.0, max=200.0,
  unit="ps", note="note 26; no WDQS-to-CK training in SPHBM4 (§6.1.7)")
P("tMOD", "misc", "MODE REGISTER SET update delay", T90, kind="defined", min=16.0, unit="nCK", note="Table 90 prints '-'")
P("tMRD", "misc", "MODE REGISTER SET command cycle time", T90, kind="defined", min=8.0, unit="nCK", note="Table 90 prints '-'")
P("tRDMRS", "misc", "MODE REGISTER SET from a preceding READ", T90, formula="RL + PL + 2 + RU((tDQSS(max)+tWDQS2DQ_O(max))/tCK)", unit="nCK")
P("tWRMRS", "misc", "internal WRITE to MODE REGISTER SET", T90, formula="max(RU((tWR + tRP)/tCK), PL + RU(tPARDQ/tCK), 6)", unit="nCK")
P("tFECAC", "misc", "FEC error output delay (CA packet at the pins to ER status; device output)", T90, kind="defined", max=4.0,
  unit="tCK", note="Table 90 prints '-' (note 25)")
P("fCKDCA", "misc", "CK clock frequency with DCA enabled (state-only feature)", T90, min=1200.0, unit="MHz", note="note 36")
P("tDCMM", "misc", "Duty Cycle Monitor measurement time (state-only feature)", T90, min=1.0, unit="us", note="note 37")
P("tECSint", "misc", "average ECS interval (24 h scrub period / codewords; not simulated)", "JESD330-4 §6.9.4 Table 55 (p.139)", max=10.300,
  unit="ms", note="32 Gb: 10.300 ms, 24 Gb: 13.733 ms; per PC")

# ---- IEEE 1500 (Table 130) ------------------------------------------------------------------------------------------------------
T130 = "JESD330-4 §13.7 Table 130 (p.261-262)"
P("tCKTP", "ieee1500", "WRCK clock period", T130, min=20.0, unit="ns")
P("tCKTPH", "ieee1500", "WRCK clock high pulse width", T130, min=0.45, unit="tCKTP")
P("tCKTPL", "ieee1500", "WRCK clock low pulse width", T130, min=0.45, unit="tCKTP")
P("tWRSTL", "ieee1500", "WRST_n pulse width low", T130, min=100.0, unit="ns")
P("tWINIT1", "ieee1500", "IEEE1500 port operation after WRST_n deassertion", T130, min=3.0, unit="tCKTP")
P("tRES", "ieee1500", "HBM_RESET instruction minimum active time (= tPW_RESET)", T130, min=1.0, unit="us")
P("tMRSS", "ieee1500", "MRS command to MODE_REGISTER_DUMP_SET capture", T130, formula="tMOD", unit="nCK")
P("tUPDMRS", "ieee1500", "WDR update to Mode Register valid (printed '-')", T130, kind="defined", max=100.0, unit="ns")

if __name__ == "__main__":
    out = sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.path.dirname(__file__), "../../docs/ref/sphbm4")
    os.makedirs(out, exist_ok=True)

    def f(v):
        if isinstance(v, float):
            return repr(v)
        return str(v)

    hdr = "# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD330-4 (June 2026) for internal use; the specification itself is not reproduced.\n"
    t = [hdr, "# GENERATED by tools/sphbm4/gen_timing.py - edit the script, not this file.\n",
         "[meta]", 'source = "JEDEC JESD330-4 Version 1.0 (June 2026), Tables 7, 77, 81, 89, 90, 130"',
         'bins = [%s]' % ", ".join('"%s"' % b for b in BIN_NAMES),
         'kinds = "spec = printed in the standard; example = printed only as an example (Table 81, Table 89 note 2); defined = the standard prints - or defers to the vendor datasheet, value defined here (configurable)"',
         'rows = %d' % len(rows), ""]
    for r in rows:
        t.append("[[param]]")
        t.append('id = "%s"' % r["id"])
        t.append('group = "%s"' % r["group"])
        t.append('desc = "%s"' % r["desc"].replace('"', "'"))
        t.append('bin = "%s"' % r["bin"])
        t.append('kind = "%s"' % r["kind"])
        t.append('unit = "%s"' % r["unit"])
        for k in ("min", "max", "ns", "nck"):
            if r[k] is not None:
                t.append("%s = %s" % (k, f(r[k])))
        if r["formula"]:
            t.append('formula = "%s"' % r["formula"])
        if r["note"]:
            t.append('note = "%s"' % r["note"].replace('"', "'"))
        t.append('src = "%s"' % r["src"])
        t.append("")
    open(os.path.join(out, "timing.toml"), "w").write("\n".join(t))
    s = [hdr, "# GENERATED by tools/sphbm4/gen_timing.py.\n",
         "# JESD330-4 Table 89: five example speed bins (note 2: vendors may define others; scale the parameters).",
         "# Latency defaults (RL, WL, PL, nWR, nRAS, nRTP, AW_L) are defined here: the standard prints only the MR ranges", "# (MR1 WL 4..19, MR2 RL 17..90, MR3 WR 4..63, MR4 RAS 4..63, MR5 RTP 2..15).", ""]
    for (n, g, fw, tw, fck, tck, twd, trck) in BINS:
        s += ["[[bin]]", 'name = "%s"' % n, "gbps = %s" % f(g), "fwck_max_ghz = %s" % f(fw), "twck_min_ps = %s" % f(tw),
              "fck_max_ghz = %s" % f(fck), "tck_min_ps = %d" % tck, "twdqs_min_ps = %d" % twd, "trck_min_ps = %s" % f(trck),
              'src = "%s"' % T89, ""]
    open(os.path.join(out, "speed_bins.toml"), "w").write("\n".join(s))
    print("wrote", len(rows), "param rows and", len(BINS), "bins to", out)
