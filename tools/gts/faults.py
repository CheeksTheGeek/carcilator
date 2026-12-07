#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""The fault table of the GTS reference application: each entry is a value of `+GTS_FAULT=<n>` of rtl/gts_ref (101..) or of `+FTILE_FAULT`-style parameters of the device it wraps
(rtl/ptile_ref `+PTILE_FAULT=<n>`, 4 = payload above Max Payload Size, 5 = a tag reused) that makes it break one rule of docs/ref/intel_gts_rules.md; a run with it must end with
`GTS-CHK <rule>`. Exactly one rule per fault.

Usage: faults.py --list | --id NAME | --rule NAME | --args NAME | --host NAME | --tag NAME | --tags
"""
import sys

# name: (kind, number, rule, extra plusargs, host program, binary tag)   kind: 'g' = +GTS_FAULT, 'p' = +PTILE_FAULT
FAULTS = {
    'tkeep-hole': ('g', 101, 'GT-AX-02', '', 'dma_e2e', 'g4x8'),
    'header-cut-short': ('g', 102, 'GT-AX-03', '', 'dma_e2e', 'g4x8'),
    'extra-bytes': ('g', 103, 'GT-AX-04', '', 'dma_e2e', 'g4x8'),
    'reserved-bit': ('g', 104, 'GT-AX-05', '', 'dma_e2e', 'g4x8'),
    'prefix-without-present': ('g', 105, 'GT-AX-06', '', 'dma_e2e', 'g4x8'),
    'beat-withdrawn': ('g', 106, 'GT-AX-01', '+GTS_TX_STALL=9,4', 'dma_e2e', 'g4x8'),
    'flr-completed-twice': ('g', 107, 'GT-FL-02', '', 'ptile_flr', 'g4x8'),
    'flr-wrong-function': ('g', 108, 'GT-FL-04', '', 'ptile_flr', 'g4x8'),
    'csr-address-changed': ('g', 109, 'GT-CS-02', '', 'dma_e2e', 'g4x8'),
    'over-mps': ('p', 4, 'GT-ID-03', '', 'dma_e2e', 'g4x8'),
    'tag-reuse': ('p', 5, 'GT-ID-02', '', 'dma_e2e', 'g4x8'),
    'bad-function': ('p', 9, 'GT-ID-01', '', 'dma_e2e', 'g4x8'),
}
EXTRA = {
    'flr-never-completed': ('', 'GT-FL-03', '+GTS_FLR_LIMIT=6000', 'ptile_flr', 'g4x8_noflr'),
}


def arg(name, key):
    if name in FAULTS:
        k, n, rule, extra, host, tag = FAULTS[name]
        return {'--id': n, '--rule': rule, '--args': (f'+GTS_FAULT={n}' if k == 'g' else f'+PTILE_FAULT={n}') + (' ' + extra if extra else ''), '--host': host, '--tag': tag}[key]
    _, rule, extra, host, tag = EXTRA[name]
    return {'--id': 0, '--rule': rule, '--args': extra, '--host': host, '--tag': tag}[key]


if __name__ == '__main__':
    a = sys.argv[1:]
    if a[0] == '--list':
        print('\n'.join(list(FAULTS) + list(EXTRA)))
    elif a[0] == '--tags':
        print(' '.join(sorted({v[5] for v in FAULTS.values()} | {v[4] for v in EXTRA.values()})))
    else:
        print(arg(a[1], a[0]))
