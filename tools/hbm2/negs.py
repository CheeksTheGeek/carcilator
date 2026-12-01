#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""The negative-run table of the E2E-HBM2 gate, derived from docs/ref/hbm2/rules.toml (`neg = <n>`: the +NEG id of rtl/hbm2_ref_ctrl).

negs.py list                 one line per NEG id: `<id> <rule id>` (sorted by id)
negs.py check <id>           exit 0 when <id> is an id of the registry, else exit 1 (the gate rejects a bogus id)
negs.py rule <id>            the rule id of a NEG id
negs.py applies <rule> <cfg> exit 0 when the rule can be exercised in the build configuration <cfg>:
                             pc (pseudo channel, bank groups on), legacy (legacy BL2, bank groups on), nobg (legacy BL4, bank groups off),
                             faw (pc with tRRDS / tRRDL lowered so that tFAW is the binding limit)
"""
import sys
import tomllib
from pathlib import Path

HERE = Path(__file__).resolve().parent.parent.parent
REG = tomllib.loads((HERE / 'docs/ref/hbm2/rules.toml').read_text())['rule']
NEGS = sorted((r['neg'], r['id']) for r in REG if r.get('neg', 0))

# rules that only make sense in some configurations (the controller's directed program of that rule needs it)
ONLY = {
    'tRP_imPRE': {'pc'},                 # implicit precharge exists in pseudo channel mode only
    'tRTPS': {'nobg'},                   # tRTPS applies with the bank groups disabled (<= 500 MHz)
    'tRTPL': {'pc', 'legacy'},           # tRTPL applies with the bank groups enabled
    'tFAW': {'faw'},                     # dominated by 4 x tRRDS with the defined-here defaults: needs the lowered tRRD build
    'tRRDL': {'pc', 'legacy'}, 'tRRDS': {'pc', 'legacy'}, 'tCCDL': {'pc', 'legacy'}, 'tCCDS': {'pc', 'nobg'},      # (legacy BL2: tCCDS = 1 nCK, one clock earlier would put two commands in one slot)
    'tWTRL': {'pc', 'legacy'}, 'tWTRS': {'pc', 'legacy'},
    # the IEEE 1500 port negatives are driven by the testbench (`PORT = 1` build)
    'tCKTP': {'port'}, 'tCKTPH': {'port'}, 'tCKTPL': {'port'}, 'tWRSTL': {'port'}, 'tWINIT1': {'port'}, 'tSLREP': {'port'}, 'wsp_protocol': {'port'},
    # the loopback negatives are driven by tb_hbm2_lb.sv (`lb` build; LB(PL) needs the write parity build `lblp`)
    'tSMISR': {'lb'}, 'tCMISR': {'lb'}, 'lb_cmd': {'lb'}, 'lb_both': {'lb'}, 'aword_entry': {'lb'}, 'lb_pl': {'lblp'},
}


def main(a):
    if a[0] == 'list':
        for n, r in NEGS:
            print(n, r)
    elif a[0] == 'check':
        sys.exit(0 if any(str(n) == a[1] for n, _ in NEGS) else 1)
    elif a[0] == 'rule':
        print(dict(NEGS)[int(a[1])])
    elif a[0] == 'applies':
        sys.exit(0 if a[2] in ONLY.get(a[1], {'pc', 'legacy', 'nobg'}) else 1)
    else:
        sys.exit(2)


main(sys.argv[1:])
