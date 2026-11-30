#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Writes tools/gddr6/mutation-targets.txt: every limit of the GDDR6 checker the mutation runner offsets.

Line format: label|sense|spec (spec = GDDR6_MUTATE value without its delta, see crates/gddr6/src/mutation.rs):
  rule:<Rule name>        the final nCK limit handed to Device::need for that rule
  param:<row>:min|max     a resolved timing.toml cell (rows in MHz are not mutable and are listed in the report as unmutated)
"""
import re
import sys

root = sys.argv[1] if len(sys.argv) > 1 else '.'
names = re.findall(r'^\s+\w+ => \("([^"]+)"', open(f'{root}/crates/gddr6/src/rules.rs').read(), re.M)
rows = {}
cur = None
for line in open(f'{root}/docs/ref/gddr6/timing.toml'):
    m = re.match(r'name = "(.+)"', line)
    if m:
        cur = m.group(1)
        rows.setdefault(cur, {'unit': None, 'min': False, 'max': False})
    m = re.match(r'unit = "(.+)"', line)
    if m and cur:
        rows[cur]['unit'] = m.group(1)
    if cur and re.match(r'min = ', line):
        rows[cur]['min'] = True
    if cur and re.match(r'max = ', line):
        rows[cur]['max'] = True
out = ['# label|sense|GDDR6_MUTATE spec without the delta']
for n in names:
    out.append(f'{n}|min|rule:{n}')
for n, r in rows.items():
    if r['unit'] == 'MHz':
        continue
    for side in ('min', 'max'):
        if r[side]:
            out.append(f'{n}.{side}|{side}|param:{n}:{side}')
open(f'{root}/tools/gddr6/mutation-targets.txt', 'w').write('\n'.join(out) + '\n')
print(len(out) - 1, 'targets')
