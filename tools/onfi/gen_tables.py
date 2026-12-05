#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Extract the ONFI timing-mode tables from the text extract of the specification into docs/ref/onfi/timing.toml and generate
crates/onfi/src/generated.rs.   Usage: gen_tables.py [--spec FILE] [--toml OUT] [--rs OUT]
Tables read (ONFI 5.2): 4-72/4-73 SDR, 4-74 NV-DDR, 4-75/4-76/4-77/4-79 NV-DDR2/NV-DDR3. Values are exact decimals converted to
integer picoseconds (time units) or integer micro-units of tCK / tDSC / tRC / UI (relative units); nothing is rounded."""
import argparse, re
from decimal import Decimal

SPEC = '/mnt/ssd/carc-models-specs/onfi/ONFI_5_2_Rev1.0.txt'
# (iface, start regex, end regex (the table caption, printed BELOW its table), modes or None = read the Mode headers).
# Searched in order; a block starts at the first match of its start regex after the previous block's end, so renumbering the
# extract cannot silently shift a table: every anchor must be found.
BLOCKS = [('sdr', r'^\s*Parameter\s+Mode 0\s+Mode 1\s+Mode 2\s+Unit', r'Table 4-72 SDR Timing Modes', [0, 1, 2]),
          ('sdr', r'^\s*Mode 4\s+Mode 5', r'Table 4-73 SDR Timing Modes', [3, 4, 5]),
          ('nvddr', r'^\s*Parameter\s+Mode 0\s+Mode 1\s+Mode 2\s+Mode 3\s+Mode 4\s+Mode 5\s+Unit', r'Table 4-74 NV-DDR Timing Modes', [0, 1, 2, 3, 4, 5]),
          ('ddr2c', r'Constant Timing Parameter Values', r'Table 4-75 NV-DDR2', [-1]),
          ('ddr2j', r'Timing Mode Specific Values \(Modes 0-3\)', r'Table 4-76 NV-DDR2', None),
          ('ddr2k', r'Constant Timing Parameter Values', r'Timing Mode Specific Values \(Modes 0-3\)', [-1]),
          ('ddr2i', r'Timing Mode Specific Values \(Modes 0-3\)', r'Table 4-77 NV-DDR2', None),
          ('ddr2k', r'^\s+Min\s+Max\s+Unit', r'Timing Mode Specific Values \(Modes 0-3\)', [-1]),
          ('ddr2o', r'Timing Mode Specific Values \(Modes 0-3\)', r'Table 4-79 NV-DDR2', None)]
NUM = re.compile(r'^-?\d+(\.\d+)?$')
DASH = {'—', '-', 'NA', '–'}
UNITS = {'ns': 1000, 'Ns': 1000, 'µs': 1_000_000, 'us': 1_000_000, 'ms': 1_000_000_000}
REL = {'tCK': 'tck', 'tDSC(avg)': 'tdsc', 'tDSC': 'tdsc', 'tRC(avg)': 'trc', 'UI': 'ui'}


def tok_is_val(t):
    return bool(NUM.match(t)) or t in DASH or t.startswith('~')


def parse(lines, iface, rows, rejects, modes):
    md_free = modes is None
    for raw in lines:
        l = raw.rstrip().replace('tDSC (avg)', 'tDSC(avg)')
        if not l.strip():
            continue
        if re.search(r'Mode\s+\d+', l) and md_free and 'tDQ' not in l and 'tJIT' not in l and not l.strip().startswith('t'):
            modes = [int(x) for x in re.findall(r'Mode\s+(\d+)', l)]
            continue
        if re.match(r'\s*(Table|NOTE|\d+\.)', l):
            continue
        t = l.split()
        if not t or not t[0].startswith(('t', 'd')):
            continue
        i = next((k for k in range(1, len(t)) if tok_is_val(t[k])), None)
        if i is None:
            rejects.append((iface, 'NOVALUE ' + l.strip()))
            continue
        name = re.sub(r'\)\s*\d$', ')', ' '.join(t[:i]))
        if name.startswith('tJIT'):
            name = name.replace(' (', '(')
        vals = t[i:]
        unit = vals[-1] if vals[-1] in UNITS or vals[-1] in REL else None
        if unit is None:
            rejects.append((iface, l.strip()))
            continue
        vals = vals[:-1]
        mm = modes
        if mm is not None and name.endswith(')') and len(vals) == 2 * len(mm) + 1:
            vals = vals[1:]
        if mm is None or len(vals) != 2 * len(mm):
            rejects.append((iface, l.strip()))
            continue
        for k, md in enumerate(mm):
            rows.append(dict(iface=iface, mode=md, name=name, min=vals[2 * k], max=vals[2 * k + 1], unit=unit))


def conv(v, unit):
    if v in DASH:
        return None
    if '/' in v:
        return None  # tRST (three maxima) is a constant of spec.rs
    v = v.lstrip('~')
    if unit in UNITS:
        try:
            return int(Decimal(v) * UNITS[unit]), 'ps'
        except Exception:
            raise SystemExit('bad value %r unit %r' % (v, unit))
    return int(Decimal(v) * 1_000_000), REL[unit]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--spec', default=SPEC)
    ap.add_argument('--toml', default='docs/ref/onfi/timing.toml')
    ap.add_argument('--rs', default='crates/onfi/src/generated.rs')
    a = ap.parse_args()
    L = open(a.spec, encoding='utf-8').read().split('\n')
    rows, rejects = [], []
    pos = 0
    for iface, sre, ere, md in BLOCKS:
        s = next((i for i in range(pos, len(L)) if re.search(sre, L[i])), None)
        e = next((i for i in range(s + 1, len(L)) if re.search(ere, L[i])), None) if s is not None else None
        if s is None or e is None:
            raise SystemExit('anchor not found: %s %r %r (searching from line %d)' % (iface, sre, ere, pos + 1))
        print('block', iface, 'lines', s + 1, e + 1)
        parse(L[s:e], iface, rows, rejects, md)
        pos = e
    out = ['# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from ONFI 5.2 for internal use; the specification is not reproduced.',
           '# Generated by tools/onfi/gen_tables.py. min/max keep the printed text; "-" is a dash (no limit).',
           'rejects = [']
    for i, r in rejects:
        out.append('  "%s: %s",' % (i, r.replace('"', "'")))
    out.append(']\n')
    rs = ['// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.',
          '// Generated by tools/onfi/gen_tables.py from ONFI 5.2 Tables 4-72..4-79. Do not edit.',
          'use crate::spec::{Row, Unit::*};', '', 'pub static ROWS: &[Row] = &[']
    umap = {'ps': 'Ps', 'tck': 'Tck', 'tdsc': 'Tdsc', 'trc': 'Trc', 'ui': 'Ui'}
    f = lambda c: 'None' if c is None else 'Some((%d, %s))' % (c[0], umap[c[1]])
    for r in rows:
        mn = conv(r['min'], r['unit'])
        mx = conv(r['max'], r['unit'])
        out += ['[[param]]', 'iface = "%s"' % r['iface'], 'mode = %d' % r['mode'], 'name = "%s"' % r['name'],
                'min = "%s"' % r['min'], 'max = "%s"' % r['max'], 'unit = "%s"' % r['unit'], '']
        rs.append('    Row { iface: "%s", mode: %d, name: "%s", min: %s, max: %s },' % (r['iface'], r['mode'], r['name'], f(mn), f(mx)))
    rs.append('];')
    open(a.toml, 'w').write('\n'.join(out))
    open(a.rs, 'w').write('\n'.join(rs) + '\n')
    print('rows', len(rows), 'rejects', len(rejects))
    for i, r in rejects:
        print('REJECT', i, r)


if __name__ == '__main__':
    main()
