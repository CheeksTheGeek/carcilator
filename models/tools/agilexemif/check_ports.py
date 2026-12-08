#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Re-checks a generated Agilex shell against the port table of its guide, in both directions.

Usage: check_ports.py <shell.sv> <config>     (config as gen_shell.py)
The expected set is rebuilt here from docs/ref/memshell/<family>-emif-ports.json (the guide's own interface tables: names and directions of the DDR4 / DDR5 section) plus
the declared extras (agx_widths.EXTRA); the shell's port list is parsed from its module header. A port that is missing, extra, of another direction or of another width
(widths: agx_widths.py) is an error (exit 1); the number of ports compared is printed (a check that compares nothing fails).
"""
import json
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import agx_widths as W  # noqa: E402

CONFIGS = {'agx5_ddr4': ('agilex5', 'DDR4'), 'agx5_ddr5': ('agilex5', 'DDR5'), 'agx7m_ddr4': ('agilex7m', 'DDR4'), 'agx7m_ddr5': ('agilex7m', 'DDR5'),
           'agx5_lpddr5': ('agilex5', 'LPDDR5'), 'agx7m_lpddr5': ('agilex7m', 'LPDDR5'), 'agx5_lpddr4': ('agilex5', 'LPDDR4'),
           'agx7fi_ddr4': ('agilex7fi', 'DDR4')}
JSON = {'agilex5': 'agilex5-emif-ports.json', 'agilex7m': 'agilex7m-emif-ports.json', 'agilex7fi': 'agilex7fi-emif-ports.json'}


def expected(config):
    fam, mem = CONFIGS[config]
    J = json.load(open(os.path.join(HERE, '..', '..', 'docs', 'ref', 'memshell', JSON[fam])))['ports']
    axi = W.axi(fam) if fam != 'agilex7fi' else {}
    e = {}
    for r in J:
        if r['memory'] != mem:
            continue
        n = r['port']
        if fam == 'agilex7fi':
            e[n] = (r['dir'], W.fi_width(n))
            continue
        m = re.fullmatch(r's\d_axi4_(\w+)', n)
        w = None
        if m and m.group(1) in axi:
            w = axi[m.group(1)]
        elif re.fullmatch(r'mem_(\d_)?(\w+)', n):
            tab = W.MEM_W[mem]
            w = tab.get(re.fullmatch(r'mem_(\d_)?(\w+)', n).group(2), 1)
        elif re.fullmatch(r's\d_axi4lite_(\w+)', n):
            w = {'awaddr': 32, 'araddr': 32, 'wdata': 32, 'wstrb': 4, 'awprot': 3, 'arprot': 3, 'bresp': 2, 'rdata': 32, 'rresp': 2}.get(re.fullmatch(r's\d_axi4lite_(\w+)', n).group(1), 1)
        else:
            w = 1
        e[n] = (r['dir'], w)
    for n, d, w in W.EXTRA.get((fam, mem), []):
        e[n] = (d, w)
    return e


def parse(path):
    text = open(path).read()
    m = re.search(r'module\s+\w+\s*#\(.*?\)\s*\((.*?)\);', text, re.S)
    got = {}
    for line in m.group(1).split('\n'):
        p = re.match(r'\s*(input|output|inout)\s*(?:\[(\d+):0\])?\s*(\w+)\s*,?\s*$', line)
        if p:
            got[p.group(3)] = (p.group(1), int(p.group(2)) + 1 if p.group(2) else 1)
    return got


def check(path, config):
    exp, got = expected(config), parse(path)
    bad = []
    for n in sorted(set(exp) | set(got)):
        if n not in got:
            bad.append(f'missing port {n}')
        elif n not in exp:
            bad.append(f'extra port {n}')
        elif got[n] != exp[n]:
            bad.append(f'{n}: shell {got[n]}, guide {exp[n]}')
    return bad, len(exp)


if __name__ == '__main__':
    bad, n = check(sys.argv[1], sys.argv[2])
    if n < (96 if sys.argv[2] == 'agx7fi_ddr4' else 55):
        bad.append(f'only {n} ports compared')
    print(f'check_ports {sys.argv[2]}: {n} ports compared, {len(bad)} differences')
    for b in bad:
        print('  ' + b)
    sys.exit(1 if bad else 0)
