#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Writes tools/gddr4/mutation-targets.txt: every limit of the GDDR4 checker the mutation runner offsets (crates/gddr4/src/mutation.rs).

Line format: label|spec (spec = the GDDR4_MUTATE value without its delta):
  rule:<timing.toml id>   the resolved limit of a timing parameter (nck_of / ps_m / au64 in timing.rs)
  lit:<key>               a literal limit in the checker (device.rs `adj_lit`)
"""
import re
import sys

root = sys.argv[1] if len(sys.argv) > 1 else '.'
timing = open(f'{root}/crates/gddr4/src/timing.rs').read()
device = open(f'{root}/crates/gddr4/src/device.rs').read()
ids = sorted(set(re.findall(r'(?:nck_of|ps_m)\("(\w+)"', timing)) | set(re.findall(r'au64\(\s*m,\s*"(\w+)"', timing)))
lits = sorted(set(re.findall(r'adj_lit\("(\w+)"', device)))
out = ['# label|GDDR4_MUTATE spec without the delta']
for i in ids:
    out.append(f'{i}|rule:{i}')
for k in lits:
    out.append(f'lit.{k}|lit:{k}')
open(f'{root}/tools/gddr4/mutation-targets.txt', 'w').write('\n'.join(out) + '\n')
print(len(out) - 1, 'targets')
