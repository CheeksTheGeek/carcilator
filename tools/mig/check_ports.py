#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Check a generated MIG shell against docs/ref/mig_ddr4_ports.json (the Vivado-generated port table).

Usage: check_ports.py <shell.sv> <config>      (exit 0 = exact match; prints every difference otherwise)
Checks, from the shell's TEXT only (not from gen_shell.py's own data): the port list equals the table's for that configuration
in name, direction, width, order and count; every output is driven (an `assign` target or an instance output connection); every
input is read (appears in an instance connection or an expression) except the inputs a MIG simulation model does not need
(UNUSED_INPUTS: the board's system clock pins, the hi-priority hint).
"""
import json
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
UNUSED_INPUTS = {'c0_sys_clk_p', 'c0_sys_clk_n', 'c0_sys_clk_i', 'c0_ddr4_app_hi_pri'}
# AXI sideband (lock / cache / prot / qos) and the AXI4-Lite control stub's register data are not modelled
UNUSED_RE = re.compile(r'c0_ddr4_s_axi_(aw|ar)(lock|cache|prot|qos)|c0_ddr4_s_axi_ctrl_(awaddr|wdata|araddr)')
ALLOWED_TIED = {'dbg_bus', 'c0_ddr4_interrupt', 'c0_ddr4_parity'}
TIED_RE = re.compile(r'c0_ddr4_s_axi_ctrl_(awready|wready|arready|bresp|rresp|rdata)')


def shell_ports(text):
    m = re.search(r'^module\s+(\w+)\s*#\((.*?)\)\s*\((.*?)\);', text, re.S | re.M)
    if not m:
        raise SystemExit('check_ports: no module with ports found')
    out = []
    for line in m.group(3).splitlines():
        line = line.strip().rstrip(',')
        if not line:
            continue
        k = re.fullmatch(r'(input|output|inout)\s*(?:\[(\d+):(\d+)\])?\s*(\w+)', line)
        if not k:
            raise SystemExit(f'check_ports: unparsed port line {line!r}')
        w = int(k.group(2)) - int(k.group(3)) + 1 if k.group(2) else 1
        out.append((k.group(4), k.group(1), w))
    return m.group(1), out, text[m.end():]


def main():
    path, cfg = sys.argv[1], sys.argv[2]
    J = json.load(open(os.path.join(HERE, '..', '..', 'docs', 'ref', 'mig_ddr4_ports.json')))
    want = [(n, J['ports'][n]['dir'], J['ports'][n][cfg]) for n in J['order'] if cfg in J['ports'][n]]
    mod, got, body = shell_ports(open(path).read())
    bad = []
    if len(got) != len(want):
        bad.append(f'port count {len(got)}, table has {len(want)}')
    for i, (g, w) in enumerate(zip(got, want)):
        if g != w:
            bad.append(f'port {i}: shell {g}, table {w}')
    for n, d, w in got:
        if d == 'output':
            driven = re.search(rf'assign\s+{n}\b', body) or re.search(rf'\.\w+\(\s*{n}(\[[^\]]*\])?\s*\)', body)
            if not driven:
                bad.append(f'output {n} is never driven')
            elif re.search(rf"assign\s+{n}\s*=\s*\d+'?[bdh]?\d*\s*;", body) and n not in ALLOWED_TIED and not TIED_RE.fullmatch(n):
                bad.append(f'output {n} is tied to a constant (not in the allowed list)')
        elif d == 'input' and n not in UNUSED_INPUTS and not UNUSED_RE.fullmatch(n):
            if not re.search(rf'\b{n}\b', body):
                bad.append(f'input {n} is never read')
    if bad:
        print(f'{path} ({mod}) vs {cfg}: {len(bad)} difference(s)')
        for b in bad:
            print('  ' + b)
        sys.exit(1)
    print(f'{path} ({mod}) vs {cfg}: {len(got)} ports, exact match (name, direction, width, order); outputs driven, inputs read')


if __name__ == '__main__':
    main()
