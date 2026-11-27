#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Replace the timing localparams of a generated ddr4_params.svh by the hand-typed ones of a hand_<grade>_<width>.svh and report every
difference between the two (a difference is either a table error or a hand-typing error: the report is the cross-check).

Usage: apply_hand.py <ddr4_params.svh> <hand.svh>     (rewrites the first file in place; prints `HAND vs TABLE` lines to stdout)
"""
import re
import sys

gen_path, hand_path = sys.argv[1], sys.argv[2]
pat = re.compile(r'^\s*localparam int (P_[A-Z0-9_]+)\s*=\s*(-?\d+);')
hand = {}
for line in open(hand_path):
    m = pat.match(line)
    if m:
        hand[m.group(1)] = int(m.group(2))
out = []
seen = set()
diffs = 0
for line in open(gen_path):
    m = pat.match(line)
    if m and m.group(1) in hand:
        name, gv = m.group(1), int(m.group(2))
        seen.add(name)
        hv = hand[name]
        if hv != gv:
            diffs += 1
            print(f'HAND vs TABLE: {name}: hand-typed {hv} nCK, generated from the ddr4 tables {gv} nCK')
        out.append(f'localparam int {name} = {hv};  // hand-typed (tools/ddr4/{hand_path.split("/")[-1]}); table value {gv}\n')
    else:
        out.append(line)
missing = sorted(set(hand) - seen)
if missing:
    print('HAND: names not in the generated include: ' + ' '.join(missing))
open(gen_path, 'w').writelines(out)
print(f'HAND: {len(seen)} timing values replaced, {diffs} differ from the table-derived ones')
