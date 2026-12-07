#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Writes tools/lpddr5/mutation-targets.txt: every limit of the LPDDR5 checker the mutation runner offsets.

Line format: label|spec; `spec` is the LPDDR5_MUTATE value without its delta (crates/lpddr5/src/mutation.rs):
  param:<Timings name>   the resolved nCK value of a Timings entry as the checker sees it
  rule:<Rule name>       the final nCK limit handed to the checker for that rule (derived limits included)
  lit:<key>              a limit that is a literal in the checker (initialization counts, refresh counts, windows)
Usage: python3 -I tools/lpddr5/gen_mutation_targets.py > tools/lpddr5/mutation-targets.txt
"""
import re
import sys

root = __file__.rsplit('/tools/', 1)[0]
gen = open(f'{root}/crates/lpddr5/src/generated.rs').read()
src = ''.join(open(f'{root}/crates/lpddr5/src/{f}').read() for f in ('device.rs', 'exec.rs', 'power.rs', 'train.rs', 'modereg.rs', 'burst.rs', 'odt.rs'))
rules = open(f'{root}/crates/lpddr5/src/rules.rs').read()
timing = open(f'{root}/crates/lpddr5/src/timing.rs').read()

names = set()
for m in re.finditer(r'\("(t[A-Za-z0-9_]+|PRECHARGE[A-Za-z-]*)", Lim', gen):
    names.add(m.group(1))
for m in re.finditer(r'\(\d+, "(t[A-Za-z0-9_]+)"', gen):
    names.add(m.group(1))
for m in re.finditer(r't\.map\.insert\("([A-Za-z0-9_]+)"', timing):
    names.add(m.group(1))
for m in re.finditer(r'"(t[A-Za-z0-9_]+)"', src):
    if m.group(1) in names:
        pass
used = set()
for m in re.finditer(r'(?:nck|pristine)\("([A-Za-z0-9_]+)"\)', src):
    used.add(m.group(1))
used |= {'tRCD', 'tRCD_WR', 'tWCK2DQO_LF', 'tWCK2DQO_HF'}
names = sorted(n for n in names | used if n in used)

rl = []
for m in re.finditer(r'=> \("([A-Za-z0-9_()]+)",', rules):
    rl.append(m.group(1))
lits = sorted(set(re.findall(r'lit\("([A-Za-z0-9_]+)"', src)))

out = ['# label|spec (the LPDDR5_MUTATE value without the delta)']
for n in names:
    out.append(f'{n}|param:{n}')
for r in rl:
    out.append(f'{r}|rule:{r}')
for k in lits:
    out.append(f'{k}|lit:{k}')
print('\n'.join(out))
