#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""The fault table of the P-tile reference application: each entry is a value of rtl/ptile_ref's FAULT parameter that makes the
application break one rule of docs/ref/intel_ptile_rules.md; a run with it must end with `PTILE-CHK <rule>` (never a timeout).
Usage: faults.py --list | --id <name> | --rule <name> | --args <name>"""
import sys

# name: (FAULT value, rule, extra run plusargs)
FAULTS = {
    'extra-data-cycle': (1, 'PT-FR-07', ''),
    'valid-not-ready': (2, 'PT-RD-01', '+PTILE_TX_STALL=9,4'),
    'gap-in-tlp': (3, 'PT-RD-02', ''),
    'over-mps': (4, 'PT-ID-03', ''),
    'tag-reuse': (5, 'PT-ID-02', ''),
    'bad-function': (9, 'PT-ID-01', ''),
}

if __name__ == '__main__':
    a = sys.argv[1:]
    if a == ['--list']:
        print('\n'.join(FAULTS))
    elif len(a) == 2 and a[1] in FAULTS and a[0] in ('--id', '--rule', '--args'):
        print({'--id': FAULTS[a[1]][0], '--rule': FAULTS[a[1]][1], '--args': f'+PTILE_FAULT={FAULTS[a[1]][0]} {FAULTS[a[1]][2]}'.strip()}[a[0]])
    else:
        print(__doc__, file=sys.stderr)
        raise SystemExit(1)
