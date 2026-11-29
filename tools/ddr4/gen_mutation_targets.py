# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Writes tools/ddr4/mutation-targets.txt: every limit of the DDR4 checker the mutation runner offsets.

Line format: label|sense|spec. `sense` says what a +1 offset does (min: +1 = tighter, -1 = looser; max: the reverse).
`spec` is the DDR4_MUTATE value without its delta (see crates/ddr4/src/mutation.rs)."""
import os

L = []


def add(label, sense, spec):
    L.append(f"{label}|{sense}|{spec}")


core = {"tRCD": "trcd", "tRP": "trp", "tRAS": "tras", "tRAS(max)": "tras_max", "tRC": "trc"}
for k, v in core.items():
    add(k, "max" if k == "tRAS(max)" else "min", f"core:{v}")

# Final nCK limit handed to Device::need (derived limits included).
for r in ["tRCD", "tRP", "tRAS", "tRC", "tRRD_S", "tRRD_L", "tFAW", "tCCD_S", "tCCD_L", "tWTR_S", "tWTR_L", "tRTW",
          "tRTP", "tWR", "tDAL", "tMRD", "tMOD", "tRFC", "tXP", "tACTPDEN", "tPRPDEN", "tREFPDEN", "tMRSPDEN",
          "tRDPDEN", "tWRPDEN", "tWRAPDEN", "tWRPBC4DEN", "tWRAPBC4DEN"]:
    add(r, "min", f"rule:{r}")

rows = {
    "tRRD_S": ["tRRD_S"], "tRRD_L": ["tRRD_L"], "tFAW": ["tFAW"], "tCCD_S": ["tCCD_S"], "tCCD_L": ["tCCD_L"],
    "MR(tCCD_L)": ["tCCD_L"], "tWTR_S": ["tWTR_S"], "tWTR_L": ["tWTR_L"], "tRTP": ["tRTP"], "tWR": ["tWR"],
    "MR(WR)": ["tWR"], "tDAL": ["tDAL(min)"], "tMRD": ["tMRD"], "tMOD": ["tMOD"],
    "tRFC": ["tRFC1(min)", "tRFC2(min)", "tRFC4(min)"],
    "tXS": ["tXS"], "tXS_FAST": ["tXS_FAST(min)"], "tXS_ABORT": ["tXS_ABORT(min)"], "tXSDLL": ["tXSDLL"],
    "tCKESR": ["tCKESR"], "tCKSRE": ["tCKSRE"], "tCKSRX": ["tCKSRX"], "tCKE": ["tCKE"], "tPD": ["tPD"],
    "tXP": ["tXP"], "tCPDED": ["tCPDED"], "tACTPDEN": ["tACTPDEN"], "tPRPDEN": ["tPRPDEN"],
    "tREFPDEN": ["tREFPDEN"], "tMRSPDEN": ["tMRSPDEN"], "tRDPDEN": ["tRDPDEN"], "tWRPDEN": ["tWRPDEN"],
    "tWRAPDEN": ["tWRAPDEN"], "tWRPBC4DEN": ["tWRPBC4DEN"], "tWRAPBC4DEN": ["tWRAPBC4DEN"],
    "tZQinit": ["tZQinit"], "tZQoper": ["tZQoper"], "tZQCS": ["tZQCS"], "tDLLK": ["tDLLK"], "tXPR": ["tXPR"],
    "tCK(abs)": ["tJIT(per)_tot"], "tCH(abs)": ["tCH(abs)"], "tCL(abs)": ["tCL(abs)"], "tIS": ["tIS(Vref)"],
    "tIH": ["tIH(Vref)"], "tIPW": ["tIPW"], "tDQSS": ["tDQSS", "tDQSS2"], "tDSS": ["tDSS"], "tDSH": ["tDSH"],
    "tDQSH": ["tDQSH"], "tDQSL": ["tDQSL"], "tWPRE": ["tWPRE", "tWPRE2"], "tWPST": ["tWPST"], "PL": ["PL"],
    # the DQ data eye (crates/ddr4/src/eye.rs): the Rx mask rows, the offset limits of EyeCfg and the read skew limits
    "TdIVW": ["TdIVW"], "TdIPW": ["TdIPW"], "tDQS2DQ": ["tDQS2DQ"], "tDQ2DQ": ["tDQ2DQ"], "tDQSQ": ["tDQSQ"], "tQH": ["tQH"],
}
for lab, ps in rows.items():
    for p in ps:
        for side in ("min", "max"):
            add(lab, side, f"param:{p}:{side}")

for lab, s, k in [
    ("tPD(max)", "max", "tPD_max"), ("tREFI(postpone)", "max", "tREFI_postpone"),
    ("tREFI(burst)", "max", "tREFI_burst"), ("tREFI(burst)", "max", "tREFI_burst_win"),
    ("refresh pull-in clamp", "min", "refresh_floor"), ("tCCD(2tCK preamble)", "min", "tCCD_pre2"),
    ("INIT(no reset)", "min", "init.reset_power_up"), ("INIT(RESET_n pulse)", "min", "init.reset_pulse"),
    ("INIT(CKE low before RESET_n)", "min", "init.cke_low_before_reset"),
    ("INIT(RESET_n to CKE)", "min", "init.reset_to_cke"), ("INIT(clock stable)", "min", "init.clock_cycles"),
    ("INIT(clock stable)", "min", "init.clock_ps"),
    ("tVREFDQE", "min", "tVREFDQE"), ("tVREFDQX", "min", "tVREFDQX"), ("Vref_time", "min", "Vref_time"),
    ("Rx mask VdIVW", "max", "eye_vdivw_mv"), ("Rx mask slew", "min", "eye_slew"),
    ("tCT_Enable", "min", "tCT_Enable"), ("tMPX_LH", "min", "tMPX_LH.min"),
    ("tMPX_LH", "max", "tMPX_LH.max_slack"), ("tMPX_HH", "min", "tMPX_HH"), ("tPGM", "min", "tPGM"),
    ("tPGM_Exit", "min", "tPGM_Exit"), ("tPGMPST", "min", "tPGMPST"), ("PPR(sequence) tREFI/4", "min", "ppr.trefi4"),
    ("CK(frequency change) tCKSRX", "min", "freq.tcksrx"), ("tGEAR_setup", "min", "tGEAR_setup"),
    ("tGEAR_hold", "min", "tGEAR_hold"), ("tSYNC_GEAR", "min", "tSYNC_GEAR"), ("tCMD_GEAR", "min", "tCMD_GEAR"),
    ("tXPR_GEAR", "min", "tXPR_GEAR"), ("tXS_GEAR", "min", "tXS_GEAR"), ("tMOD_tCAL", "min", "tMOD_tCAL"),
    ("tMRD_tCAL", "min", "tMRD_tCAL"),
    ("ODTH", "min", "ODTH4"), ("ODTH", "min", "ODTH8"), ("ODT(MRS)", "min", "odt_mrs.low"),
    ("ODT(power-down)", "min", "tANPD"),
]:
    add(lab, s, f"lit:{k}")

feat = ["tPAR_UNKNOWN", "tPAR_ALERT_ON", "tPAR_ALERT_PW", "tPAR_ALERT_RSP", "tCKESR_PAR", "tCKSRE_PAR", "tCRC_ALERT",
        "tCRC_ALERT_PW", "tWR_CRC_DM", "tWTR_S_CRC_DM", "tWTR_L_CRC_DM", "tWLMRD", "tWLDQSEN", "tWLS", "tWLH",
        "tWLO", "tWLOE", "tMPRR", "tWR_MPR", "tMRD_PDA", "tMOD_PDA", "tPDA_S", "tPDA_H", "tCAL", "tMRD_tCAL",
        "tMOD_tCAL", "tMPED", "tCKMPE", "tCKMPX", "tXMP", "tXMPDLL", "tMPX_S", "tXPR_GEAR", "tXS_GEAR",
        "tSYNC_GEAR", "tCMD_GEAR", "tGEAR_setup", "tGEAR_hold", "tAONAS", "tAOFAS", "tADC", "tCK(DLL_OFF)", "tSDO",
        "tVREFDQE", "tVREFDQX", "Vref_time", "tMPX_HH", "tMPX_LH", "tPGM", "tPGM_Exit", "tPGMPST", "tCT_Enable",
        "tCT_Valid", "tCT_IS"]
for p in feat:
    for side in ("min", "max"):
        add(p, side, f"param:{p}:{side}")

# Per-use targets: a timing row consumed by a feature module is mutated for lookups made from that module only
# (`@features/<file>.rs`), so a row shared with a core rule cannot be killed by the core rule's test alone.
import re

here = os.path.dirname(os.path.abspath(__file__))
root = os.path.join(here, "..", "..")
names = set(re.findall(r'^name = "([^"]+)"', open(os.path.join(root, "docs/ref/ddr4/timing.toml")).read(), re.M))
fdir = os.path.join(root, "crates/ddr4/src/features")
for fn in sorted(os.listdir(fdir)):
    if not fn.endswith(".rs") or fn == "mod.rs":
        continue
    src = open(os.path.join(fdir, fn)).read()
    used = sorted({n for n in re.findall(r'"([^"\n]+)"', src) if n in names})
    for n in used:
        for side in ("min", "max"):
            add(f"use {fn}", side, f"param:{n}:{side}@features/{fn}")

# Per-site targets (`@<file>:<line>`): every lookup of a row at one source line, for device.rs (all sites) and for the
# feature files (rows looked up at two or more lines of the file), so the uses of one row inside a file are told apart.
srcs = [("device.rs", os.path.join(root, "crates/ddr4/src/device.rs"), True)]
srcs += [(f"features/{fn}", os.path.join(fdir, fn), False) for fn in sorted(os.listdir(fdir)) if fn.endswith(".rs") and fn != "mod.rs"]
# The device core reads its hot rows through `self.tm.hot.<accessor>()`; the accessor -> row table is the `hot_rows!` call in timing.rs.
tsrc = open(os.path.join(root, "crates/ddr4/src/timing.rs")).read()
hot_map = dict(re.findall(r'(\w+) => "([^"]+)"', tsrc[tsrc.index("hot_rows! {"):]))
hot_map["jit"] = "tJIT(per)_tot"
for label, path, all_sites in srcs:
    sites = {}
    for ln, line in enumerate(open(path).read().splitlines(), 1):
        if line.lstrip().startswith("//"):
            continue
        for acc in re.findall(r"\bhot\.(\w+)\(\)", line):
            if acc in hot_map and hot_map[acc] in names:
                sites.setdefault(hot_map[acc], []).append(ln)
        for n in re.findall(r'"([^"\n]+)"', line):
            if n in names and re.search(r"\.(t|t_lat|frac|param|trfc|trefi)\(|max_time\(|tmin\(|tmin_or\(", line):
                sites.setdefault(n, []).append(ln)
    for n, lines_ in sorted(sites.items()):
        if not all_sites and len(set(lines_)) < 2:
            continue
        for ln in sorted(set(lines_)):
            for side in ("min", "max"):
                add(f"site {label}:{ln}", side, f"param:{n}:{side}@{label}:{ln}")

out = os.path.join(os.path.dirname(os.path.abspath(__file__)), "mutation-targets.txt")
with open(out, "w") as f:
    f.write("# label|sense of the +1 offset (min: +1 = tighter, max: +1 = looser)|DDR4_MUTATE spec without the delta\n")
    f.write("\n".join(L) + "\n")
print(len(L))
