#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Re-checks a generated shell against the port table of its guide, in both directions.

Usage: check_ports.py <shell.sv> <config>
The expected set is rebuilt here from docs/ref/memshell/<family>-ports.json (Tables 32 and 34 of PG353: names, directions, widths as written, parameters resolved with
the values the generator documents) plus the physical interface of the guide's Figure 1; the shell's own port list is parsed from its module header. A port that is
missing, extra, of another direction or of another width is an error (exit 1); the number of ports compared is printed (a check that compares nothing fails).
"""
import json
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
PARAMS = {'C_S_AXI_ID_WIDTH': 4, 'C_S_AXI_ADDR_WIDTH': 32, 'C_S_AXI_DATA_WIDTH': 512, 'C_S_AXI_CTRL_ADDR_WIDTH': 32, 'C_S_AXI_CTRL_DATA_WIDTH': 32}
FIG1 = {'c0_ddr4_adr': ('output', 17), 'c0_ddr4_ba': ('output', 2), 'c0_ddr4_bg': ('output', 2), 'c0_ddr4_act_n': ('output', 1), 'c0_ddr4_ck_t': ('output', 1),
        'c0_ddr4_ck_c': ('output', 1), 'c0_ddr4_cke': ('output', 1), 'c0_ddr4_cs_n': ('output', 1), 'c0_ddr4_odt': ('output', 1), 'c0_ddr4_reset_n': ('output', 1),
        'c0_ddr4_dq': ('inout', 72), 'c0_ddr4_dqs_t': ('inout', 9), 'c0_ddr4_dqs_c': ('inout', 9), 'c0_ddr4_dm_dbi_n': ('inout', 9),
        'c0_sys_clk_p': ('input', 1), 'c0_sys_clk_n': ('input', 1), 'sys_rst': ('input', 1), 'init_calib_complete': ('output', 1)}


def expected(config):
    if config != 'versal_x72_axi':
        raise SystemExit(f'unknown config {config}')
    J = json.load(open(os.path.join(HERE, '..', '..', 'docs', 'ref', 'memshell', 'versal-soft-ddr4-ports.json')))
    e = {}
    for r in J['ports']:
        if r['interface'] == 'native':
            continue
        w = r['width']
        if not w.isdigit():
            m = re.fullmatch(r'(C_[A-Z_]+)(?:/(\d+))?', w)
            w = PARAMS[m.group(1)] // int(m.group(2) or 1)
        e[r['port']] = ('input' if r['dir'] == 'I' else 'output', int(w))
    e.update(FIG1)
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
    if n < 70:
        bad.append(f'only {n} ports compared')
    print(f'check_ports {sys.argv[2]}: {n} ports compared, {len(bad)} differences')
    for b in bad:
        print('  ' + b)
    sys.exit(1 if bad else 0)
