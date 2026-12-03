#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Generate rtl/eth_ref/eth_ml_tx.sv from tools/eth/eth_ml_tx.sv.tpl: the lane marker tables (Tables 82-2 and 82-3) are taken from crates/eth/src/mlpcs.rs so that the Rust
model and the SystemVerilog reference are written from one table (the encodings were typed once from the standard; the unit tests check the Rust table against the examples of
82.2.7 and the SystemVerilog reference is checked against the Rust checker by the Carcilator runs).

Usage: gen_ml.py [--check]   (with --check: exit 1 when the committed file differs)
"""
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
src = (ROOT / 'crates/eth/src/mlpcs.rs').read_text()


def table(name):
    m = re.search(r'pub const %s:[^=]*=\s*(\[.*?\]);' % name, src, re.S)
    return re.findall(r'\[0x([0-9A-F]{2}), 0x([0-9A-F]{2}), 0x([0-9A-F]{2})\]', m.group(1))


def sv_case(rows):
    return '\n'.join("          %d: am_m = 24'h%s%s%s;" % (i, r[2], r[1], r[0]) for i, r in enumerate(rows))


bad = False
for name in ('eth_ml_tx', 'eth_ml_rx'):
    tpl = (ROOT / f'tools/eth/{name}.sv.tpl').read_text()
    out = tpl.replace('@AM100@', sv_case(table('AM100'))).replace('@AM40@', sv_case(table('AM40')))
    dst = ROOT / f'rtl/eth_ref/{name}.sv'
    if '--check' in sys.argv:
        if not dst.exists() or dst.read_text() != out:
            print(f'rtl/eth_ref/{name}.sv is out of date: run tools/eth/gen_ml.py')
            bad = True
        else:
            print(f'{name}.sv is current')
    else:
        dst.write_text(out)
sys.exit(1 if bad else 0)
