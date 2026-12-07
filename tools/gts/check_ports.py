#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Re-check a generated GTS shell against docs/ref/intel_gts_ports.md (tools/gts/ports.py): the shell's port list (name, direction, width, order) is the table's for the mode; every output
is exactly one of core-driven, shell-generated or tied; the header's tie list and unread-input list are exactly the tied outputs and the inputs the core does not take; core ports are
table ports of the same direction and width; the committed docs/ref/intel_gts_ports.md is current.

Usage: check_ports.py <shell.sv> <mode>      (exit 0 = exact match; prints every difference otherwise)
"""
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import gen_shell  # noqa: E402
import ports as P  # noqa: E402

LINE = r'\s*(input|output|inout)\s+wire\s*(?:\[(\d+):(\d+)\])?\s*(\w+)\s*,?\s*$'


def parse_ports(body):
    out = []
    for line in body.splitlines():
        m = re.match(LINE, line)
        if m:
            out.append((m.group(4), m.group(1), int(m.group(2)) - int(m.group(3)) + 1 if m.group(2) else 1))
        elif line.strip():
            raise SystemExit(f'check_ports: unparsed port line {line!r}')
    return out


def check(path, mode):
    text = open(path).read()
    errs = []
    shadow = 'p0_ss_app_st_ctrlshadow_tvalid' in text.split('`timescale')[1]
    want = [(n, d, w) for n, d, w, _ in P.ports(mode, False, shadow)]
    mods = [m for m in re.findall(r'^module\s+(\w+)\s*(?:#\(.*?\)\s*)?\((.*?)\);', text, re.S | re.M) if not m[0].endswith('_core')]
    if len(mods) != 1:
        return [f'expected one shell module, found {[m[0] for m in mods]}']
    got = parse_ports(mods[0][1])
    if len(got) != len(want):
        errs.append(f'{len(got)} ports, the table has {len(want)}')
    for k, (g, t) in enumerate(zip(got, want)):
        if g != t:
            errs.append(f'port {k}: shell {g}, table {t}')
    table = {n: (d, w) for n, d, w in want}
    cores = re.findall(r'^module\s+\w+_core\s*#\(.*?\)\s*\((.*?)\);', text, re.S | re.M)
    if len(cores) != 1:
        errs.append(f'expected one foreign module, found {len(cores)}')
    else:
        core = {n: (d, w) for n, d, w in parse_ports(cores[0])}
        for n, (d, w) in core.items():
            if n not in ('sys_reset_n',) and table.get(n) != (d, w):
                errs.append(f'core port {n}: {d} {w}, the table has {table.get(n)}')
        drv = {n for n, (d, _) in core.items() if d == 'output'}
        rd = {n for n, (d, _) in core.items() if d == 'input'} - {'sys_reset_n'}
        tied = set(re.findall(r'^  assign (\w+) = \d+\'d0;', text, re.M))
        sv_out = {'p0_coreclkout_hip_toapp', 'p0_pin_perst_n'}
        for n, (d, _) in table.items():
            if d == 'output' and sum([n in drv, n in tied, n in sv_out]) != 1:
                errs.append(f'output {n}: not exactly one of core-driven / tied / shell-generated')
        hdr_tied = set(re.findall(r'^//   (\w+)\s{2,}\S', text.split('// Inputs not read:')[0], re.M))
        hdr_unread = set(re.findall(r'^//   (\w+)\s{2,}\S', text.split('// Inputs not read:')[1].split('`timescale')[0], re.M)) if '// Inputs not read:' in text else set()
        if hdr_tied != tied:
            errs.append(f'the header lists tied outputs {sorted(hdr_tied ^ tied)} differently from the assigns')
        unread = {n for n, (d, _) in table.items() if d == 'input'} - rd - {'p0_axi_st_clk'}
        if hdr_unread != unread:
            errs.append(f'the header lists unread inputs {sorted(hdr_unread ^ unread)} differently from the core\'s inputs')
    md = os.path.join(HERE, '..', '..', 'docs', 'ref', 'intel_gts_ports.md')
    if os.path.exists(md) and open(md).read() != P.gen_ports_md():
        errs.append('docs/ref/intel_gts_ports.md is stale: run tools/gts/ports.py --md')
    return errs


if __name__ == '__main__':
    if len(sys.argv) != 3:
        print(__doc__, file=sys.stderr)
        raise SystemExit(1)
    e = check(sys.argv[1], sys.argv[2])
    if e:
        print('\n'.join(e))
        raise SystemExit(1)
    print(f'check_ports: {sys.argv[1]}: ports match the table ({sys.argv[2]}); tie-offs and unread inputs agree')
