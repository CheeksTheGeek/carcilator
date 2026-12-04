#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Gate of docs/ref/usb4/cts-map.tsv: every test description of the compliance test specifications appears in it exactly once (when the specifications are available), every
`rule:` target is a rule of docs/ref/usb4/rules.md, every `test:` target is a test function of crates/usb4/tests or crates/usb4-int/tests, every `run:` target is a plusarg field of a run of
tools/usb4/run_all.sh, every `na:` has a reason. Prints the counts.

Usage: cts_check.py [--specs DIR]
"""
import argparse
import glob
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, '..', '..'))
sys.path.insert(0, HERE)
import cts_extract  # noqa: E402


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--specs', default='/mnt/ssd/carc-models-specs/usb4')
    a = ap.parse_args()
    rows = [l.rstrip('\n').split('\t') for l in open(os.path.join(ROOT, 'docs/ref/usb4/cts-map.tsv'))][1:]
    rules = set(re.findall(r'^\| (U4-[A-Z]+\d+) ', open(os.path.join(ROOT, 'docs/ref/usb4/rules.md')).read(), re.M))
    tests = set()
    for f in glob.glob(os.path.join(ROOT, 'crates/usb4/tests/*.rs')) + glob.glob(os.path.join(ROOT, 'crates/usb4/tests/*/*.rs')) + glob.glob(os.path.join(ROOT, 'crates/usb4-int/tests/*.rs')):
        tests |= set(re.findall(r'fn (\w+)\s*\(', open(f).read()))
    runs = open(os.path.join(ROOT, 'tools/usb4/run_all.sh')).read()
    run_fields = set()
    for m in re.finditer(r'^\s*"(?:base|long)\|(?:PASS|FAIL:[A-Z0-9,-]+)\|([^|"]*)', runs, re.M):
        run_fields.add(m.group(1))
    err = []
    seen = set()
    kinds = {'rule': 0, 'test': 0, 'run': 0, 'na': 0}
    only_na = 0
    for r in rows:
        if len(r) != 4:
            err.append(f'bad row {r}')
            continue
        suite, tid, title, cov = r
        if (suite, tid) in seen:
            err.append(f'duplicate {suite} {tid}')
        seen.add((suite, tid))
        toks = [t.strip() for t in cov.split(';') if t.strip()]
        if not toks:
            err.append(f'{suite} {tid}: nothing')
        if all(t.startswith('na:') for t in toks):
            only_na += 1
        for t in toks:
            k, _, v = t.partition(':')
            if k not in kinds:
                err.append(f'{suite} {tid}: unknown target kind {t}')
                continue
            kinds[k] += 1
            if k == 'rule':
                for x in v.split(','):
                    if x not in rules:
                        err.append(f'{suite} {tid}: no rule {x}')
            elif k == 'test' and v not in tests:
                err.append(f'{suite} {tid}: no test {v}')
            elif k == 'run' and v not in run_fields:
                err.append(f'{suite} {tid}: no run with plusargs {v!r}')
            elif k == 'na' and (len(v) < 12 or v == 'UNMAPPED'):
                err.append(f'{suite} {tid}: reason missing')
    if os.path.isdir(a.specs):
        want = set()
        for suite, f in cts_extract.SUITES:
            for tid in cts_extract.extract(os.path.join(a.specs, f)):
                n, m = tid.split('.')
                want.add((suite, f'{n}.{int(m):03d}'))
        for x in sorted(want - seen):
            err.append(f'test {x} is not in the map')
        for x in sorted(seen - want):
            err.append(f'map has {x}, not in the specifications')
        print(f'compliance tests in the specifications: {len(want)}')
    print(f'map rows: {len(seen)}; targets: {kinds}; tests with no coverage but a reason (na only): {only_na}')
    for e in err:
        print('ERROR', e)
    return 1 if err else 0


if __name__ == '__main__':
    sys.exit(main())
