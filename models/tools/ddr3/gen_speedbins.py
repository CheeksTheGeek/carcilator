#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Generates docs/ref/ddr3/speed_bins.toml: JESD79-3F section 12.3 Tables 62-67 (standard speed bins) and 12.3.1 notes (numbers transcribed inline).
# Usage: python3 tools/ddr3/gen_speedbins.py docs/ref/ddr3/speed_bins.toml
import json, sys

OUT = sys.argv[1]
R = "R"          # Reserved
def b(lo, hi, opt=False): return (lo, hi, opt)

# bin -> (tAA, tRCD, tRP, tRC, tRAS, optional tAA/tRCD/tRP, optional tRC, optional bin?, name suffix)
TABLES = [
  dict(table=62, page=157, grade="DDR3-800", notes_row=[1, 2, 3, 4, 12, 13],
    bins=[("D", "5-5-5", 12.5, 50, 37.5, None, None, False), ("E", "6-6-6", 15, 52.5, 37.5, None, None, False)],
    supported_cl=["5, 6", "5, 6"], supported_cwl=["5", "5"],
    rows=[(5, [5], [b(2.5, 3.3), b(3.0, 3.3)]), (6, [5], [b(2.5, 3.3), b(2.5, 3.3)])]),
  dict(table=63, page=158, grade="DDR3-1066", notes_row=[1, 2, 3, 4, 6],
    bins=[("E", "6-6-6", 11.25, 48.75, 37.5, None, None, False), ("F", "7-7-7", 13.125, 50.625, 37.5, None, None, False), ("G", "8-8-8", 15, 52.5, 37.5, None, None, False)],
    supported_cl=["5, 6, 7, 8", "5, 6, 7, 8", "5, 6, 8"], supported_cwl=["5, 6"] * 3,
    rows=[(5, [5], [b(2.5, 3.3), b(3.0, 3.3), b(3.0, 3.3)]), (5, [6], [R, R, R]),
          (6, [5], [b(2.5, 3.3)] * 3), (6, [6], [b(1.875, 2.5), R, R]),
          (7, [5], [R, R, R]), (7, [6], [b(1.875, 2.5), b(1.875, 2.5), R]),
          (8, [5], [R, R, R]), (8, [6], [b(1.875, 2.5)] * 3)]),
  dict(table=64, page=159, grade="DDR3-1333", notes_row=[1, 2, 3, 4, 7],
    bins=[("F", "7-7-7", 10.5, 46.5, 36, None, None, True), ("G", "8-8-8", 12, 48, 36, None, None, False),
          ("H", "9-9-9", 13.5, 49.5, 36, 13.125, 49.125, False), ("J", "10-10-10", 15, 51, 36, None, None, True)],
    supported_cl=["5, 6, 7, 8, 9, (10)", "5, 6, 7, 8, 9, (10)", "5, 6, 8, (7), 9, (10)", "5, 6, 8, 10"], supported_cwl=["5, 6, 7"] * 4,
    rows=[(5, [5], [b(2.5, 3.3), b(2.5, 3.3), b(3.0, 3.3), b(3.0, 3.3)]), (5, [6, 7], [R] * 4),
          (6, [5], [b(2.5, 3.3)] * 4), (6, [6], [b(1.875, 2.5), R, R, R]), (6, [7], [R] * 4),
          (7, [5], [R] * 4), (7, [6], [b(1.875, 2.5), b(1.875, 2.5), b(1.875, 2.5, True), R]), (7, [7], [b(1.5, 1.875), R, R, R]),
          (8, [5], [R] * 4), (8, [6], [b(1.875, 2.5)] * 4), (8, [7], [b(1.5, 1.875), b(1.5, 1.875), R, R]),
          (9, [5, 6], [R] * 4), (9, [7], [b(1.5, 1.875), b(1.5, 1.875), b(1.5, 1.875), R]),
          (10, [5, 6], [R] * 4), (10, [7], [b(1.5, 1.875, True), b(1.5, 1.875, True), b(1.5, 1.875, True), b(1.5, 1.875)])]),
  dict(table=65, page=160, grade="DDR3-1600", notes_row=[1, 2, 3, 4, 8],
    bins=[("G", "8-8-8", 10, 45, 35, None, None, True), ("H", "9-9-9", 11.25, 46.25, 35, None, None, False),
          ("J", "10-10-10", 12.5, 47.5, 35, None, None, False), ("K", "11-11-11", 13.75, 48.75, 35, 13.125, 48.125, False)],
    supported_cl=["5, 6, 7, 8, 9, 10, (11)", "5, 6, 7, 8, 9, 10, (11)", "5, 6, 7, 8, 9, 10, (11)", "5, 6, (7), 8, (9), 10, 11"], supported_cwl=["5, 6, 7, 8"] * 4,
    rows=[(5, [5], [b(2.5, 3.3), b(2.5, 3.3), b(2.5, 3.3), b(3.0, 3.3)]), (5, [6, 7, 8], [R] * 4),
          (6, [5], [b(2.5, 3.3)] * 4), (6, [6], [b(1.875, 2.5), b(1.875, 2.5), R, R]), (6, [7, 8], [R] * 4),
          (7, [5], [R] * 4), (7, [6], [b(1.875, 2.5), b(1.875, 2.5), b(1.875, 2.5), b(1.875, 2.5, True)]), (7, [7], [b(1.5, 1.875), R, R, R]), (7, [8], [R] * 4),
          (8, [5], [R] * 4), (8, [6], [b(1.875, 2.5)] * 4), (8, [7], [b(1.5, 1.875), b(1.5, 1.875), R, R]), (8, [8], [b(1.25, 1.5), R, R, R]),
          (9, [5, 6], [R] * 4), (9, [7], [b(1.5, 1.875), b(1.5, 1.875), b(1.5, 1.875), b(1.5, 1.875, True)]), (9, [8], [b(1.25, 1.5), b(1.25, 1.5), R, R]),
          (10, [5, 6], [R] * 4), (10, [7], [b(1.5, 1.875)] * 4), (10, [8], [b(1.25, 1.5), b(1.25, 1.5), b(1.25, 1.5), R]),
          (11, [5, 6, 7], [R] * 4), (11, [8], [b(1.25, 1.5, True), b(1.25, 1.5, True), b(1.25, 1.5, True), b(1.25, 1.5)])]),
  dict(table=66, page=162, grade="DDR3-1866", notes_row=[1, 2, 3, 4, 9],
    bins=[("J", "10-10-10", 10.7, 44.7, 34.0, None, None, True), ("K", "11-11-11", 11.77, 45.77, 34.0, None, None, False),
          ("L", "12-12-12", 12.84, 46.84, 34.0, None, None, False), ("M", "13-13-13", 13.91, 47.91, 34.0, 13.125, 47.125, True)],
    supported_cl=["5, 6, 7, 8, 9, 10, 11, 12, (13)", "5, 6, 7, 8, 9, 10, 11, 12, (13)", "6, 7, 8, 9, 10, 11, 12, (13) (7),(9),(11)", "6, 8, 10, 13"], supported_cwl=["5, 6, 7, 8, 9"] * 4,
    rows=[(5, [5], [b(2.5, 3.3), b(2.5, 3.3), R, R]), (5, [6, 7, 8, 9], [R] * 4),
          (6, [5], [b(2.5, 3.3)] * 4), (6, [6], [b(1.875, 2.5), R, R, R]), (6, [7, 8, 9], [R] * 4),
          (7, [5], [R] * 4), (7, [6], [b(1.875, 2.5), b(1.875, 2.5), b(1.875, 2.5), b(1.875, 2.5, True)]), (7, [7, 8, 9], [R] * 4),
          (8, [5], [R] * 4), (8, [6], [b(1.875, 2.5)] * 4), (8, [7], [b(1.5, 1.875), b(1.5, 1.875), R, R]), (8, [8, 9], [R] * 4),
          (9, [5, 6], [R] * 4), (9, [7], [b(1.5, 1.875), b(1.5, 1.875), b(1.5, 1.875), b(1.5, 1.875, True)]), (9, [8], [b(1.25, 1.5), R, R, R]), (9, [9], [R] * 4),
          (10, [5, 6], [R] * 4), (10, [7], [b(1.5, 1.875)] * 4), (10, [8], [b(1.25, 1.5), b(1.25, 1.5), R, R]),
          (11, [5, 6, 7], [R] * 4), (11, [8], [b(1.25, 1.5), b(1.25, 1.5), b(1.25, 1.5), b(1.25, 1.5, True)]), (11, [9], [b(1.07, 1.25), b(1.07, 1.25), R, R]),
          (12, [5, 6, 7, 8], [R] * 4), (12, [9], [b(1.07, 1.25), b(1.07, 1.25), b(1.07, 1.25), R]),
          (13, [5, 6, 7, 8], [R] * 4), (13, [9], [b(1.07, 1.25, True), b(1.07, 1.25, True), b(1.07, 1.25, True), b(1.07, 1.25)])]),
  dict(table=67, page=163, grade="DDR3-2133", notes_row=[1, 2, 3, 4, 10],
    bins=[("K", "11-11-11", 10.285, 43.285, 33.0, None, None, True), ("L", "12-12-12", 11.22, 44.22, 33.0, None, None, False),
          ("M", "13-13-13", 12.155, 45.155, 33.0, None, None, False), ("N", "14-14-14", 13.09, 46.09, 33.0, None, None, True)],
    supported_cl=["5, 6, 7, 8, 9, 10, 11, 12, 13, (14)", "5, 6, 7, 8, 9, 10, 11, 12, 13, (14)", "5, 6, 7, 8, 9, 10, 11, 12, 13, (14)", "5, 6, 7, 8, 9, 10, 11, 12, 13, 14"],
    supported_cwl=["5, 6, 7, 8, 9, 10"] * 4,
    rows=[(5, [5], [b(2.5, 3.3), b(2.5, 3.3), b(2.5, 3.3), R]), (5, [6, 7, 8, 9, 10], [R] * 4),
          (6, [5], [b(2.5, 3.3)] * 4), (6, [6], [b(1.875, 2.5), b(1.875, 2.5), R, R]), (6, [7, 8, 9, 10], [R] * 4),
          (7, [5], [R] * 4), (7, [6], [b(1.875, 2.5)] * 4), (7, [7], [b(1.5, 1.875), R, R, R]), (7, [8, 9, 10], [R] * 4),
          (8, [5], [R] * 4), (8, [6], [b(1.875, 2.5)] * 4), (8, [7], [b(1.5, 1.875), b(1.5, 1.875), R, R]), (8, [8, 9, 10], [R] * 4),
          (9, [5, 6], [R] * 4), (9, [7], [b(1.5, 1.875)] * 4), (9, [8], [b(1.25, 1.5), b(1.25, 1.5), R, R]), (9, [9, 10], [R] * 4),
          (10, [5, 6], [R] * 4), (10, [7], [b(1.5, 1.875)] * 4), (10, [8], [b(1.25, 1.5), b(1.25, 1.5), b(1.25, 1.5), R]),
          (10, [9], [b(1.07, 1.25), R, R, R]), (10, [10], [R] * 4),
          (11, [5, 6, 7], [R] * 4), (11, [8], [b(1.25, 1.5)] * 4), (11, [9], [b(1.07, 1.25), b(1.07, 1.25), R, R]), (11, [10], [b(0.938, 1.07), R, R, R]),
          (12, [5, 6, 7, 8], [R] * 4), (12, [9], [b(1.07, 1.25), b(1.07, 1.25), b(1.07, 1.25), R]), (12, [10], [b(0.938, 1.07), b(0.938, 1.07), R, R]),
          (13, [5, 6, 7, 8], [R] * 4), (13, [9], [b(1.07, 1.25)] * 4), (13, [10], [b(0.938, 1.07), b(0.938, 1.07), b(0.938, 1.07), R]),
          (14, [5, 6, 7, 8, 9], [R] * 4), (14, [10], [b(0.938, 1.07, True), b(0.938, 1.07, True), b(0.938, 1.07, True), b(0.938, 1.07)])]),
]

UNRESOLVED = [
    "Tables 62-67: the page renderings were used for the Reserved/Optional placement; the text extraction wraps the '(Optional)' marker onto a separate line below the row it belongs to.",
    "DDR3-1866L 'Supported CL Settings' prints '6, 7, 8, 9, 10, 11, 12, (13)' followed by a wrapped line '(7),(9),(11)': CL 7/9/11 are both listed plain and parenthesised. The per-row cells (CL=7 CWL=6, CL=9 CWL=7, CL=11 CWL=8 with no '(Optional)' marker) are used for tCK; the list is recorded as printed (supported_cl_as_printed).",
    "DDR3-1333H (9-9-9) 'Supported CL Settings' prints '5, 6, 8, (7), 9, (10)'; DDR3-1600K prints '5, 6, (7), 8, (9), 10, 11'. Recorded as printed; CL=7 / CL=9 rows carry the '(Optional)' marker in the CL tables.",
    "MR0 Figure 9 lists CL codes up to 16 ('Reserved for 15', 'Reserved for 16'); the speed-bin tables stop at CL=14 (DDR3-2133N). The model rejects CL 15/16 as reserved.",
    "DDR3-800 tCK(avg) rows: note 12 says DDR3-800 AC timing applies if the DRAM operates below 800 MT/s; the model accepts tCK(avg) up to the printed 3.3 ns maximum only.",
    "tCK(avg) valid bin values 3.0 / 2.5 / 1.875 / 1.5 / 1.25 / 1.07 / 0.938 ns (note 2) are rounded: 1.07 ns and 0.938 ns are printed as such (JEDEC nominal 1.0714 / 0.9375); the model takes tCK(avg) in ps from the user and checks it against the printed band.",
    "tAA/tRCD/tRP/tRC at DDR3-2133 (10.285, 11.22, ...) are multiples of 0.935 ns while the printed tCK(avg) minimum is 0.938 ns; recorded as printed.",
    "No speed-bin table lists DLL-off CL/CWL (only CL=6 / CWL=6 are required, 4.5 p.37); no tAA row applies in DLL-off mode.",
]

def fmt(x):
    if isinstance(x, bool): return "true" if x else "false"
    if isinstance(x, (int, float)): return repr(x)
    if isinstance(x, str): return json.dumps(x)
    if isinstance(x, list): return "[" + ", ".join(fmt(i) for i in x) + "]"
    raise TypeError(x)

with open(OUT, "w") as f:
    f.write("# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD79-3F for internal use; the specification itself is not reproduced.\n#\n")
    f.write("# DDR3 speed bins, JESD79-3F section 12.3 (Tables 62-67) and 12.3.1 notes (p.165). Page numbers are the printed 'Page N' header (PDF page index = N + 14).\n")
    f.write("#  [[bin]]: one per speed bin; tAA/tRCD/tRP/tRC/tRAS in ns (tAA min, max 20 ns); *_optional_ns = the lower value in parentheses (notes 5, 11, 14).\n")
    f.write("#  [[cl_row]]: one per (bin, CL, CWL) cell of the tCK(avg) matrix: tck_min_ns inclusive, tck_max_ns EXCLUSIVE ('<x'; the 3.3 ns CL5/CL6 bound is inclusive: max_incl);\n")
    f.write("#  reserved = true is a cell printed 'Reserved' (note 4: not allowed); optional = true is a cell printed '(Optional)' (note 5).\n")
    f.write("unresolved = [\n")
    for u in UNRESOLVED:
        f.write("  " + json.dumps(u) + ",\n")
    f.write("]\n\n[meta]\n")
    f.write('source = "JESD79-3F section 12.3 Tables 62-67 and 12.3.1 notes"\n')
    f.write('conditions = "VDDQ = VDD = 1.5 V +/- 0.075 V; TOPER; values are the DLL on case"\n')
    names = []
    for t in TABLES:
        for bn in t["bins"]:
            names.append(t["grade"] + bn[0])
    f.write("bins_present = " + fmt(names) + "\n")
    f.write('tck_values_valid_ns = [3.0, 2.5, 1.875, 1.5, 1.25, 1.07, 0.938]\n')
    f.write('tAA_max_ns = 20\n')
    f.write('tRAS_max = "9 * tREFI"\n\n')
    for t in TABLES:
        for i, bn in enumerate(t["bins"]):
            letter, cnrcdnrp, taa, trc, tras, opt_t, opt_trc, optional_bin = bn
            f.write("[[bin]]\n")
            f.write(f'name = "{t["grade"]}{letter}"\ngrade = "{t["grade"]}"\ncl_nrcd_nrp = "{cnrcdnrp}"\n')
            f.write(f"tAA_ns = {taa!r}\ntRCD_ns = {taa!r}\ntRP_ns = {taa!r}\ntRC_ns = {trc!r}\ntRAS_ns = {tras!r}\n")
            if opt_t is not None:
                f.write(f"tAA_optional_ns = {opt_t!r}\ntRCD_optional_ns = {opt_t!r}\ntRP_optional_ns = {opt_t!r}\ntRC_optional_ns = {opt_trc!r}\n")
            f.write(f"optional_bin = {fmt(optional_bin)}\n")
            f.write(f"supported_cl_as_printed = {fmt(t['supported_cl'][i])}\nsupported_cwl = {fmt(t['supported_cwl'][i])}\n")
            f.write(f'src = "JESD79-3F 12.3 Table {t["table"]} (p.{t["page"]})"\n\n')
    for t in TABLES:
        for i, bn in enumerate(t["bins"]):
            name = t["grade"] + bn[0]
            for cl, cwls, cells in t["rows"]:
                cell = cells[i]
                for cwl in cwls:
                    f.write("[[cl_row]]\n")
                    f.write(f'bin = "{name}"\ncl = {cl}\ncwl = {cwl}\n')
                    if cell == R:
                        f.write("reserved = true\n")
                    else:
                        lo, hi, opt = cell
                        f.write(f"tck_min_ns = {lo!r}\ntck_max_ns = {hi!r}\n")
                        if hi == 3.3: f.write("max_incl = true\n")
                        if opt: f.write("optional = true\n")
                    f.write(f"notes = {fmt(t['notes_row'])}\n\n")
print("ok")
