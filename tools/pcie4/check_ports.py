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
    for e in errs:
        print(f'check_ports: {path}: {e}')
    if errs:
        raise SystemExit(1)
    print(f'check_ports: {path}: module {name}: {len(got)} ports match the table at {w} bits (x{lw})')


if __name__ == '__main__':
    main()
