#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""List the red runs (inserted and deleted text) of the R1.1 redline: one line per run, `p<page>: <text>`.

Usage: python3 -I tools/usb3/redline_runs.py <USB 3.2 Revision 1.1 Redline against 3.2 R1.0.pdf> > docs/ref/usb3/r11-redline-runs.txt
Needs PyMuPDF (`uv run --with pymupdf`). The redline marks changes in red (0xb5082e; a few spans 0xff0000, 0x993300); a run is the text of consecutive red spans on one page.
`crates/usb3/tests/ecn_audit.rs` checks that every page that has a run is covered by a row of `usb3::rev::R11_CHANGES` and that every row covers a page with a run.
"""
import re
import sys

import fitz

RED = (0xB5082E, 0xFF0000, 0x993300)


def main(path):
    d = fitz.open(path)
    for pn in range(len(d)):
        runs, cur = [], []
        for b in d[pn].get_text("dict")["blocks"]:
            for l in b.get("lines", []):
                for s in l["spans"]:
                    if s["color"] in RED and s["text"].strip():
                        cur.append(s["text"])
                    elif cur:
                        runs.append(" ".join(cur))
                        cur = []
        if cur:
            runs.append(" ".join(cur))
        for r in runs:
            r = re.sub(r"\s+", " ", r).strip()
            if len(r) > 3:
                print(f"p{pn + 1}: {r}")


if __name__ == "__main__":
    main(sys.argv[1])
