#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Merge logic.py result files: a later file's row replaces an earlier row of the same mutant id (a re-run of survivors after new tests).  tools/mutate/merge.py base.tsv rerun.tsv ... > out.tsv"""
import sys
rows = {}
order = []
for f in sys.argv[1:]:
    for l in open(f):
        if not l.strip() or l.startswith("#"):
            continue
        k = l.split("\t")[0]
        if k not in rows:
            order.append(k)
        rows[k] = l.rstrip("\n")
for k in order:
    print(rows[k])
