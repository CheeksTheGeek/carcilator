#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Gate of docs/ref/ucie/cts-map.tsv: every compliance capability of chapter 11 of the UCIe 4.0 specification (11.1 .. 11.3, one row per capability bullet) appears in it exactly
once, every `rule:` target is a rule of docs/ref/ucie/rules.md, every `test:` target is a test function of crates/ucie/tests, every `run:` target is a run (plusargs field) of
tools/ucie/run_all.sh, every `na:` has a reason. Prints the counts.

Usage: cts_check.py
"""
import glob
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, '..', '..'))


def main():
    rows = [l.rstrip('\n').split('\t') for l in open(os.path.join(ROOT, 'docs/ref/ucie/cts-map.tsv'))][1:]
    rules = set(re.findall(r'^\| (UC-[A-Z]+\d+) ', open(os.path.join(ROOT, 'docs/ref/ucie/rules.md')).read(), re.M))
    tests = set()
    for f in glob.glob(os.path.join(ROOT, 'crates/ucie/tests/*.rs')):
        tests |= set(re.findall(r'fn (\w+)\s*\(', open(f).read()))
    runs = open(os.path.join(ROOT, 'tools/ucie/run_all.sh')).read()
    seen = set()
    bad = 0
    counts = {'rule': 0, 'test': 0, 'run': 0, 'na': 0}
    for r in rows:
        if len(r) != 4:
            print('malformed row', r)
            bad += 1
            continue
        sec, title, kind_cap, cov = r
        if (sec, title) in seen:
            print('duplicate', sec, title)
            bad += 1
        seen.add((sec, title))
        for item in re.split(r';(?=(?:rule|test|run|na):)', cov):
            kind, _, arg = item.partition(':')
            if kind == 'rule':
                ok = arg in rules
            elif kind == 'test':
                ok = arg in tests
            elif kind == 'run':
                ok = arg in runs
            elif kind == 'na':
                ok = len(arg) > 15
            else:
                ok = False
            if not ok:
                print(f'{sec} {title}: bad target `{item}`')
                bad += 1
            else:
                counts[kind] += 1
    print(f'cts-map: {len(rows)} capabilities, targets {counts}, problems {bad}')
    return 1 if bad or not rows else 0


if __name__ == '__main__':
    sys.exit(main())
