#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Evidence tool for docs/ref/pcie-versions.md (text extracts outside git in /mnt/ssd/carc-models-specs/pcie-base/versions).

  sect.py h <regex>...   heading lines (`4.2.6.2.1 Polling.Active`) whose title matches, per revision (table of contents lines skipped)
  sect.py n <regex>...   number of lines matching in each revision (whitespace-normalised, case-insensitive): when a rule's text first exists
  sect.py t <rev> <numregex>   every numbered heading of the revision whose number matches (a section tree)
  sect.py g <rev> <regex> [ctx]   the matching lines of one revision (10 20 30 40 50) with line numbers and `ctx` lines of context

Run with python3 -I.
"""
import re
import sys

D6 = "/mnt/ssd/carc-models-specs/pcie-base/tl/pcie6.txt"
D = "/mnt/ssd/carc-models-specs/pcie-base/versions/base-Revision%d.txt"
REVS = [10, 20, 30, 40, 50, 60]
HEAD = re.compile(r"^\s{0,12}(?:\d{1,2}\s{1,8}(?=\d+\.\d))?(\d{1,2}(?:\.\d{1,3}){1,6})\.?\s{1,40}([A-Za-z][^\n]{2,90}?)\s*§?\s*$")


def lines(rev):
    with open(D6 if rev == 60 else D % rev, encoding="utf-8", errors="replace") as f:
        return f.read().split("\n")


def main():
    mode = sys.argv[1]
    if mode == "g":
        rev = int(sys.argv[2])
        rx = re.compile(sys.argv[3], re.I)
        ctx = int(sys.argv[4]) if len(sys.argv) > 4 else 0
        ls = lines(rev)
        for i, l in enumerate(ls):
            if rx.search(re.sub(r"\s+", " ", l)):
                for j in range(max(0, i - ctx), min(len(ls), i + ctx + 1)):
                    print("%d:%s" % (j + 1, ls[j].rstrip()[:160]))
                if ctx:
                    print("--")
        return
    if mode == "t":
        rev = int(sys.argv[2])
        rx = re.compile(sys.argv[3])
        seen = set()
        for l in lines(rev):
            m = HEAD.match(l)
            if m and not re.search(r"\.{4,}\s*\d+\s*$", l) and rx.match(m.group(1)) and (m.group(1), m.group(2)) not in seen:
                seen.add((m.group(1), m.group(2)))
                print(m.group(1), m.group(2).strip()[:70])
        return
    allv = {r: lines(r) for r in REVS}
    for pat in sys.argv[2:]:
        rx = re.compile(pat, re.I)
        print("## " + pat)
        for r in REVS:
            if mode == "h":
                out = []
                for i, l in enumerate(allv[r]):
                    m = HEAD.match(l)
                    if m and not re.search(r"\.{4,}\s*\d+\s*$", l) and rx.search(m.group(2)):
                        out.append("%s %s (l.%d)" % (m.group(1), m.group(2).strip(), i + 1))
                print("  %d: %s" % (r, " | ".join(out[:6]) if out else "-"))
            else:
                n = sum(1 for l in allv[r] if rx.search(re.sub(r"\s+", " ", l)))
                print("  %d: %d" % (r, n))


main()
