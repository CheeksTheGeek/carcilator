#!/usr/bin/env python3
# Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
"""Check a generated shell's port list against docs/ref/pcie4_uscale_plus_ports.md: name, direction, width, order, count.

Usage: check_ports.py <shell.sv> <axi width> <link width> [--msix]      (exit 0 = exact match; prints every difference otherwise)
With --msix (the IP has pf0_msix_enabled) the table's ports are followed by the MSI-X group gen_shell.MSIX_ROWS (PG213 5.6; the
Vivado-generated table was made with MSI-X off and has none of them).
"""
import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from gen_shell import MSIX_ROWS, port_table  # noqa: E402


def shell_ports(path):
    text = open(path).read()
    mods = re.findall(r'^module\s+(\w+)\s*\((.*?)\);', text, re.S | re.M)
    mods = [m for m in mods if not m[0].endswith('_core')]
    if len(mods) != 1:
        raise SystemExit(f'check_ports: {path}: expected one shell module, found {[m[0] for m in mods]}')
    out = []
    for line in mods[0][1].splitlines():
        m = re.match(r'\s*(input|output|inout)\s+wire\s*(?:\[(\d+):(\d+)\])?\s*(\w+)\s*,?\s*$', line)
        if m:
            w = int(m.group(2)) - int(m.group(3)) + 1 if m.group(2) else 1
            out.append((m.group(4), m.group(1), w))
        elif line.strip():
            raise SystemExit(f'check_ports: {path}: unparsed port line {line!r}')
    return mods[0][0], out


def check_ties(path, w, lw, msix):
    """Re-derive the tie-off bookkeeping of a generated shell from its TEXT and the ports table (not from gen_shell's own lists):
    every output of the shell is exactly one of core-driven (a core output port), generated in the shell (user_clk, phy_rdy_out) or
    tied (`assign <port> = <n>'d0`); the header's 'Outputs tied' list is exactly the tied set, the header's 'Inputs not read' list
    is exactly the inputs the core does not take; the core's ports are table ports of the same direction and width (an output of
    the shell is an output of the core, ...); tie widths match. Returns the list of problems."""
    text = open(path).read()
    rows = [(n, d, lw if n.startswith('pci_exp_') else ws[w]) for n, d, ws in port_table()]
    if msix:
        rows += list(MSIX_ROWS)
    table = {n: (d, wd) for n, d, wd in rows}
    errs = []
    core = re.search(r'^module\s+\w+_core\s*#\(.*?\)\s*\((.*?)\);', text, re.S | re.M)
    if core is None:
        return [f'{path}: no foreign core module']
    cports = {}
    for line in core.group(1).splitlines():
        m = re.match(r'\s*(input|output)\s+wire\s*(?:\[(\d+):(\d+)\])?\s*(\w+)\s*,?\s*$', line)
        if m:
            cports[m.group(4)] = (m.group(1), int(m.group(2)) - int(m.group(3)) + 1 if m.group(2) else 1)
    for n, (d, wd) in cports.items():
        if n in ('user_clk', 'sys_reset_n'):
            continue
        if n not in table:
            errs.append(f'core port {n} is not a port of the table')
        elif table[n] != (d, wd):
            errs.append(f'core port {n} is {d} [{wd}] but the table has {table[n][0]} [{table[n][1]}]')
    ties = {}
    for m in re.finditer(r"^\s*assign\s+(\w+)\s*=\s*(\d+)'d0;", text, re.M):
        ties[m.group(1)] = int(m.group(2))
    sv_out = {'user_clk', 'phy_rdy_out'}
    for n, (d, wd) in table.items():
        if d != 'output':
            continue
        kinds = [n in cports and cports[n][0] == 'output', n in sv_out, n in ties]
        if sum(kinds) != 1:
            errs.append(f'output {n}: ' + ('driven by nothing' if sum(kinds) == 0 else 'driven more than once'))
        if n in ties and ties[n] != wd:
            errs.append(f'tie of {n} is {ties[n]} bits, the port has {wd}')
    for n in ties:
        if n not in table or table[n][0] != 'output':
            errs.append(f'{n} is tied but is not an output of the table')
    hdr = text.split('`timescale', 1)[0]
    tied_h = set(re.findall(r'^//   (\w+)\s+\S', hdr.split('// Inputs not read:')[0].split('// Outputs tied')[1], re.M)) if '// Outputs tied' in hdr else set()
    unread_h = set(re.findall(r'^//   (\w+)\s+\S', hdr.split('// Inputs not read:')[1], re.M)) if '// Inputs not read:' in hdr else set()
    if tied_h != set(ties):
        errs.append(f'header tie list differs from the assigns: only in header {sorted(tied_h - set(ties))}, only assigned {sorted(set(ties) - tied_h)}')
    unread = {n for n, (d, _) in table.items() if d == 'input' and not (n in cports and cports[n][0] == 'input') and n not in ('sys_reset',)}
    if unread_h != unread:
        errs.append(f'header unread-input list differs from the core inputs: only in header {sorted(unread_h - unread)}, '
                    f'only unread {sorted(unread - unread_h)}')
    return errs


def main():
    msix = '--msix' in sys.argv
    if msix:
        sys.argv.remove('--msix')
    if len(sys.argv) != 4:
        print(__doc__, file=sys.stderr)
        raise SystemExit(1)
    path, w, lw = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
    want = [(n, d, lw if n.startswith('pci_exp_') else ws[w]) for n, d, ws in port_table()]
    if msix:
        want += list(MSIX_ROWS)
    name, got = shell_ports(path)
    errs = []
    if len(got) != len(want):
        errs.append(f'{len(got)} ports, the table has {len(want)}')
    for k, (g, t) in enumerate(zip(got, want)):
        if g != t:
            errs.append(f'port {k}: shell {g}, table {t}')
    errs += [f'ties: {e}' for e in check_ties(path, w, lw, msix)]
    for e in errs:
        print(f'check_ports: {path}: {e}')
    if errs:
        raise SystemExit(1)
    print(f'check_ports: {path}: module {name}: {len(got)} ports match the table at {w} bits (x{lw}); tie-offs and unread inputs agree')


if __name__ == '__main__':
    main()
