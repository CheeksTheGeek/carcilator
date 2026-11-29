#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""The fault table of the P-tile reference application: each entry is a value of rtl/ptile_ref's FAULT parameter that makes the
application break one rule of docs/ref/intel_ptile_rules.md; a run with it must end with `PTILE-CHK <rule>` (never a timeout).
Usage: faults.py --list | --id <name> | --rule <name> | --args <name> | --host <name>"""
import sys

# name: (FAULT value, rule, extra run plusargs, host program)
FAULTS = {
    'extra-data-cycle': (1, 'PT-FR-07', '', 'dma_e2e'),
    'valid-not-ready': (2, 'PT-RD-01', '+PTILE_TX_STALL=9,4', 'dma_e2e'),
    'gap-in-tlp': (3, 'PT-RD-02', '', 'dma_e2e'),
    'over-mps': (4, 'PT-ID-03', '', 'dma_e2e'),
    'tag-reuse': (5, 'PT-ID-02', '', 'dma_e2e'),
    'bad-function': (9, 'PT-ID-01', '', 'dma_e2e'),
    'short-intx': (11, 'PT-IN-01', '', 'ptile_intx'),
    'intx-with-msi': (12, 'PT-IN-02', '', 'dma_e2e'),
    'msi-vector-beyond-mme': (13, 'PT-IN-04', '', 'dma_e2e'),
    'flr-completed-held': (14, 'PT-FL-03', '', 'flr_only'),
    'tag10-not-enabled': (16, 'PT-ID-06', '', 'dma_e2e'),
    'bad-prefix': (17, 'PT-FR-08', '+PTILE_PREFIX=2', 'dma_e2e'),
    'msi-while-disabled': (15, 'PT-IN-02', '', 'ptile_msi_off'),
}

if __name__ == '__main__':
    a = sys.argv[1:]
    if a == ['--list']:
        print('\n'.join(FAULTS))
    elif len(a) == 2 and a[1] in FAULTS and a[0] in ('--id', '--rule', '--args', '--host'):
        print({'--id': FAULTS[a[1]][0], '--rule': FAULTS[a[1]][1], '--args': f'+PTILE_FAULT={FAULTS[a[1]][0]} {FAULTS[a[1]][2]}'.strip(), '--host': FAULTS[a[1]][3]}[a[0]])
    else:
        print(__doc__, file=sys.stderr)
        raise SystemExit(1)
