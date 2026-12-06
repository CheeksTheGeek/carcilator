#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Gate of the source level mutation of crates/ufs: reads the result TSVs of tools/ufs/mutate_src.sh (docs/ref/ufs/mutation/*.tsv, columns of
tools/mutate/mutate.py: id, file, line, kind, ..., status in column 8) and tools/ufs/mutation-explained-src.tsv (id <TAB> clause or argument),
prints the counts and fails when a SURVIVED / TIMEOUT mutant has no explanation (a mutant killed by the memory cap or the timeout is counted apart,
never as a test kill: it is listed as `cap` and needs an explanation as well).
Usage: tools/ufs/mutation_check.py [results.tsv ...]   (default: docs/ref/ufs/mutation/*.tsv)"""
import glob, os, sys

ROOT = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".."))
files = sys.argv[1:] or sorted(glob.glob(os.path.join(ROOT, "docs/ref/ufs/mutation/*.tsv")))
expl = {}
p = os.path.join(ROOT, "tools/ufs/mutation-explained-src.tsv")
if os.path.exists(p):
    for l in open(p):
        if l.strip() and not l.startswith("#"):
            k, _, why = l.rstrip("\n").partition("\t")
            expl[k] = why
tot = {"KILLED": 0, "SURVIVED": 0, "CFAIL": 0, "TIMEOUT": 0, "cap": 0}
bad = []
seen = set()
for f in files:
    for l in open(f):
        c = l.rstrip("\n").split("\t")
        if len(c) < 8:
            continue
        mid, st, by = c[0], c[7], (c[8] if len(c) > 8 else "")
        if mid in seen:
            continue
        seen.add(mid)
        if st == "KILLED" and by.startswith("cap-timeout"):
            tot["cap"] += 1
            if mid not in expl:
                bad.append((mid, "cap/timeout kill without an explanation"))
            continue
        tot[st] = tot.get(st, 0) + 1
        if st in ("SURVIVED", "TIMEOUT", "SURVIVED1") and mid not in expl:
            bad.append((mid, st))
print("mutants:", len(seen), " ".join(f"{k}={v}" for k, v in tot.items()))
stale = [k for k in expl if k not in seen]
print(f"explained: {len(expl)} (stale ids: {len(stale)})")
for mid, why in bad[:50]:
    print("UNEXPLAINED", why, mid)
print("unexplained:", len(bad))
sys.exit(1 if bad or not seen else 0)
