#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Classify the survivors of a mutate.sh run: usage classify_survivors.py <mut.tsv> <repo root>.

A surviving `param:<row>` mutant whose row name is never read by the checker sources (exec / device / lane / train) is an EQUIVALENT mutant (the row is
documentation, a mode constant or a limit the model does not check); every other survivor is an OPEN GAP (the checker reads the limit but no test
pins it)."""
import re
import sys

tsv, root = sys.argv[1], sys.argv[2]
src = ''.join(open(f'{root}/crates/gddr6/src/{f}.rs').read() for f in ('exec', 'device', 'lane', 'train'))
used = set(re.findall(r'"([A-Za-z0-9_]+)"', src))
rows = [l.rstrip('\n').split('\t') for l in open(tsv)]
cnt = {}
for r in rows:
    cnt[r[2]] = cnt.get(r[2], 0) + 1
eq, gap = [], []
for r in rows:
    if r[2] != 'survived':
        continue
    if r[1].startswith('param:') and r[1].split(':')[1] not in used:
        eq.append(r[1])
    else:
        gap.append(r[1])
print('status counts:', cnt)
print(f'survivors: {len(eq)} equivalent (row never read by the checker), {len(gap)} open gaps')
print('--- open gaps')
for g in gap:
    print(g)
