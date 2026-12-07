#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generates docs/ref/ddr3/addenda.toml and crates/ddr3/src/addenda_gen.rs: the DDR3 addenda JESD79-3-1A.01 (DDR3L, 1.35 V), JESD79-3-2 (DDR3U,
1.25 V) and JESD79-3-3 (3D stacked DDR3), numbers transcribed inline from the tables named in each `src` (the specification text is kept outside the
repository, /mnt/ssd/carc-models-specs/ddr3).

Usage: python3 tools/ddr3/gen_addenda.py [--check]
"""
import json
import os
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
TOML = os.path.join(ROOT, "docs", "ref", "ddr3", "addenda.toml")
RS = os.path.join(ROOT, "crates", "ddr3", "src", "addenda_gen.rs")
GR = ["DDR3-800", "DDR3-1066", "DDR3-1333", "DDR3-1600", "DDR3-1866", "DDR3-2133"]
HDR = "# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD79-3-1A.01, JESD79-3-2 and JESD79-3-3 for internal use; the specifications themselves are not reproduced.\n"
L_T6 = "JESD79-3-1A.01 Table 6 (p.4) / Table 7 / Table 12"
U_T6 = "JESD79-3-2 Table 6 (p.7) / Table 7 / Table 11"

# (standard, name, level, [value per DDR3-800 .. DDR3-2133 (None = dash)], src). Values in ps at the 1 V/ns reference slew (2 V/ns for the 1866 AC130 / DC90 SR = 2 V/ns cells).
STD = [
    ("DDR3L", "tIS(base)", "AC160", [215, 140, 80, 60, None, None], L_T6),
    ("DDR3L", "tIS(base)", "AC135", [365, 290, 205, 185, 65, None], L_T6),
    ("DDR3L", "tIS(base)", "AC125", [None, None, None, None, 150, None], L_T6),
    ("DDR3L", "tIH(base)", "DC90", [285, 210, 150, 130, 110, None], L_T6),
    ("DDR3L", "tDS(base)", "AC160", [90, 40, None, None, None, None], L_T6),
    ("DDR3L", "tDS(base)", "AC135", [140, 90, 45, 25, None, None], L_T6),
    ("DDR3L", "tDS(base)", "AC130", [None, None, None, None, 70, None], L_T6),
    ("DDR3L", "tDH(base)", "DC90", [160, 110, 75, 55, 75, None], L_T6),
    ("DDR3U", "tIS(base)", "AC150", [225, 150, 90, 70, None, None], U_T6),
    ("DDR3U", "tIS(base)", "AC130", [370, 310, 215, 195, None, None], U_T6),
    ("DDR3U", "tIH(base)", "DC90", [285, 210, 150, 130, None, None], U_T6),
    ("DDR3U", "tDS(base)", "AC150", [100, 50, None, None, None, None], U_T6),
    ("DDR3U", "tDS(base)", "AC130", [145, 110, 60, 40, None, None], U_T6),
    ("DDR3U", "tDH(base)", "DC90", [160, 110, 75, 55, None, None], U_T6),
]
# supply ranges in mV: (standard, label, min, max, src)
SUPPLY = [
    ("DDR3", "VDD/VDDQ 1.5 V operation", 1425, 1575, "JESD79-3-1A.01 Table 3 (p.2)"),
    ("DDR3L", "VDD/VDDQ 1.35 V operation", 1283, 1425, "JESD79-3-1A.01 Table 2 (p.1), note 1 (the DC maximum may not exceed 1.425 V)"),
    ("DDR3U", "VDD/VDDQ 1.25 V operation", 1190, 1310, "JESD79-3-2 Table 1 (p.2)"),
]
# 3DS: (name, value, unit, src); per logical rank density rows have a density in Gb
S3 = "JESD79-3-3"
STACK = [
    ("tRFC_slr", 2, 160, "ns", f"{S3} Table 27 (p.55)"),
    ("tRFC_slr", 4, 260, "ns", f"{S3} Table 27 (p.55)"),
    ("tRFC_slr", 8, 350, "ns", f"{S3} Table 27 (p.55)"),
    ("tRFC_dlr", 2, 60, "ns", f"{S3} Table 27 (p.55)"),
    ("tRFC_dlr", 4, 90, "ns", f"{S3} Table 27 (p.55)"),
    ("tRFC_dlr", 8, 120, "ns", f"{S3} Table 27 (p.55)"),
    ("tRRD_dlr", 0, 4, "nCK", f"{S3} Table 33 (pp.63-64)"),
    ("tFAW_dlr", 0, 16, "nCK", f"{S3} Table 33 (pp.63-64)"),
    ("tCCD_dlr", 0, 4, "nCK", f"{S3} §4.4 Table 9 (p.21): tCCD even to different logical ranks"),
]
SID = {"DDR3": 0, "DDR3L": 1, "DDR3U": 2}
# stack organizations (Table 1): logical ranks -> (CS_n, CKE, ODT)
ORGS = [(2, 2, 1, 1), (4, 4, 1, 1), (8, 4, 1, 1)]


def fmt(x):
    if isinstance(x, bool):
        return "true" if x else "false"
    if isinstance(x, (int, float)):
        return repr(x)
    if isinstance(x, str):
        return json.dumps(x)
    if isinstance(x, list):
        return "[" + ", ".join(fmt(i) for i in x) + "]"
    raise TypeError(x)


def build():
    t = [HDR]
    un = [
        "DDR3L / DDR3U give setup and hold base values per reference threshold; the model uses the primary threshold of the grade: tIS AC160 (DDR3L 800-1600) / AC135 (DDR3L-1866) / AC150 (DDR3U), tDS AC160 (DDR3L-800/1066), AC135 (DDR3L-1333/1600), AC130 (DDR3L-1866, DDR3U-1333/1600) / AC150 (DDR3U-800/1066), tIH / tDH DC90. *defined here.*",
        "A '-' cell of the addenda tables is no value (None); the DDR3L-1866 tDS / tDH rows are given at SR = 2 V/ns, the others at 1 V/ns (the derating Tables 8-16 / 8-14 are not modelled).",
        "DDR3L supply: 1.283 V - 1.45 V with the DC maximum not above 1.425 V (note 1); above that the DDR3 (1.5 V) parameters apply (note 2). A DDR3L device initialized for 1.35 V operation may change to 1.5 V only in reset (note 4).",
        "A DDR3U device also supports the DDR3L (1.35 V) operation (JESD79-3-2 Table 2): 1.311 V - 1.425 V use the DDR3L parameters.",
        "3DS: the logical-rank-to-logical-rank column timings tCCD_dlr (read after read, write after write) equal tCCD; write after read is RL + BL(otf)/2 + 2 - WL and read after write CWL + BL(fixed)/2 + tWTR (Table 9, notes 1-3: extended tZQinit / tZQCS values TBD).",
        "3DS: tRRD_slr / tFAW_slr / tRFC_slr / tXS are the planar DDR3 values of the logical rank's density (Table 33, Table 27); tRFC_dlr applies between REF commands to different logical ranks; other commands may go to other logical ranks inside tRFC_dlr (§4.5).",
        "3DS organizations: 2 logical ranks use CS0_n / CS1_n, 4 use CS0_n .. CS3_n, 8 use CS0_n .. CS3_n plus the chip ID CID (Table 1, §2.7). The model decodes one selected logical rank (one CS_n low, with CID for 8H): defined here.",
    ]
    t.append("unresolved = [\n" + "".join(f"  {json.dumps(u)},\n" for u in un) + "]\n\n")
    t.append('[meta]\nsource = "JESD79-3-1A.01 (DDR3L), JESD79-3-2 (DDR3U), JESD79-3-3 (3D stacked DDR3)"\ngrades = ' + fmt(GR) + "\n\n")
    for std, name, lvl, vals, src in STD:
        t.append(f'[[std]]\nstandard = "{std}"\nname = "{name}"\nlevel = "{lvl}"\nvalues_ps = {fmt([-1 if v is None else v for v in vals])}\nsrc = "{src}"\n\n')
    for std, label, lo, hi, src in SUPPLY:
        t.append(f'[[supply]]\nstandard = "{std}"\nlabel = "{label}"\nmin_mv = {lo}\nmax_mv = {hi}\nsrc = "{src}"\n\n')
    for name, dens, val, unit, src in STACK:
        t.append(f'[[stack]]\nname = "{name}"\ndensity_gb = {dens}\nvalue = {val}\nunit = "{unit}"\nsrc = "{src}"\n\n')
    for lr, cs, cke, odt in ORGS:
        t.append(f'[[org]]\nlogical_ranks = {lr}\ncs_n = {cs}\ncke = {cke}\nodt = {odt}\nsrc = "{S3} Table 1 (p.6)"\n\n')
    toml = "".join(t)
    h = 0xCBF29CE484222325
    for b in toml.encode():
        h ^= b
        h = (h * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    o = ["// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.",
         "// GENERATED by tools/ddr3/gen_addenda.py from docs/ref/ddr3/addenda.toml: do not edit.",
         "#![allow(clippy::all)]",
         "use crate::addenda::{StackRow, StdRow, SupplyRow};",
         f"pub const SOURCE_HASH: u64 = 0x{h:016X};",
         f"pub static STD_ROWS: [StdRow; {len(STD)}] = ["]
    for std, name, lvl, vals, src in STD:
        o.append(f'    StdRow {{ standard: {1 if std == "DDR3L" else 2}, name: "{name}", level: "{lvl}", values_ps: {fmt([-1 if v is None else v for v in vals])}, src: "{src}" }},')
    o.append("];")
    o.append(f"pub static SUPPLY_ROWS: [SupplyRow; {len(SUPPLY)}] = [")
    for std, label, lo, hi, src in SUPPLY:
        o.append(f'    SupplyRow {{ standard: {SID[std]}, label: "{label}", min_mv: {lo}, max_mv: {hi}, src: "{src}" }},')
    o.append("];")
    o.append(f"pub static STACK_ROWS: [StackRow; {len(STACK)}] = [")
    for name, dens, val, unit, src in STACK:
        o.append(f'    StackRow {{ name: "{name}", density_gb: {dens}, value: {val}, unit_ns: {"true" if unit == "ns" else "false"}, src: "{src}" }},')
    o.append("];")
    o.append(f"pub static ORGS: [(u32, u32, u32, u32); {len(ORGS)}] = [" + ", ".join(f"({a}, {b}, {c}, {d})" for a, b, c, d in ORGS) + "];")
    text = "\n".join(o) + "\n"
    return toml, text


def main():
    toml, text = build()
    if "--check" in sys.argv:
        ok = open(TOML).read() == toml and open(RS).read() == text
        print("addenda tables are current" if ok else "addenda tables are stale: run tools/ddr3/gen_addenda.py")
        sys.exit(0 if ok else 1)
    open(TOML, "w").write(toml)
    open(RS, "w").write(text)
    print("wrote", TOML, RS)


main()
