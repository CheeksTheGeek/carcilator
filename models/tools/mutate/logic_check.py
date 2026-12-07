#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Gate of the logic mutation runs: every row of the result TSVs (tools/mutate/logic.py) is KILLED, CFAIL (does not compile) or SURVIVED with an explanation.

  tools/mutate/logic_check.py results.tsv [more-results.tsv ...] explained.tsv

`explained.tsv` rows: `file<TAB>line<TAB>mutation-regex<TAB>category<TAB>reason`. A survivor is explained when a row matches its file, line and mutation (the regex is a full match of
`kind:change`, the last fields of the mutant id, e.g. `lit:0->1@28`; `.*` for every mutation of the line).
Exit 1 and the list of unexplained survivors otherwise; also fails on a row that explains nothing (stale)."""
import re, sys, collections

res = [l.rstrip("\n").split("\t") for f in sys.argv[1:-1] for l in open(f) if l.strip() and not l.startswith("#")]
exp = [l.rstrip("\n").split("\t") for l in open(sys.argv[-1]) if l.strip() and not l.startswith("#")]
used = [0] * len(exp)
cnt = collections.Counter(r[5] for r in res)
bad = []
for r in res:
    if r[5] != "SURVIVED":
        continue
    ok = False
    mut = r[0].split(":", 2)[2]
    for i, e in enumerate(exp):
        if e[0] == r[1] and int(e[1]) == int(r[2]) and re.fullmatch(e[2], mut):
            used[i] += 1
            ok = True
    if not ok:
        bad.append(r)
for r in bad:
    print("UNEXPLAINED", r[0], r[4])
stale = [e for e, u in zip(exp, used) if not u]
for e in stale:
    print("STALE explanation", e[:3])
print(dict(cnt), "unexplained", len(bad), "stale", len(stale), "categories", dict(collections.Counter(e[3] for e in exp)))
sys.exit(1 if bad or stale else 0)
