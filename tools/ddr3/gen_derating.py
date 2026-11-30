#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
# Generates docs/ref/ddr3/derating.toml: JESD79-3F section 13.5 Tables 70-75 (tIS/tIH) and 13.6 Tables 76-81 (tDS/tDH): derating values and tVAC.
# The numbers are read from a pdftotext -layout extraction of the licensed PDF (kept outside git); Table 79 is transcribed from the page rendering
# (its text extraction merges cells). Usage: python3 tools/ddr3/gen_derating.py <spec.txt> docs/ref/ddr3/derating.toml
import json, re, sys

SPEC, OUT = sys.argv[1], sys.argv[2]
lines = open(SPEC, encoding="utf-8", errors="replace").read().splitlines()

def find(pat, start=0):
    for i in range(start, len(lines)):
        if re.search(pat, lines[i]):
            return i
    raise SystemExit("not found: " + pat)

def grid(start_pat, ncols_pairs=8):
    """Rows 'slew  a b  c d ...' following the header of the table that starts at start_pat (after the table-of-contents lines)."""
    i = find(r"^\s*" + start_pat, find(r"Page 1[89]\d$"))
    out = {}
    for ln in lines[i + 1: i + 60]:
        if re.search(r"Table \d+ —", ln) and out:
            break
        toks = ln.replace("|", " ").split()
        # the row label (slew) is a float 0.4..2.0 optionally preceded by words; then 16 cells
        nums = [t for t in toks if re.fullmatch(r"-?\d+(\.\d+)?|-", t)]
        if len(nums) >= 17 and re.fullmatch(r"\d\.\d", nums[0]):
            out[float(nums[0])] = [None if t == "-" else int(t) for t in nums[1:17]]
    return out

DER = [
    ("Table 71", "tIS/tIH", "AC175", "800-1600", "p.183", r"Table 71 — Derating values"),
    ("Table 72", "tIS/tIH", "AC150", "800-1600", "p.183", r"Table 72 — Derating values"),
    ("Table 73", "tIS/tIH", "AC135", "1866-2133", "p.184", r"Table 73 — Derating values"),
    ("Table 74", "tIS/tIH", "AC125", "1866-2133", "p.184", r"Table 74 — Derating values"),
    ("Table 77", "tDS/tDH", "AC175", "800-1066", "p.191", r"Table 77 — Derating values"),
    ("Table 78", "tDS/tDH", "AC150", "800-1600", "p.192", r"Table 78 — Derating values"),
    ("Table 80", "tDS/tDH", "AC135", "800-1600", "p.193", r"Table 80 — Derating values"),
]
# Table 79 (DDR3-1866/2133 tDS/tDH, AC135): rows = DQ slew, columns = DQS differential slew; transcribed from the page rendering (p.192).
T79_COLS = [8.0, 7.0, 6.0, 5.0, 4.0, 3.0, 2.0, 1.8, 1.6, 1.4, 1.2, 1.0]   # DQ slew (columns of the printed table)
T79_ROWS = {  # DQS slew (printed rows) -> {DQ slew: (dtDS, dtDH)}
    4.0: {8.0: (34, 25), 7.0: (34, 25), 6.0: (34, 25)},
    3.5: {8.0: (29, 21), 7.0: (29, 21), 6.0: (29, 21), 5.0: (29, 21)},
    3.0: {8.0: (23, 17), 7.0: (23, 17), 6.0: (23, 17), 5.0: (23, 17), 4.0: (23, 17)},
    2.5: {7.0: (14, 10), 6.0: (14, 10), 5.0: (14, 10), 4.0: (14, 10), 3.0: (14, 10)},
    2.0: {6.0: (0, 0), 5.0: (0, 0), 4.0: (0, 0), 3.0: (0, 0), 2.0: (0, 0)},
    1.5: {5.0: (-23, -17), 4.0: (-23, -17), 3.0: (-23, -17), 2.0: (-23, -17), 1.8: (-15, -9)},
    1.0: {4.0: (-68, -50), 3.0: (-68, -50), 2.0: (-68, -50), 1.8: (-60, -42), 1.6: (-52, -34)},
    0.9: {3.0: (-66, -54), 2.0: (-66, -54), 1.8: (-58, -46), 1.6: (-50, -38), 1.4: (-42, -30)},
    0.8: {2.0: (-64, -60), 1.8: (-56, -52), 1.6: (-48, -44), 1.4: (-40, -36), 1.2: (-32, -26)},
    0.7: {1.8: (-53, -59), 1.6: (-45, -51), 1.4: (-37, -43), 1.2: (-29, -33), 1.0: (-21, -17)},
    0.6: {1.6: (-43, -61), 1.4: (-35, -53), 1.2: (-27, -43), 1.0: (-19, -27)},
    0.5: {1.4: (-39, -66), 1.2: (-31, -56), 1.0: (-23, -40)},
    0.4: {1.2: (-38, -76), 1.0: (-30, -60)},
}
# Table 75 / 81: required tVAC (min, ps); None = 'note' (not specified)
T75 = {"cols": ["AC175", "AC150", "AC135", "AC125"], "rows": {">2.0": (75, 175, 168, 173), "2.0": (57, 170, 168, 173), "1.5": (50, 167, 145, 152), "1.0": (38, 130, 100, 110),
       "0.9": (34, 113, 85, 96), "0.8": (29, 93, 66, 79), "0.7": (22, 66, 42, 56), "0.6": (None, 30, 10, 27), "0.5": (None, None, None, None), "<0.5": (None, None, None, None)}}
T81 = {"cols": ["800/1066 AC175", "800-1600 AC150", "800-1600 AC135", "1866 AC135", "2133 AC135"],
       "rows": {">2.0": (75, 105, 113, 93, 73), "2.0": (57, 105, 113, 93, 73), "1.5": (50, 80, 90, 70, 50), "1.0": (38, 30, 45, 25, 5),
                "0.9": (34, 13, 30, None, None), "0.8": (29, None, 11, None, None), "0.7": (None,) * 5, "0.6": (None,) * 5, "0.5": (None,) * 5, "<0.5": (None,) * 5}}

COLS = [4.0, 3.0, 2.0, 1.8, 1.6, 1.4, 1.2, 1.0]

def fmt(x):
    if x is None: return '"-"'
    if isinstance(x, bool): return "true" if x else "false"
    if isinstance(x, (int, float)): return repr(x)
    if isinstance(x, str): return json.dumps(x)
    if isinstance(x, list): return "[" + ", ".join(fmt(i) for i in x) + "]"
    raise TypeError(x)

with open(OUT, "w") as f:
    f.write("# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD79-3F for internal use; the specification itself is not reproduced.\n")
    f.write("# Slew-rate derating of the setup / hold base values (JESD79-3F 13.5 and 13.6). Each [[table]] holds rows of (dS, dH) pairs in ps per column slew; \"-\" = 'not supported' (shaded in the source).\n")
    f.write("# For Tables 71-74 rows = CMD/ADD slew (V/ns), columns = CK,CK# differential slew; for Tables 77-80 rows = DQ slew, columns = DQS,DQS# differential slew; Table 79 below is stored per (DQS row, DQ column).\n")
    f.write("unresolved = [\n")
    f.write('  "Table 79 labels its rows \'DQS Slew rate\' and its columns \'DQS, DQS# Differential Slew Rate\'; the reference cell (0, 0) at row 2.0 / column 4.0 and 13.6.1 (2 V/ns DQ, 4 V/ns DQS) show the rows are DQ slew and the columns DQS differential slew in the other tables; Table 79 is stored as printed: rows DQS slew, columns DQ slew (transposed relative to Tables 77/78/80; recorded in transposed = true).",\n')
    f.write('  "Table 73 is titled Alternate AC135 but its banner reads Alternate AC125 Threshold -> VIH(ac)=VREF(dc)+135mV: a misprint; stored as AC135.",\n')
    f.write('  "tVAC (Tables 75 and 81) bounds the time a signal must stay beyond VIH/VIL(ac): it is not checkable on digital pins and is recorded only; \'note\' cells (slew below the table) are stored as \\"-\\".",\n')
    f.write("]\n\n[meta]\nsource = \"JESD79-3F 13.5 Tables 70-75, 13.6 Tables 76-81\"\ncolumn_slews = " + fmt(COLS) + "\nrow_slews = " + fmt([2.0, 1.5, 1.0, 0.9, 0.8, 0.7, 0.6, 0.5, 0.4]) + "\n\n")
    for t, what, ac, grades, pg, pat in DER:
        g = grid(pat)
        assert len(g) == 9, (t, sorted(g))
        f.write("[[table]]\n")
        f.write(f'id = "{t}"\nkind = "{what}"\nthreshold = "{ac}"\ngrades = "DDR3-{grades}"\nsrc = "JESD79-3F 13.5/13.6 {t} ({pg})"\n')
        f.write("# row = slew; cells = [dS, dH] per column slew in column_slews order\n")
        for r in sorted(g, reverse=True):
            vals = g[r]
            cells = []
            for k in range(8):
                a, b = vals[2 * k], vals[2 * k + 1]
                cells.append(["-", "-"] if a is None else [a, b])
            f.write(f"row_{str(r).replace('.', '_')} = " + json.dumps(cells) + "\n")
        f.write("\n")
    f.write("[[table]]\nid = \"Table 79\"\nkind = \"tDS/tDH\"\nthreshold = \"AC135\"\ngrades = \"DDR3-1866-2133\"\ntransposed = true\nsrc = \"JESD79-3F 13.6 Table 79 (p.192), transcribed from the page rendering\"\n")
    f.write("column_slews_dq = " + fmt(T79_COLS) + "\n")
    for r in sorted(T79_ROWS, reverse=True):
        cells = []
        for c in T79_COLS:
            cells.append(list(T79_ROWS[r][c]) if c in T79_ROWS[r] else ["-", "-"])
        f.write(f"row_dqs_{str(r).replace('.', '_')} = " + json.dumps(cells) + "\n")
    f.write("\n")
    for name, T, src in (("Table 75", T75, "13.5 Table 75 (p.185)"), ("Table 81", T81, "13.6 Table 81 (p.194)")):
        f.write(f"[[tvac]]\nid = \"{name}\"\ncolumns = {fmt(T['cols'])}\nsrc = \"JESD79-3F {src}\"\n")
        for k, vals in T["rows"].items():
            f.write(f"row_{k.replace('>', 'gt').replace('<', 'lt').replace('.', '_')} = " + fmt(list(vals)) + "\n")
        f.write("\n")
print("ok")
