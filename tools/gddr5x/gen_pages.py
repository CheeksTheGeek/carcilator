#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Derive, from the licensed JESD232A.01 text extract, the printed page of every row of Table 54 (8.8 AC Timings) and write tools/gddr5x/table54_pages.json.

Only page numbers (facts about the document layout) are written; no specification text is copied. tools/gddr5/gen_timing.py (the GDDR5X branch) and
tools/gddr5x/sync_rule_cites.py use the file to cite "Table 54 row <symbol> (p.N)" instead of the page range of the whole table.

Usage: python3 -I tools/gddr5x/gen_pages.py <JESD232A.clean.txt> [out.json]
The page of a line is the last "Page N" header before it (the printed page number; the header precedes the page's content in the extract).
"""
import json
import os
import re
import sys

SRC = sys.argv[1]
OUT = sys.argv[2] if len(sys.argv) > 2 else os.path.join(os.path.dirname(os.path.abspath(__file__)), "table54_pages.json")
L = open(SRC, encoding="utf-8").read().split("\n")
marks = []
for i, l in enumerate(L):
    m = re.match(r"^\s*(?:JEDEC Standard No\. 232A\.01)?\s*Page (\d+)\s*$", l)
    if m:
        marks.append((i + 1, int(m.group(1))))


def page(n):
    p = None
    for ln, pg in marks:
        if ln <= n:
            p = pg
        else:
            break
    return p


start = next(i for i, l in enumerate(L) if "Table 54 — AC Timings" in l)
end = next(i for i, l in enumerate(L) if i > start and re.match(r"^\s*8\.9\s+CLOCK-TO-DATA", l))

# the symbols the model cites (rows of Table 54); a row is the first line of the table where the symbol stands in the SYMBOL column (two or more
# blanks before it, a blank or end of line after it)
SYMS = """tCK tCH tCL tWCK tCMDS tCMDH tCMDPW tAS tAH tAPW fCK fCKBG fCKPIN fCKRDQS fCKLP1 fCKLF
tRC tRAS tRCDRD tRCDWR tRCDRTR tRCDWTR tRCDLTR tREFTR tRRDL tRRDS tFAW t32AW tRTPL tRTPS tPPD tRP tWR tDAL
tCCDL tCCDS tLTLTR tLTLFTR tLTRTR tRDTLT tWRTLT tWTRTR tWRWTR tWTRL tWTRS tRTW
tREF tREFIPB tABREF tRFC tRFCPB tRREFD tKO tCKE tCKSRE tCKSRX tXS tXP tCPDED tPD tRDSRE tWRSRE tXHP tXSH
tMRD tLK tFLK tDCC tWRIDON tWRIDOFF tADR tADZ tATS tATH
tWCK2MRS tMRSTWCK tWCK2TR tWCK2CKPIN tWCK2DQI tWCK2DQO tDIVW tDIPW tDQDQI tDQDQO""".split()
# rows whose symbol is wrapped over two lines in the extract ("tWCK2CK-" / "SYNC"): the page of the first line
WRAPPED = {"tWCK2CKSYNC": r"tWCK2CK-\s*$", "tWCK2CK": r"tWCK2CK\s+\S*\s*24"}
pages = {}
for s in SYMS:
    rx = re.compile(r"(?<=  )" + re.escape(s) + r"(?=\s|$)")
    for i in range(start, end):
        if rx.search(L[i]) and not L[i].lstrip().startswith("NOTE"):
            pages[s] = page(i + 1)
            break
    else:
        sys.exit(f"gen_pages: no row for {s}")
for s, r in WRAPPED.items():
    rx = re.compile(r)
    for i in range(start, end):
        if rx.search(L[i]):
            pages[s] = page(i + 1)
            break
    else:
        sys.exit(f"gen_pages: no wrapped row for {s}")
json.dump({"table54": dict(sorted(pages.items()))}, open(OUT, "w"), indent=1)
open(OUT, "a").write("\n")
print(f"{len(pages)} rows, pages {min(pages.values())}-{max(pages.values())}")
