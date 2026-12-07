#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Render docs/ref/usb4/mutation-report.md from the TSV `tools/usb4/mutate.sh` writes (label, mutant, status, killed-by).

Usage: mutate_report.py <mutants.tsv> > docs/ref/usb4/mutation-report.md
"""
import sys


def main():
    rows = [l.rstrip('\n').split('\t') for l in open(sys.argv[1]) if l.strip()]
    lim = sorted([r for r in rows if not r[0].startswith('off:')], key=lambda r: r[0])
    off = [r for r in rows if r[0].startswith('off:')]
    st = lambda s: sum(1 for r in rows if r[2] == s)
    names = sorted({r[0].rsplit(':', 1)[0] for r in lim})
    print('# USB4 checker mutation report\n')
    print('Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.\n')
    print(f'`tools/usb4/mutate.sh` on the final tree: {len(names)} hooked limits shifted by +1 and -1 and all {len(off)} rules switched off one at a time, every test binary under')
    print('`prlimit --as=8589934592 -- timeout 900` (the un-mutated binaries pass under the same wrapper first; a kill by the cap or the timeout counts as killed).')
    print(f'Result: {len(rows)} mutants, {st("killed")} killed, {st("survived")} survived, {st("na")} not reached. Unexplained survivors: {st("survived") + st("na")}.\n')
    print('## Limit mutants\n')
    print('| mutant | killed by |')
    print('|---|---|')
    for r in lim:
        print(f'| `{r[0]}` | {r[3] if r[3] else r[2]} |')
    print('\n## Rule mutants\n')
    k = sum(1 for r in off if r[2] == 'killed')
    by = sorted({r[3].split(':')[0] for r in off if r[2] == 'killed'})
    print(f'All {k} of {len(off)} `off:<rule>` mutants are killed ({", ".join("`" + b + "`" for b in by)}): the exhaustive negative test of a rule fails when the checker drops its report.')
    bad = [r for r in off if r[2] != 'killed']
    for r in bad:
        print(f'* `{r[0]}`: {r[2]}')


if __name__ == '__main__':
    main()
