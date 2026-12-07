#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Classify the survivors of a mutate.sh run: usage classify_survivors.py <mut.tsv>.

A survivor is EXPLAINED only when the mutant is proven equivalent over the integer-ps domain of the model; everything else is an OPEN GAP. The one proof
needed so far: `rule:tWL_big:+1/-1` (WL x tCK >= 5 ns for WL 6 and 7, Table 21 note 41). The mutant limit differs from the real one only for a product
of exactly 5000 (+1) or 4999 (-1) ps; tCK is a whole number of ps and WL is 6 or 7, so such a product exists only when 6 or 7 divides it."""
import sys

rows = [l.rstrip('\n').split('\t') for l in open(sys.argv[1])]
cnt = {}
for r in rows:
    cnt[r[2]] = cnt.get(r[2], 0) + 1
print('status counts:', cnt)


def twl_big_equivalent(delta):
    # +1: limit 5001: differs from 5000 only for a product of exactly 5000; -1: limit 4999: only for a product of exactly 4999
    p = 5000 if delta > 0 else 4999
    return not any(p == wl * tck for wl in (6, 7) for tck in range(1, 30000))


explained, gaps = [], []
for r in rows:
    if r[2] != 'survived':
        continue
    spec = r[1]
    if spec.startswith('rule:tWL_big:') and twl_big_equivalent(int(spec.rsplit(':', 1)[1])):
        explained.append((spec, 'no integer tCK gives WL x tCK = %d for WL 6 or 7' % (5000 if spec.endswith('+1') else 4999)))
    else:
        gaps.append(spec)
print(f'survivors: {len(explained)} explained (equivalent mutants), {len(gaps)} open gaps')
for e in explained:
    print('explained:', e[0], '-', e[1])
for g in gaps:
    print('OPEN GAP:', g)
sys.exit(1 if gaps else 0)
