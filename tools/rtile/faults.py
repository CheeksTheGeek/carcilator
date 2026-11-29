#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""The fault table of the R-tile reference application: each entry is a value of rtl/rtile_ref's FAULT parameter that makes the
application break one rule of docs/ref/intel_rtile_rules.md; a run with it must end with `RTILE-CHK <rule>` (never a timeout).
Usage: faults.py --list | --id <name> | --rule <name> | --args <name> | --host <name>"""
import sys

# name: (FAULT value, rule, extra run plusargs, host program)
FAULTS = {
    'extra-data-cycle': (1, 'RT-FR-06', '', 'dma_e2e'),
    'valid-not-ready': (2, 'RT-RD-01', '+RTILE_TX_STALL=80,40', 'dma_e2e'),
    'gap-in-tlp': (3, 'RT-FR-10', '', 'dma_e2e'),
    'over-mps': (4, 'RT-ID-03', '', 'dma_e2e'),
    'tag-reuse': (5, 'RT-ID-02', '', 'dma_e2e'),
    'bad-function': (9, 'RT-ID-01', '', 'dma_e2e'),
    'short-intx': (11, 'RT-IN-01', '', 'ptile_intx'),
    'intx-with-msi': (12, 'RT-IN-02', '', 'dma_e2e'),
    'msi-vector-beyond-mme': (13, 'RT-IN-04', '', 'dma_e2e'),
    'flr-completed-held': (14, 'RT-FL-03', '', 'flr_only'),
    'msi-while-disabled': (15, 'RT-IN-05', '', 'ptile_msi_off'),
    'tag10-not-enabled': (16, 'RT-ID-04', '', 'dma_e2e'),
    'bad-prefix': (17, 'RT-FR-05', '+RTILE_PREFIX=2', 'dma_e2e'),
    'rx-ready-low': (18, 'RT-RD-03', '', 'dma_e2e'),
    'hvalid-not-sop': (20, 'RT-FR-04', '', 'dma_e2e'),
    'reconfig-dropped': (24, 'RT-RC-01', '', 'dma_e2e'),
    'reconfig-pipelined': (25, 'RT-RC-02', '', 'dma_e2e'),
    'rx-update-before-ack': (26, 'RT-CR-02', '', 'dma_e2e'),
    'rx-init-drops-early': (27, 'RT-CR-03', '', 'dma_e2e'),
}

if __name__ == '__main__':
    a = sys.argv[1:]
    if a == ['--list']:
        print('\n'.join(FAULTS))
    elif len(a) == 2 and a[1] in FAULTS and a[0] in ('--id', '--rule', '--args', '--host'):
        print({'--id': FAULTS[a[1]][0], '--rule': FAULTS[a[1]][1], '--args': f'+RTILE_FAULT={FAULTS[a[1]][0]} {FAULTS[a[1]][2]}'.strip(), '--host': FAULTS[a[1]][3]}[a[0]])
    else:
        print(__doc__, file=sys.stderr)
        raise SystemExit(1)
